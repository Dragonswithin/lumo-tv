// SPDX-License-Identifier: GPL-2.0-or-later
//! Disposable Base-only Web visit. One authorized fixture per build.
//! A process holding the pipe cannot submit a job directly to the chips.
use lumo_base::worker::Job;
use lumo_line::web::{Frame, Input, Message};
use std::io::{self, ErrorKind, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc::Sender};
use std::time::{Duration, Instant};

mod timeline;
mod track;
use timeline::Timeline;
use track::{Packet, Track};

pub const APP: &str = "film-lab";
pub const CLOCK: bool = false;
pub const SYNC_START: bool = false;

pub struct Permit(Mutex<Timeline>, AtomicBool);

impl Permit {
    #[cfg(test)]
    fn feedback(&self) -> Option<[u8; 33]> {
        self.state().ok()?.feedback(Instant::now())
    }

    pub fn new(ticket: u64) -> Arc<Self> {
        let mut state = Timeline::new(ticket);
        state.fixture_keys(APP == "film-lab");
        Arc::new(Self(Mutex::new(state), AtomicBool::new(false)))
    }

    fn state(&self) -> io::Result<MutexGuard<'_, Timeline>> {
        self.0.lock().map_err(|_| ErrorKind::BrokenPipe.into())
    }

    pub fn close(&self) {
        // A panic must also cut the grant if the worker has a clone.
        self.0.lock().unwrap_or_else(|p| p.into_inner()).stop();
    }

    pub fn withdraw_if_active(&self) -> bool {
        let mut timeline = self.0.lock().unwrap_or_else(|err| err.into_inner());
        timeline.withdraw_if_active()
    }

    pub fn cancelling_start(&self) -> bool {
        match self.state() {
            Ok(state) => state.cancelling_start(),
            Err(_) => true,
        }
    }

    pub fn key(&self, key: &Input) -> bool {
        if self
            .state()
            .and_then(|mut s| s.key(key, Instant::now()))
            .is_err()
        {
            self.close();
            return false;
        }
        true
    }

    pub fn pulse(
        &self,
        display: Option<(u32, u32)>,
        jobs: &Sender<Job>,
    ) -> io::Result<(Option<Instant>, Option<Frame>)> {
        self.1.store(false, Ordering::Release);
        let (offer, next, frame) = {
            let mut state = self.state()?;
            let (offer, next) = state.tick(display, Instant::now())?;
            (offer, next, state.release())
        };
        if let Some(segment) = offer {
            jobs.send(Job::Web(segment))
                .map_err(|_| ErrorKind::BrokenPipe)?;
        }
        Ok((next, frame))
    }
}

/// Share the existing nonblocking key pipe. Its only writer can send a
/// 33-byte record atomically, even while the viewer is reading a key.
#[derive(Default)]
pub struct Feedback(Option<([u8; 33], Instant)>);

impl Feedback {
    pub fn poll(&mut self, permit: &Permit, out: &mut impl io::Write) -> io::Result<Duration> {
        const IDLE: Duration = Duration::from_millis(90);
        if !CLOCK {
            return Ok(IDLE);
        }
        let now = Instant::now();
        let sample = {
            let timeline = permit.state()?;
            if !timeline.timing() {
                return Ok(IDLE);
            }
            timeline.feedback(now)
        };
        if let Some(sample) = sample {
            self.send(sample, now, out)?;
        }
        // Keep listening at the worker cadence after a stale measurement.
        Ok(Duration::from_millis(10))
    }

    fn send(&mut self, sample: [u8; 33], now: Instant, out: &mut impl io::Write) -> io::Result<()> {
        // The UI may have dropped a complete clock sample on EAGAIN.
        // Only the drained state has no successor. Send it again until
        // the visit acknowledges the end or the grant is withdrawn.
        if let Some((last, at)) = self.0
            && last == sample
            && (sample[21] != 3 || now.saturating_duration_since(at) < Duration::from_millis(30))
        {
            return Ok(());
        }
        match out.write(&sample) {
            Ok(33) => self.0 = Some((sample, now)),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
            _ => return Err(ErrorKind::BrokenPipe.into()),
        }
        Ok(())
    }
}

pub struct Reader {
    permit: Arc<Permit>,
    enabled: bool,
    tracks: [Track; 2],
}

impl Reader {
    pub fn stage(&self, frame: &mut Frame, wake: impl FnOnce()) -> io::Result<bool> {
        if self.enabled && !SYNC_START {
            self.permit.state()?.number(frame);
            return Ok(frame.video().is_some() && self.permit.cancelling_start());
        }
        if self.enabled && SYNC_START && self.permit.state()?.stage(frame) {
            if !self.permit.1.swap(true, Ordering::AcqRel) {
                wake();
            }
            return Ok(true);
        }
        Ok(false)
    }

    pub fn new(id: &str, permit: Arc<Permit>) -> Self {
        Self {
            permit,
            enabled: id == APP,
            tracks: Default::default(),
        }
    }

    pub fn read(
        &mut self,
        src: &mut impl Read,
        page: Option<&Frame>,
        wake: impl Fn(),
    ) -> io::Result<Message> {
        loop {
            let mut tag = [0; 4];
            src.read_exact(&mut tag)?;
            if matches!(&tag, b"LWT2" | b"LPC2") {
                track::require(self.enabled)?;
                // Neither a pipe wait nor reading the I420 body holds
                // the grant. Exit can revoke it mid-record.
                let packet = Packet::read(tag, src, page, &self.tracks)?;
                self.tracks[packet.stream] = packet.check;
                let message = self.permit.state()?.take(packet, Instant::now())?;
                if let Some(message) = message {
                    return Ok(message);
                }
                // At most one outstanding nudge, even while a picture
                // or controls exchange blocks the TV thread.
                if !self.permit.1.swap(true, Ordering::AcqRel) {
                    wake();
                }
                continue;
            }
            // All video pictures must belong to a verified segment.
            track::require(&tag != b"LWV1")?;
            if self.enabled
                && matches!(&tag, b"LWO1" | b"LWO2" | b"LWX1")
                && page.is_some_and(|frame| frame.video().is_none())
            {
                // Never hold the permit across a read. Validate even
                // discarded controls with the ordinary bounded parser.
                let hidden = self.permit.state()?.hidden_movie(&tag == b"LWX1")?;
                Message::following(tag.as_slice().chain(&mut *src), Some(&hidden))?;
                continue;
            }
            let message = Message::following(tag.as_slice().chain(src), page)?;
            self.permit.state()?.page(&tag, &message)?;
            return Ok(message);
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.permit.close();
    }
}

#[cfg(test)]
mod tests;
