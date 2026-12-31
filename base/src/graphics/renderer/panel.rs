// SPDX-License-Identifier: GPL-2.0-or-later
//! Present a single straight-alpha Settings panel over HDMI. The CPU
//! retains the entire scene for immediate handoff to other TV controls.
use super::*;
use crate::graphics::Overlay;
use lumo_line::web::{self, EXTRAS};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::TryRecvError;
use std::thread;
use std::time::Instant;

// Two menu refreshes is already the measured cost of a CPU panel step.
// Let a late job finish off screen and use the current canvas meanwhile.
const BUDGET: Duration = Duration::from_micros(2 * 16_683);

type Slide = (Arc<Overlay>, i32, i32);

#[derive(Default)]
pub(crate) struct Panel {
    tried: bool,
    client: Option<Client>,
    retry: Option<Instant>,
}

struct Client {
    // Dropping the last owner interrupts the renderer, even during startup.
    _interrupt: Arc<Interrupt>,
    ready: Arc<AtomicBool>,
    yielded: Arc<AtomicBool>,
    send: SyncSender<Slide>,
    receive: Receiver<Report>,
    pending: Option<(Slide, Instant)>,
    cancelled: bool,
    slot: Option<Slot>,
}

impl Panel {
    pub(crate) fn prepare(&mut self, wanted: bool, on_canvas: bool, wake: Option<&Wake>) {
        if !wanted {
            *self = Self::default();
            return;
        }
        let now = Instant::now();
        if self
            .client
            .as_ref()
            .is_some_and(|c| c.yielded.load(Ordering::Acquire))
        {
            self.client = None;
            self.tried = false;
            self.retry = Some(now + Duration::from_secs(1));
        }
        if self.tried || !on_canvas || self.retry.is_some_and(|at| at > now) {
            return;
        }
        // A disabled or absent Web Engine is normal. Check again on
        // a later TV event, without adding a wakeup to the main loop.
        self.retry = Some(now + Duration::from_secs(5));
        let root = Path::new(EXTRAS);
        // Hold the read lease through this probe. A pending transfer
        // can already have installed boot without a usable renderer.
        let Ok(dir) = File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(root)
        else {
            return;
        };
        if dir.try_lock_shared().is_err() || !web::ready(root) {
            return;
        }
        let Some(intent) = web::graphics_intent(root) else {
            return;
        };
        if !allowed(&intent) {
            return;
        }
        self.tried = true;
        self.client = wake.and_then(|w| Client::open(w.clone(), intent).ok());
    }

    pub(crate) fn cancel(&mut self) {
        if let Some(c) = &mut self.client {
            c.cancelled = c.pending.is_some();
        }
    }

    /// Some means the GPU has displayed the requested step or the
    /// next one is already in flight. None yields to the CPU now.
    pub(crate) fn show(
        &mut self,
        slide: impl FnOnce() -> Option<Slide>,
        exchange: impl FnOnce(Slot) -> Result<()>,
    ) -> Option<Instant> {
        let c = self.client.as_mut()?;
        if !c.ready.load(Ordering::Acquire) {
            return None;
        }
        let target = slide();
        match c.show(target, Instant::now(), exchange) {
            Ok(next) => next,
            Err(_) => {
                self.client = None;
                None
            }
        }
    }
}

impl Client {
    fn open(wake: Wake, intent: File) -> Result<Self> {
        let (client, input, reports) = Self::pair();
        let interruption = Arc::downgrade(&client._interrupt);
        let ready = client.ready.clone();
        let yielded = client.yielded.clone();
        thread::Builder::new()
            .name("menu graphics".into())
            .spawn(move || {
                let output = Output {
                    reports,
                    wake: wake.clone(),
                };
                let _ = launch(interruption, |wire, flips| {
                    serve_panel(wire, flips, input, output, &ready, || {
                        if allowed(&intent) {
                            return true;
                        }
                        yielded.store(true, Ordering::Release);
                        false
                    })
                });
                wake();
            })?;
        Ok(client)
    }

