// SPDX-License-Identifier: GPL-2.0-or-later
//! The TV owns every layer exchange. An optional worker can have at most
//! one upload, transition or video picture in flight. The TV loop never
//! waits for its output. A newer scene always has the final word.
//!
//! Besides web apps, it turns the films of Player that lie on their side (`LOCAL`, `PlainFrame`).
//! An older engine cannot do that. Its program ends at the first question, and the phase says so.
mod renderer;

use crate::pace::Cost;
use lumo_line::graphics::Slot;
pub(crate) use lumo_line::web::PlainFrame;
use lumo_line::web::{Bounds, ENGINE, EXTRAS, Frame, GRAPHICS, Motion, Video};
use std::io::{Error, Result};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

/// A late draw cannot delay an interactive page beyond this point. A
/// slow frame alone is not a broken connection. Give the worker time
/// to finish off screen before retiring it for this visit.
const STALL: Duration = Duration::from_millis(350);
const DEAD: Duration = Duration::from_secs(2);
/// Marks a visit for a turned film of Player. The tickets of web apps count up from zero.
pub(crate) const LOCAL: u64 = 1 << 63;
type Wake = Arc<dyn Fn() + Send + Sync>;

/// Small, straight-alpha pictures drawn by the TV, never by the page.
/// They can change even when the movie is paused.
pub(crate) struct Overlay {
    pub(crate) area: Bounds,
    pub(crate) pixels: Vec<u32>,
}

#[derive(Clone, Default)]
pub(crate) struct Controls(pub(crate) [Option<Arc<Overlay>>; 4]);

impl Controls {
    fn same(&self, other: &Self, i: usize) -> bool {
        match (&self.0[i], &other.0[i]) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl PartialEq for Controls {
    fn eq(&self, other: &Self) -> bool {
        (0..self.0.len()).all(|i| self.same(other, i))
    }
}

/// Count successful layer exchanges separately from app paints. This
/// contains no pixels, input, page URLs or timing of individual keys.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Status {
    pub(crate) visit: Option<u64>,
    pub(crate) phase: Option<&'static str>,
    pub(crate) motion: u32,
    pub(crate) video: u32,
    pub(crate) video_serial: u32,
    pub(crate) redraws: u32,
    pub(crate) cancelled: u32,
    pub(crate) plain: PlainStats,
}

/// End-to-end intervals observed on Base's two sockets and TV loop.
/// No synchronization reads from the movie surface are needed.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PlainStats {
    pub(crate) upload: Cost,
    pub(crate) draw: Cost,
    pub(crate) wait: Cost,
    pub(crate) exchange: Cost,
    pub(crate) overdue: u32,
    pub(crate) timed_out: u32,
}

struct Draw {
    upload: Option<Duration>,
    draw: Duration,
    ready: Instant,
}

#[derive(Default)]
pub(super) struct Graphics {
    wake: Option<Wake>,
    visit: Option<u64>,
    session: Option<Session>,
    pub(super) status: Status,
    pub(super) controls: Controls,
    pub(super) panel: renderer::panel::Panel,
}

struct Session {
    interrupt: Arc<renderer::Interrupt>,
    jobs: SyncSender<Job>,
    messages: Receiver<Report>,
    busy: Option<Job>,
    /// Texture known to be complete, and the exact picture visible now.
    texture: Option<Frame>,
    visible: Option<Frame>,
    /// Some only while holding a completed GPU surface for scanout.
    surface: Option<Frame>,
    /// A menu can release the surface while the very same decoded
    /// picture is paused. Restoring it is still a redraw.
    last_sample: Weak<Video>,
    slot: Option<Slot>,
    displayed: Controls,
    status: Status,
}

#[derive(Clone)]
struct Job {
    target: Frame,
    controls: Controls,
    motion: Option<Motion>,
    cancel: Arc<AtomicBool>,
    start: Instant,
    deadline: Instant,
}

impl Job {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    fn matches(&self, current: &Frame) -> bool {
        !self.cancelled()
            && (&self.target == current
                // Allow picture and control updates to arrive during
                // a draw, but never reintroduce explicitly hidden UI.
                || self.target.same_clip(current)
                    && (self.target.app_controls().is_none() || current.app_controls().is_some())
                || self.motion.is_some_and(Motion::full_fade)
                    && current.continues_fade(&self.target))
    }

