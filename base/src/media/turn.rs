// SPDX-License-Identifier: GPL-2.0-or-later
//! The chips thread owns each request through its original reply, including
//! late replies. A turn limits follow-up work. It cannot cancel a driver call.
//! The main loop can read a single operation name while the caller is asleep.
//! It names a call that takes long, and its own limit for the chips decides
//! whether the TV has to start again. The steps that open the video decoder
//! are in the log before they begin, in case the TV ends in one of them.
use super::{HELD, STALLED};
use crate::note;
use std::io::{Error, ErrorKind, Result};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Until the decoder has played once, each line about a step gets this much time to leave the
/// TV. Whoever reads the log over the network then sees the last one, whatever follows.
const LEAVING: Duration = Duration::from_millis(20);
static PROVEN: AtomicBool = AtomicBool::new(false);

/// The decoder has worked since the last start of this program.
pub(super) fn proven() {
    PROVEN.store(true, Ordering::Relaxed);
}

#[derive(Clone, Copy)]
pub(super) struct Turn(Instant);

impl Turn {
    pub fn start() -> Self {
        Self(Instant::now())
    }

    /// A long batch yields to the ordinary input, volume and health checks
    /// after the same interval as a held movie. Do not sleep here.
    pub fn full(self) -> bool {
        self.0.elapsed() >= HELD
    }

    /// Check before starting a new operation and before making its result
    /// visible. Keep a successful allocation until normal cleanup, even when
    /// its reply was late. Cleanup itself must still run.
    pub fn check(self) -> Result<()> {
        if self.0.elapsed() >= STALLED {
            return Err(Error::new(ErrorKind::TimedOut, "late playback operation"));
        }
        Ok(())
    }

    pub fn run<T>(self, name: &'static str, action: impl FnOnce() -> Result<T>) -> Result<T> {
        self.check()?;
        observe(name, action)
    }

    /// Like `run`, for something that happens once for a movie and that could end the TV.
    pub fn step<T>(self, name: &'static str, action: impl FnOnce() -> Result<T>) -> Result<T> {
        self.check()?;
        note!("media: {name}");
        if !PROVEN.load(Ordering::Relaxed) && !cfg!(test) {
            sleep(LEAVING);
        }
        observe(name, action)
    }

    #[cfg(test)]
    pub fn elapsed_for_test(time: std::time::Duration) -> Self {
        Self(Instant::now() - time)
    }
}

#[derive(Clone, Copy)]
struct Operation {
    name: &'static str,
    since: Instant,
    reported: bool,
}

#[derive(Default)]
struct Status {
    active: Option<Operation>,
    completed: Option<&'static str>,
}

impl Status {
    fn delayed(&mut self, now: Instant) -> Option<(&'static str, &'static str, u128)> {
        let step = self.active.as_mut()?;
        let elapsed = now.saturating_duration_since(step.since);
        if elapsed < STALLED || step.reported {
            return None;
        }
        step.reported = true;
        Some((
            step.name,
            self.completed.unwrap_or("none"),
            elapsed.as_millis(),
        ))
    }
}

static STATUS: Mutex<Status> = Mutex::new(Status {
    active: None,
    completed: None,
});

/// Only the chips thread writes names. The main loop checks with try_lock.
/// No lock is held across a device operation, socket write or log message.
pub(super) fn observe<T>(name: &'static str, action: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    if let Ok(mut status) = STATUS.lock() {
        status.active = Some(Operation {
            name,
            since: started,
            reported: false,
        });
    }
    let answer = action();
    if let Ok(mut status) = STATUS.lock() {
        status.completed = Some(name);
        status.active = None;
    }
    answer
}

pub(crate) fn report(now: Instant) {
    let delayed = STATUS
        .try_lock()
        .ok()
        .and_then(|mut status| status.delayed(now));
    if let Some((name, completed, ms)) = delayed {
        note!("media: awaiting {name} for {ms} ms, last return {completed}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_diagnostic_for_a_slow_call_and_no_old_report_after_return() {
        let now = Instant::now();
        let mut status = Status {
            completed: Some("audio open"),
            active: Some(Operation {
                name: "audio queue",
                since: now,
                reported: false,
            }),
        };
        assert!(status.delayed(now).is_none());
        assert_eq!(
            status.delayed(now + STALLED),
            Some(("audio queue", "audio open", 2000))
        );
        assert!(status.delayed(now + 2 * STALLED).is_none());
        status.active = None;
        assert!(status.delayed(now + 3 * STALLED).is_none());
    }

    #[test]
    fn a_late_reply_cannot_open_the_outputs() {
        let mut opened = false;
        let result = Turn::elapsed_for_test(STALLED).run("opening playback outputs", || {
            opened = true;
            Ok(())
        });
        assert_eq!(result.unwrap_err().kind(), ErrorKind::TimedOut);
        assert!(!opened);
    }

    #[test]
    fn a_batch_yields_before_the_stream_deadline() {
        let full = Turn::elapsed_for_test(HELD);
        assert!(full.full());
        assert!(full.check().is_ok());
        assert_eq!(
            Turn::elapsed_for_test(STALLED).check().unwrap_err().kind(),
            ErrorKind::TimedOut
        );
    }
}