    fn pair() -> (Self, Receiver<Slide>, SyncSender<Report>) {
        let (send, input) = sync_channel(1);
        let (reports, receive) = sync_channel(1);
        (
            Self {
                _interrupt: Arc::default(),
                ready: Arc::default(),
                yielded: Arc::default(),
                send,
                receive,
                pending: None,
                cancelled: false,
                slot: None,
            },
            input,
            reports,
        )
    }

    fn submit(&mut self, target: Slide, now: Instant) -> Result<Instant> {
        let limit = now + BUDGET;
        self.send
            .try_send(target.clone())
            .map_err(|_| Error::other("menu renderer busy"))?;
        self.pending = Some((target, limit));
        self.cancelled = false;
        Ok(limit)
    }

    fn show(
        &mut self,
        target: Option<Slide>,
        now: Instant,
        exchange: impl FnOnce(Slot) -> Result<()>,
    ) -> Result<Option<Instant>> {
        let offer = match self.receive.try_recv() {
            Ok(Report::Offer(slot, true, grant, None)) if self.pending.is_some() => {
                Some((slot, grant))
            }
            Err(TryRecvError::Empty) => None,
            _ => return Err(Error::other("unexpected menu renderer state")),
        };
        let Some(((image, x, y), limit)) = &self.pending else {
            return target.map(|t| self.submit(t, now)).transpose();
        };
        self.cancelled |=
            now >= *limit || !target.as_ref().is_some_and(|t| Arc::ptr_eq(image, &t.0));
        let Some((slot, grant)) = offer else {
            return Ok((!self.cancelled).then_some(*limit));
        };
        let moved = target.as_ref().is_some_and(|t| (t.1, t.2) != (*x, *y));
        self.pending = None;
        let release = |r| {
            grant
                .try_send(r)
                .map_err(|_| Error::other("menu renderer stopped"))
        };
        if self.cancelled {
            release(Release::Skipped)?;
            return Ok(None);
        }
        // Let the GPU draw the next position in C while the layer
        // exchanges A and B. No further receipt until B has been shown.
        const _: () = assert!(lumo_line::graphics::COUNT == 3);
        let advance = moved && self.slot.is_none_or(|previous| slot.follows(previous));
        let mut next = now;
        if advance && let Some(t) = target {
            next = self.submit(t, now)?;
            release(Release::Step)?;
        }
        exchange(slot)?;
        self.slot = Some(slot);
        if !advance {
            release(Release::Shown)?;
        }
        Ok(Some(next))
    }
}

// Store::lock requests the renderer's exit via an exclusive lock on
// the verified boot file. The supervisor still owns the real lease.
fn allowed(intent: &File) -> bool {
    intent.try_lock_shared().is_ok() && intent.unlock().is_ok()
}

fn serve_panel(
    wire: &mut UnixStream,
    flips: &mut Flips,
    input: Receiver<Slide>,
    output: Output,
    ready: &AtomicBool,
    allowed: impl Fn() -> bool,
) -> Result<()> {
    expect(wire, b'R')?;
    ready.store(true, Ordering::Release);
    let mut cached = Weak::new();
    while allowed() {
        let (image, x, y) = match input.recv_timeout(Duration::from_millis(250)) {
            Ok(job) => job,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => {
                connected(wire, flips)?;
                continue;
            }
        };
        let id = Arc::downgrade(&image);
        if !id.ptr_eq(&cached) {
            let (l, t, w, h) = image.area;
            if l != 0
                || t != 0
                || w == 0
                || h == 0
                || w > WIDTH
                || h > HEIGHT
                || image.pixels.len() != w * h
            {
                return Err(Error::other("invalid menu panel"));
            }
            wire.write_all(&header(14, image.area, (0, 0)))?;
            write_pixels(wire, &image.pixels)?;
            expect(wire, b'K')?;
            cached = id;
        }
        wire.write_all(&header(15, EMPTY, (x, y)))?;
        if present(wire, flips, &output, true, None)? == Release::Advance {
            return Err(Error::other("unexpected video grant"));
        }
    }
    ready.store(false, Ordering::Release);
    Ok(())
}

#[cfg(test)]
mod tests;