    // A fresh movie picture may carry a slightly older volume level.
    // A redraw of the same sample makes no progress, so never put a
    // dismissed notice or volume indicator back over a paused picture.
    fn stale_redraw(&self, visible: Option<&Frame>, controls: &Controls) -> bool {
        matches!((self.target.video(), visible.and_then(Frame::video)),
            (Some(a), Some(b)) if Arc::ptr_eq(a, b))
            && self
                .controls
                .0
                .iter()
                .zip(&controls.0)
                .any(|(old, now)| old.is_some() && now.is_none())
    }

    fn presents(&self) -> bool {
        self.motion.is_some() || self.target.video().is_some()
    }
}

/// DirectFB waits for permission to write its next slot. Only Shown
/// identifies an already completed exchange.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Release {
    Shown,
    Skipped,
    /// One new video draw in the free third slot while the TV exchanges
    /// the two others. Its own offer still needs a separate decision.
    Advance,
    /// One more position of this transition in the free slot. The
    /// endpoint still waits for the TV to exchange and acknowledge it.
    Step,
}

enum Report {
    /// The program has started and can turn pictures.
    Turns,
    Offer(Slot, bool, SyncSender<Release>, Option<Draw>),
    Done,
}

impl Graphics {
    pub(super) fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            wake: Some(Arc::new(wake)),
            ..Self::default()
        }
    }

    /// Only one producer can own the display slots. Switching from a
    /// Web visit always restores the canvas before opening another one.
    pub(super) fn prepare_panel(&mut self, wanted: bool, on_canvas: bool) {
        let active =
            cfg!(feature = "menu-gpu") && wanted && self.visit.is_none() && self.session.is_none();
        self.panel.prepare(active, on_canvas, self.wake.as_ref());
    }

    pub(super) fn update(
        &mut self,
        visit: Option<u64>,
        frame: Option<&Frame>,
        now: Instant,
        mut exchange: impl FnMut(Option<Slot>) -> Result<()>,
    ) -> Result<(bool, Option<Instant>)> {
        // The CPU canvas can show the page beneath a movie, but cannot
        // acknowledge a decoded picture, even on a visit's first draw.
        let cpu_shown = frame.is_none_or(|f| f.video().is_none());
        // The last two are for turned films. An older engine would end
        // a web app at them.
        if frame.is_none_or(|f| f.plain().is_none()) {
            self.controls.0[2..].fill(None);
        }
        if visit != self.visit {
            // Restore a known menu frame before allowing another process
            // to own the three graphics buffers.
            self.session = None;
            // Screen publishes status even when the exchange fails.
            // Never carry the old visit's flips into the new one.
            self.status = Status {
                visit,
                ..Status::default()
            };
            exchange(None)?;
            self.visit = visit;
            if visit.is_some() && Path::new(EXTRAS).join(ENGINE).join(GRAPHICS).is_file() {
                let turns = visit.is_some_and(|visit| visit & LOCAL != 0);
                let open = |wake| Session::open(wake, turns).ok();
                self.session = self.wake.clone().and_then(open);
                self.status.phase = Some(if self.session.is_some() {
                    "starting"
                } else {
                    "unavailable"
                });
            }
            if self.session.is_none() || frame.is_none() {
                return Ok((cpu_shown, None));
            }
        }
        if let Some(session) = &mut self.session {
            let result = session.present(frame, &self.controls, now, &mut exchange);
            self.status = Status {
                visit,
                ..session.status
            };
            if let Ok(result) = result {
                return Ok(result);
            }
            // No retries until another visit. Closing the acknowledgement
            // pipe also stops a producer blocked in its flip callback.
            self.session = None;
            self.status.phase = Some("unavailable");
        }
        exchange(None)?;
        Ok((cpu_shown, None))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(job) = &self.busy {
            job.cancel.store(true, Ordering::Release);
        }
    }
}

impl Session {
    /// `turns` is for a program that has to turn pictures.
    fn open(wake: Wake, turns: bool) -> Result<Self> {
        let (session, input, output) = Self::pair();
        let interrupt = Arc::downgrade(&session.interrupt);
        thread::Builder::new()
            .name("web graphics".into())
            .spawn(move || {
                let _ = renderer::run(input, output, wake.clone(), interrupt, turns);
                // Even an idle loss needs to drop the surface now.
                wake();
            })?;
        Ok(session)
    }

    fn pair() -> (Self, Receiver<Job>, SyncSender<Report>) {
        let (jobs, input) = sync_channel(1);
        let (output, messages) = sync_channel(1);
        (
            Self {
                interrupt: Arc::default(),
                jobs,
                messages,
                busy: None,
                texture: None,
                visible: None,
                surface: None,
                last_sample: Weak::new(),
                slot: None,
                displayed: Controls::default(),
                status: Status {
                    phase: Some("starting"),
                    ..Status::default()
                },
            },
            input,
            output,
        )
    }

