// SPDX-License-Identifier: GPL-2.0-or-later
//! One outgoing creation at a time. Its cancellation may finish after
//! the controller has accepted the next attempt.
use lumo_line::radio::end::{Connections, SIZE};
use std::io;
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Copy, Default)]
struct Timing {
    counts: Connections,
    pending: Option<Instant>,
    cancelled: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct Tracker(Mutex<Timing>);

pub(crate) static TRACKER: Tracker = Tracker(Mutex::new(Timing {
    counts: Connections {
        attempts: 0,
        cancels: 0,
        complete: None,
        credits: None,
        zero_credits: 0,
    },
    pending: None,
    cancelled: None,
}));

impl Timing {
    fn issue(&mut self, opcode: u16, now: Instant) {
        match opcode {
            0x200d => {
                self.counts.attempts = self.counts.attempts.saturating_add(1);
                self.counts.credits = None;
                self.pending = Some(now);
            }
            0x200e => {
                self.counts.cancels = self.counts.cancels.saturating_add(1);
                if self.pending.is_some() {
                    self.cancelled = self.pending.take();
                }
            }
            _ => {}
        }
    }

    fn complete(&mut self, status: u8, now: Instant) {
        // Status 02 can follow a successful Create Connection Cancel
        // even after a new Create Connection has gone out.
        let start = if status == 2 && self.cancelled.is_some() {
            self.cancelled.take()
        } else {
            self.pending.take().or_else(|| self.cancelled.take())
        };
        if let Some(start) = start {
            let ms = now.saturating_duration_since(start).as_millis();
            self.counts.complete = Some((status, ms.min(u32::MAX.into()) as u32));
        }
    }
}

impl Tracker {
    // The reader can see the answer before the synchronous USB write
    // returns. Arm the clock first, release the lock across I/O, and undo
    // the provisional count on a failed write. Only one thread sends.
    pub(crate) fn send(
        &self,
        opcode: u16,
        write: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let previous = self.0.lock().ok().map(|mut state| {
            let previous = *state;
            state.issue(opcode, Instant::now());
            previous
        });
        let result = write();
        if result.is_err()
            && let Some(previous) = previous
            && let Ok(mut state) = self.0.lock()
        {
            *state = previous;
        }
        result
    }

    pub(crate) fn received(&self, bytes: &[u8]) {
        // Check framing at receipt. A failure leaves the role and other
        // fields unspecified, so the full host parser may not accept them.
        let status = match bytes {
            [0x3e, 19, 1, status, ..] if bytes.len() == 21 => *status,
            [0x3e, 31, 10, status, ..] if bytes.len() == 33 => *status,
            [0x0f, 4, status, credits, 13, 32] => {
                // Count credits on the Create status itself. At zero,
                // further commands, including Cancel, must wait.
                if let Ok(mut state) = self.0.lock()
                    && state.pending.is_some()
                {
                    state.counts.credits = Some(*credits);
                    if *credits == 0 {
                        state.counts.zero_credits = state.counts.zero_credits.saturating_add(1);
                    }
                    if *status != 0 {
                        state.pending = None;
                    }
                }
                return;
            }
            _ => return,
        };
        // A successful peripheral connection belongs to the incoming phone.
        if (status != 0 || bytes[6] == 0)
            && let Ok(mut state) = self.0.lock()
        {
            state.complete(status, Instant::now());
        }
    }

    /// The status of the last outgoing Connection Complete, 0 if none.
    pub(crate) fn status(&self) -> u8 {
        let state = self.0.lock().ok();
        state.and_then(|s| s.counts.complete).map_or(0, |c| c.0)
    }

    pub(super) fn write(&self, raw: &mut [u8; SIZE]) {
        if let Ok(state) = self.0.try_lock() {
            state.counts.write(raw);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::radio::end::Report;
    use std::time::Duration;

    #[test]
    fn late_cancel_completion_does_not_consume_the_next_clock() {
        let mut timing = Timing::default();
        let start = Instant::now();
        let at = |n| start + Duration::from_millis(n);
        timing.issue(0x200d, start);
        timing.issue(0x200e, at(1000));
        timing.issue(0x200e, at(3000));
        timing.issue(0x200d, at(3100));
        timing.complete(2, at(3150));
        assert_eq!(timing.counts.complete, Some((2, 3150)));
        timing.complete(0, at(3521));
        timing.complete(0, at(3600));
        assert_eq!(
            timing.counts,
            Connections {
                attempts: 2,
                cancels: 2,
                complete: Some((0, 421)),
                ..Connections::default()
            }
        );
    }

    #[test]
    fn no_command_credit_is_distinct_from_no_status() {
        let tracker = Tracker::default();
        let mut raw = [0; SIZE];
        tracker.send(0x200d, || Ok(())).unwrap();
        tracker.write(&mut raw);
        assert_eq!(Report(raw).connections().unwrap().credits, None);
        tracker.received(&[15, 4, 0, 0, 13, 32]);
        let mut event = [0; 21];
        event[..4].copy_from_slice(&[62, 19, 1, 0x3e]);
        tracker.received(&event);
        tracker.write(&mut raw);
        let first = Report(raw).connections().unwrap();
        assert_eq!(first.credits, Some(0));
        assert_eq!(first.complete.unwrap().0, 0x3e);
        tracker.send(0x200d, || Ok(())).unwrap();
        tracker.received(&[15, 4, 0, 1, 13, 32]);
        tracker.write(&mut raw);
        let next = Report(raw).connections().unwrap();
        assert_eq!((next.credits, next.zero_credits), (Some(1), 1));
    }

    #[test]
    fn count_only_written_commands_and_observe_failure_before_the_host_parser() {
        let tracker = Tracker::default();
        assert!(
            tracker
                .send(0x200d, || Err(io::ErrorKind::WriteZero.into()))
                .is_err()
        );
        let mut event = [0; 21];
        event[..3].copy_from_slice(&[62, 19, 1]);
        tracker
            .send(0x200d, || {
                event[6] = 1; // A phone connected to the TV.
                tracker.received(&event);
                tracker.received(&event[..20]);
                event[3] = 0x3e;
                event[6] = 255; // Undefined on failure.
                tracker.received(&event);
                Ok(())
            })
            .unwrap();
        tracker.send(0x200d, || Ok(())).unwrap();
        tracker.received(&[15, 4, 12, 1, 13, 32]);
        let mut raw = [0; SIZE];
        tracker.write(&mut raw);
        let counts = Report(raw).connections().unwrap();
        assert_eq!((counts.attempts, counts.cancels), (2, 0));
        assert_eq!(counts.complete.unwrap().0, 0x3e);
        assert!(tracker.0.lock().unwrap().pending.is_none());
    }

    #[test]
    fn enhanced_connection_uses_no_peer_fields_and_a_panic_never_waits() {
        let tracker = Tracker::default();
        let mut raw = [0; SIZE];
        let guard = tracker.0.lock().unwrap();
        tracker.write(&mut raw);
        assert!(Report(raw).connections().is_none());
        drop(guard);
        tracker.send(0x200d, || Ok(())).unwrap();
        let mut event = [255; 33];
        event[..4].copy_from_slice(&[62, 31, 10, 0]);
        event[6] = 0;
        tracker.received(&event);
        tracker.write(&mut raw);
        let counts = Report(raw).connections().unwrap();
        assert_eq!(counts.complete.unwrap().0, 0);
        assert_eq!(counts.attempts, 1);
    }
}
