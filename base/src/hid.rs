// SPDX-License-Identifier: GPL-2.0-or-later
//! Local input for the TV and the accepting foreground page. Never put
//! these events in a log, a report or a remote readback.
use crate::controller::Press;
use crate::keys::Key;
use crate::refresh::PICTURE;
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

/// The worker and TV exchange one wake and acknowledgment at a time.
/// Even a busy mouse cannot fill the main channel or delay other sources.
pub struct Receiver {
    pending: Arc<Mutex<Queue>>,
    back: UnixStream,
}

impl Receiver {
    /// One event per turn so each gets its own order, just like the remote.
    pub fn take(&mut self) -> Option<Event> {
        let event = self.pending.lock().ok()?.pop(Instant::now());
        let _ = self.back.write_all(&[1]);
        event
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
    events: VecDeque<Event>,
    motion: Option<Instant>,
    wheel: Option<Instant>,
    overrun: bool,
}

impl Queue {
    fn cancel(&mut self) {
        self.events.clear();
        self.events.push_back(Event::Cancel);
    }

    fn push(&mut self, event: Event) {
        if self.overrun {
            return;
        }
        // Accumulate relative reports only up to a press or release.
        // Moving before a click and dragging after it are distinct.
        if matches!(event, Event::Motion { .. } | Event::Wheel { .. }) {
            for item in self.events.iter_mut().rev() {
                match (item, event) {
                    (Event::Motion { dx: x, dy: y }, Event::Motion { dx, dy })
                    | (Event::Wheel { x, y }, Event::Wheel { x: dx, y: dy }) => {
                        *x = x.saturating_add(dx);
                        *y = y.saturating_add(dy);
                        return;
                    }
                    (Event::Motion { .. } | Event::Wheel { .. }, _) => {}
                    _ => break,
                }
            }
        }
        if self.events.len() == LIMIT {
            self.cancel();
            self.overrun = true;
        } else {
            self.events.push_back(event);
        }
    }

    /// None means ready. Otherwise sleep until the next movement is due,
    /// or indefinitely (-1) when no event is pending.
    fn wait(&self, now: Instant) -> Option<i32> {
        let due = match self.events.front() {
            Some(Event::Motion { .. }) => self.motion?,
            Some(Event::Wheel { .. }) => self.wheel?,
            Some(_) => return None,
            None => return Some(-1),
        };
        (due > now).then(|| (due - now).as_micros().div_ceil(1000).max(1) as i32)
    }

    fn pop(&mut self, now: Instant) -> Option<Event> {
        let event = self.events.pop_front()?;
        match event {
            Event::Motion { .. } => self.motion = Some(now + PICTURE),
            Event::Wheel { .. } => self.wheel = Some(now + PICTURE),
            _ => {}
        }
        Some(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_motion_per_picture_even_after_a_late_read_and_a_click_in_between() {
        let mut queue = Queue::default();
        let begin = Instant::now();
        assert!(queue.wait(begin) == Some(-1));
        for _ in 0..1000 {
            queue.push(Event::Motion { dx: 3, dy: -4 });
            queue.push(Event::Wheel { x: 0, y: 1 });
        }
        queue.push(Event::Button(Button::Left, Press::Down));
        let second = Event::Motion { dx: 6, dy: 9 };
        queue.push(second);
        queue.push(Event::Button(Button::Left, Press::Up));
        assert!(queue.wait(begin).is_none());
        let late = begin + PICTURE * 3;
        assert!(
            queue.pop(late)
                == Some(Event::Motion {
                    dx: 3000,
                    dy: -4000
                })
        );
        assert!(queue.pop(late) == Some(Event::Wheel { x: 0, y: 1000 }));
        assert!(queue.pop(late) == Some(Event::Button(Button::Left, Press::Down)));
        assert!(queue.wait(late).is_some_and(|ms| ms > 0));
        assert!(queue.wait(late + PICTURE).is_none());
        assert!(queue.pop(late + PICTURE) == Some(second));
        assert!(queue.pop(late + PICTURE) == Some(Event::Button(Button::Left, Press::Up)));
        assert!(queue.wait(late + PICTURE) == Some(-1));
    }

    #[test]
    fn overload_releases_pending_actions_before_the_next_batch() {
        let mut queue = Queue::default();
        for _ in 0..2 * LIMIT {
            queue.push(Event::Backspace);
        }
        assert!(std::mem::take(&mut queue.overrun));
        queue.push(Event::Delete);
        assert!(queue.pop(Instant::now()) == Some(Event::Cancel));
        assert!(queue.pop(Instant::now()) == Some(Event::Delete));
        assert!(queue.events.is_empty());
    }
}