    fn submit(&mut self, target: &Frame, controls: &Controls, now: Instant) -> Result<()> {
        // Motion requires exactly the page WebKit moved from. Never play
        // catch-up after rapid keys or when an intervening overlay closed.
        let motion = self
            .texture
            .as_ref()
            .filter(|t| self.visible.as_ref() == Some(*t))
            .and_then(|from| target.movement_from(from));
        let job = Job {
            target: target.clone(),
            controls: controls.clone(),
            motion,
            cancel: Arc::default(),
            start: now,
            deadline: now + DEAD,
        };
        self.jobs
            .try_send(job.clone())
            .map_err(|_| Error::other("renderer unavailable"))?;
        self.busy = Some(job);
        Ok(())
    }

    fn present(
        &mut self,
        frame: Option<&Frame>,
        controls: &Controls,
        now: Instant,
        exchange: &mut impl FnMut(Option<Slot>) -> Result<()>,
    ) -> Result<(bool, Option<Instant>)> {
        if let Some(job) = &self.busy {
            if now >= job.deadline {
                if job.target.plain().is_some() {
                    let stats = &mut self.status.plain;
                    stats.timed_out = stats.timed_out.saturating_add(1);
                }
                return Err(Error::other("renderer took too long"));
            }
            // An expired transition yields to the latest complete page,
            // even if only its artwork changed. Decide movies at the flip.
            let late =
                job.motion.is_some() && now >= job.start + STALL && self.visible.as_ref() != frame;
            if job.presents()
                && !job.cancelled()
                && (late
                    || job.stale_redraw(self.surface.as_ref(), controls)
                    || !frame.is_some_and(|f| job.matches(f)))
            {
                job.cancel.store(true, Ordering::Release);
                self.status.cancelled = self.status.cancelled.saturating_add(1);
            }
        }

        let mut restored = false;
        match self.messages.try_recv() {
            Ok(Report::Offer(slot, complete, reply, timing)) => {
                if let Some(t) = &timing {
                    let stats = &mut self.status.plain;
                    if let Some(upload) = t.upload {
                        stats.upload.add(upload);
                    }
                    stats.draw.add(t.draw);
                    stats.wait.add(t.ready.elapsed());
                }
                let job = self
                    .busy
                    .as_ref()
                    .filter(|j| j.presents())
                    .cloned()
                    .ok_or_else(|| Error::other("unsolicited graphics frame"))?;
                let current = frame.is_some_and(|f| job.matches(f));
                // Drop a late frame only while we can hold a picture of
                // this clip through the next draw. With three buffers we
                // can skip one in a row. Then present the next completion,
                // even if the decoder keeps producing pictures faster.
                let skip = self.can_skip(slot, frame);
                let overdue = current
                    && skip
                    && frame != Some(&job.target)
                    && job.target.video().is_some()
                    && now >= job.start + STALL;
                if overdue {
                    if timing.is_some() {
                        let stats = &mut self.status.plain;
                        stats.overdue = stats.overdue.saturating_add(1);
                    }
                    job.cancel.store(true, Ordering::Release);
                    self.status.cancelled = self.status.cancelled.saturating_add(1);
                }
                let accept = current && !overdue;
                let advance = frame.filter(|next| {
                    accept
                        && complete
                        && now < job.start + STALL
                        && self.can_advance(slot, &job, next, controls)
                });
                // With the CPU canvas visible all three slots are free.
                // Otherwise the next draw must follow the offered slot
                // without wrapping into the one still being scanned.
                let step = accept
                    && !complete
                    && job.motion.is_some()
                    && now < job.start + STALL
                    && match self.slot {
                        Some(held) => slot.follows(held),
                        None => self.surface.is_none(),
                    };
                if let Some(next) = advance {
                    // The worker has finished the draw. Give it exactly
                    // one job, then allow that job's independent slot.
                    // If the exchange fails below, Drop cancels this job
                    // and closes both sockets before any further grant.
                    self.submit(next, controls, now)?;
                    reply
                        .try_send(Release::Advance)
                        .map_err(|_| Error::other("missing renderer"))?;
                } else if step {
                    reply
                        .try_send(Release::Step)
                        .map_err(|_| Error::other("missing renderer"))?;
                }
                if accept {
                    let start = timing.map(|_| Instant::now());
                    exchange(Some(slot))?;
                    if let Some(start) = start {
                        self.status.plain.exchange.add(start.elapsed());
                    }
                    if let Some(video) = job.target.video() {
                        self.status.video = self.status.video.saturating_add(1);
                        // A later sample may already be drawing in the
                        // third slot. Only the offered picture is visible.
                        self.status.video_serial = job.target.serial();
                        let sample = Arc::downgrade(video);
                        if self.last_sample.ptr_eq(&sample) {
                            self.status.redraws = self.status.redraws.saturating_add(1);
                        }
                        self.last_sample = sample;
                    } else {
                        self.status.motion = self.status.motion.saturating_add(1);
                    }
                    self.status.phase = Some("ready");
                    self.surface = Some(job.target.clone());
                    self.slot = Some(slot);
                    self.displayed = job.controls.clone();
                    self.visible = complete.then(|| job.target.clone());
                } else if !skip {
                    exchange(None)?;
                    restored = true;
                    self.surface = None;
                    self.slot = None;
                }
                if advance.is_none() && !step {
                    reply
                        .try_send(if accept {
                            Release::Shown
                        } else {
                            Release::Skipped
                        })
                        .map_err(|_| Error::other("missing renderer"))?;
                }
            }
            Ok(Report::Turns) => self.status.phase = Some("ready"),
            Ok(Report::Done) => {
                let job = self
                    .busy
                    .take()
                    .ok_or_else(|| Error::other("unexpected completion"))?;
                if job.presents() && !job.cancelled() && self.visible.as_ref() != Some(&job.target)
                {
                    return Err(Error::other("incomplete graphics presentation"));
                }
                self.status.phase = Some("ready");
                if job.target.video().is_none() {
                    self.texture = Some(job.target);
                }
            }
            Err(TryRecvError::Disconnected) => return Err(Error::other("lost renderer")),
            Err(TryRecvError::Empty) => {}
        }

        if let Some(f) = frame
            && self.busy.is_none()
            && if f.video().is_some() {
                self.surface.as_ref() != Some(f) || self.displayed != *controls
            } else {
                self.texture.as_ref() != Some(f)
            }
        {
            self.submit(f, controls, now)?;
        }
        let active = self
            .busy
            .as_ref()
            .is_some_and(|j| j.presents() && frame.is_some_and(|f| j.matches(f)));
        let holding = self.surface.as_ref().is_some_and(|s| {
            frame.is_some_and(|f| {
                s.same_clip(f) || (s == f && self.busy.as_ref().is_none_or(|j| !j.cancelled()))
            })
        });
        if !holding && !active {
            if !restored {
                exchange(None)?;
            }
            self.surface = None;
            self.slot = None;
            self.displayed = Controls::default();
            self.visible = frame.filter(|f| f.video().is_none()).cloned();
        }
        let shown = frame.is_none() || self.visible.as_ref() == frame;
        // A report wakes the main loop directly. Only deadlines need
        // timers, even if this is the very last picture of a movie.
        let wake = self.busy.as_ref().map(|job| {
            if job.motion.is_some() && !job.cancelled() && now < job.start + STALL {
                job.start + STALL
            } else {
                job.deadline
            }
        });
        Ok((shown, wake))
    }

