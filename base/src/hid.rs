// SPDX-License-Identifier: GPL-2.0-or-later
//! Local input for the TV, the accepting foreground page and the optional
//! desktop. Never put these events in a log, a report or a remote readback.
//!
//! `evdev` reads what is connected over USB, `radio` what Bluetooth brings, and
//! `keys` finds what a report means to the TV. Both go through a `Queue` to the
//! main loop, and `Tv::hid_report` decides there who gets each report.
use crate::controller::Press;
use crate::keys::Key;
use crate::refresh::PICTURE;
use crate::tv::{Order, Tv};
use lumo_line::hid::Input;
use std::collections::VecDeque;
use std::io::{Result, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::Instant;

mod evdev;
mod keys;
pub mod radio;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    Back,
    Forward,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Key(Key, Press),
    Text(char),
    Boundary {
        end: bool,
    },
    Backspace,
    Delete,
    Tab {
        reverse: bool,
    },
    Next,
    Previous,
    Motion {
        dx: i32,
        dy: i32,
    },
    /// 120 units per detent. Positive is right and up.
    Wheel {
        x: i32,
        y: i32,
    },
    Button(Button, Press),
    /// Release held actions without completing a click.
    Cancel,
}

/// One report of a local device and what it means to the TV, if anything. The
/// desktop takes the report itself, because it has its own keyboard layout.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Local {
    pub report: Input,
    pub event: Option<Event>,
}

/// For a report that means the same for every device. A key needs `keys`.
impl From<Input> for Local {
    fn from(report: Input) -> Self {
        let event = match report {
            Input::Motion { dx, dy } => Some(Event::Motion { dx, dy }),
            Input::Wheel { x, y } => Some(Event::Wheel { x, y }),
            Input::Cancel => Some(Event::Cancel),
            Input::Key { .. } | Input::Controller { .. } => None,
        };
        Self { report, event }
    }
}

/// The worker and TV exchange one wake and acknowledgment at a time.
/// Even a busy mouse cannot fill the main channel or delay other sources.
pub struct Receiver {
    pending: Arc<Mutex<Queue>>,
    back: UnixStream,
}

impl Receiver {
    /// One report per turn so each gets its own order, just like the remote.
    pub fn take(&mut self, tv: &mut Tv, now: Instant) -> Option<Order> {
        let (local, attached) = {
            let mut queue = self.pending.lock().ok()?;
            (queue.pop(now), queue.attached)
        };
        let _ = self.back.write_all(&[1]);
        tv.wired_controls(attached);
        tv.hid_report(local?, now)
    }
}

// Only a failed listener merits a line. Never include input, device
// names or the contents of the error.
fn unavailable(error: &std::io::Error) {
    crate::note!("local keyboard and mouse unavailable ({})", error.kind());
}

pub fn listen(wake: impl Fn() -> bool + Send + 'static) -> Result<Receiver> {
    let (back, ack) = UnixStream::pair().inspect_err(unavailable)?;
    let pending = Arc::new(Mutex::new(Queue::default()));
    let shared = pending.clone();
    std::thread::Builder::new()
        .name("input".into())
        .spawn(move || {
            if evdev::listen(ack, &shared, &wake)
                .inspect_err(unavailable)
                .is_err()
                && let Ok(mut queue) = shared.lock()
            {
                // A failed listener must never leave a drag in progress.
                queue.cancel();
                queue.attach(false);
                drop(queue);
                wake();
            }
        })
        .inspect_err(unavailable)?;
    Ok(Receiver { pending, back })
}

// Even a full burst from a fast keyboard fits. Beyond this point a
// disconnected or stalled reader mustn't leave unbounded input behind.
const LIMIT: usize = 256;

#[derive(Default)]
struct Queue {
    events: VecDeque<Local>,
    motion: Option<Instant>,
    wheel: Option<Instant>,
    overrun: bool,
    /// Whether a keyboard or a mouse is connected, and whether that is news.
    attached: bool,
    changed: bool,
}

impl Queue {
    fn cancel(&mut self) {
        self.events.clear();
        self.events.push_back(Input::Cancel.into());
    }

    fn attach(&mut self, attached: bool) {
        self.changed |= self.attached != attached;
        self.attached = attached;
    }