    fn can_advance(&self, offered: Slot, job: &Job, next: &Frame, controls: &Controls) -> bool {
        // With A on screen, B just completed and C free, C is safe
        // throughout the exchange of A for B. After a skip, B might
        // instead be followed by A. Require consecutive slots.
        const _: () = assert!(lumo_line::graphics::COUNT == 3);
        let Some(held) = &self.surface else {
            return false;
        };
        let drawing = &job.target;
        if !self.slot.is_some_and(|s| offered.follows(s))
            || self.visible.as_ref() != Some(held)
            || job.motion.is_some()
            || !held.same_clip(drawing)
            || !drawing.same_clip(next)
            || self.displayed != Controls::default()
            || job.controls != Controls::default()
            || *controls != Controls::default()
            || [held, drawing, next]
                .iter()
                .any(|f| f.app_controls().is_some())
        {
            return false;
        }
        // Keep paused redraws, page transitions and all controls on the
        // exchange-first path.
        matches!((held.video(), drawing.video(), next.video()),
            (Some(a), Some(b), Some(c)) if !Arc::ptr_eq(a,b) && !Arc::ptr_eq(b,c) && !Arc::ptr_eq(a,c))
    }

    fn can_skip(&self, offered: Slot, frame: Option<&Frame>) -> bool {
        // After acknowledgement EGL can draw into the slot following
        // this one. Never let it catch up with the surface on screen.
        self.slot.is_some_and(|slot| !slot.follows(offered))
            && self
                .surface
                .as_ref()
                .is_some_and(|s| frame.is_some_and(|f| s.same_clip(f)))
    }
}

#[cfg(test)]
mod tests;