    fn push(&mut self, local: Local) {
        if self.overrun {
            return;
        }
        // Accumulate relative reports only up to a press or release.
        // Moving before a click and dragging after it are distinct.
        if matches!(local.report, Input::Motion { .. } | Input::Wheel { .. }) {
            for item in self.events.iter_mut().rev() {
                let sum = match (item.report, local.report) {
                    (Input::Motion { dx: x, dy: y }, Input::Motion { dx, dy }) => Input::Motion {
                        dx: x.saturating_add(dx),
                        dy: y.saturating_add(dy),
                    },
                    (Input::Wheel { x, y }, Input::Wheel { x: dx, y: dy }) => Input::Wheel {
                        x: x.saturating_add(dx),
                        y: y.saturating_add(dy),
                    },
                    (Input::Motion { .. } | Input::Wheel { .. }, _) => continue,
                    _ => break,
                };
                *item = sum.into();
                return;
            }
        }
        if self.events.len() == LIMIT {
            self.cancel();
            self.overrun = true;
        } else {
            self.events.push_back(local);
        }
    }

    /// None means ready. Otherwise sleep until the next movement is due,
    /// or indefinitely (-1) when no event is pending.
    fn wait(&self, now: Instant) -> Option<i32> {
        if self.changed {
            return None;
        }
        let due = match self.events.front().map(|local| local.report) {
            Some(Input::Motion { .. }) => self.motion?,
            Some(Input::Wheel { .. }) => self.wheel?,
            Some(_) => return None,
            None => return Some(-1),
        };
        (due > now).then(|| (due - now).as_micros().div_ceil(1000).max(1) as i32)
    }

    fn pop(&mut self, now: Instant) -> Option<Local> {
        self.changed = false;
        let local = self.events.pop_front()?;
        match local.report {
            Input::Motion { .. } => self.motion = Some(now + PICTURE),
            Input::Wheel { .. } => self.wheel = Some(now + PICTURE),
            _ => {}
        }
        Some(local)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: u16, value: i32) -> Local {
        Local {
            report: Input::Key { code, value },
            event: None,
        }
    }

    #[test]
    fn one_motion_per_picture_even_after_a_late_read_and_a_click_in_between() {
        let mut queue = Queue::default();
        let begin = Instant::now();
        assert!(queue.wait(begin) == Some(-1));
        for _ in 0..1000 {
            queue.push(Input::Motion { dx: 3, dy: -4 }.into());
            queue.push(Input::Wheel { x: 0, y: 1 }.into());
        }
        queue.push(key(272, 1));
        let second = Local::from(Input::Motion { dx: 6, dy: 9 });
        queue.push(second);
        queue.push(key(272, 0));
        assert!(queue.wait(begin).is_none());
        let late = begin + PICTURE * 3;
        let sum = queue.pop(late).unwrap();
        assert!(
            sum.report
                == Input::Motion {
                    dx: 3000,
                    dy: -4000
                }
        );
        assert!(
            sum.event
                == Some(Event::Motion {
                    dx: 3000,
                    dy: -4000
                })
        );
        assert!(queue.pop(late) == Some(Input::Wheel { x: 0, y: 1000 }.into()));
        assert!(queue.pop(late) == Some(key(272, 1)));
        assert!(queue.wait(late).is_some_and(|ms| ms > 0));
        assert!(queue.wait(late + PICTURE).is_none());
        assert!(queue.pop(late + PICTURE) == Some(second));
        assert!(queue.pop(late + PICTURE) == Some(key(272, 0)));
        assert!(queue.wait(late + PICTURE) == Some(-1));
    }

    #[test]
    fn overload_releases_pending_actions_before_the_next_batch() {
        let mut queue = Queue::default();
        for _ in 0..2 * LIMIT {
            queue.push(key(14, 1));
        }
        assert!(std::mem::take(&mut queue.overrun));
        queue.push(key(111, 1));
        assert!(queue.pop(Instant::now()) == Some(Input::Cancel.into()));
        assert!(queue.pop(Instant::now()) == Some(key(111, 1)));
        assert!(queue.events.is_empty());
    }

    #[test]
    fn a_keyboard_that_comes_or_goes_wakes_the_tv_once() {
        let mut queue = Queue::default();
        let now = Instant::now();
        for attached in [true, false] {
            queue.attach(attached);
            assert!(queue.wait(now).is_none());
            assert!(queue.pop(now).is_none());
            queue.attach(attached);
            assert!(queue.wait(now) == Some(-1));
        }
    }
}
