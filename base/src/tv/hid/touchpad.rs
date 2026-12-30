// SPDX-License-Identifier: GPL-2.0-or-later
//! A phone supplies relative motion. The display's existing timer drives
//! it between batches. No input, coordinates or visit numbers in reports.
use super::{Button, Event, Order, Press, Source, Tv};
use crate::refresh::PICTURE;
use lumo_line::pointer::{Batch, Event as Sample};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

const SILENCE: Duration = Duration::from_secs(1);
const LIMIT: usize = 128;
const RETIRED: usize = 16;

#[derive(Clone)]
enum Pending {
    Motion { dx: i32, dy: i32, by: Instant },
    Action(Event),
}

#[derive(Clone, Default)]
pub(in crate::tv) struct Touchpad {
    visit: Option<(u32, u64)>,
    retired: VecDeque<u32>,
    events: VecDeque<Pending>,
    buttons: [bool; 2],
    due: Option<Instant>,
    expires: Option<Instant>,
    motions: u64,
    pub(super) travel: u64,
}

impl std::fmt::Debug for Touchpad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Touchpad")
    }
}

impl Touchpad {
    pub(in crate::tv) fn after_sleep(&self) -> Self {
        Self {
            visit: self.visit,
            retired: self.retired.clone(),
            motions: self.motions,
            travel: self.travel,
            ..Self::default()
        }
    }

    pub(in crate::tv) fn next(&self) -> Option<Instant> {
        self.due.into_iter().chain(self.expires).min()
    }

    pub(in crate::tv) fn clear(&mut self) {
        self.events.clear();
        self.due = None;
        self.expires = None;
        self.buttons = [false; 2];
    }

    fn push(&mut self, sample: Sample, now: Instant) {
        let action = match sample {
            Sample::Motion { dx: 0, dy: 0 } => return,
            Sample::Motion { dx, dy } => {
                // Count a nonzero input once on admission, even when
                // several reports share a frame or one spans four frames.
                self.motions = self.motions.saturating_add(1);
                // First step now, last step three panel frames later.
                // A newer sample can extend the glide but never postpone
                // the next frame or overtake a button or a wheel.
                let by = now + PICTURE * 3;
                if let Some(Pending::Motion {
                    dx: x,
                    dy: y,
                    by: end,
                }) = self.events.back_mut()
                {
                    *x = x.saturating_add(dx);
                    *y = y.saturating_add(dy);
                    *end = by;
                    return;
                }
                Pending::Motion { dx, dy, by }
            }
            Sample::Wheel { x, y } => Pending::Action(Event::Wheel { x, y }),
            Sample::Button { button, down } => {
                let button = match button {
                    1 => Button::Left,
                    2 => Button::Right,
                    _ => return,
                };
                let press = if down { Press::Down } else { Press::Up };
                Pending::Action(Event::Button(button, press))
            }
            Sample::Cancel => Pending::Action(Event::Cancel),
        };
        self.events.push_back(action);
        self.due.get_or_insert(now);
    }

    fn take(&mut self, now: Instant) -> Option<Event> {
        while self.due.is_some_and(|due| due <= now) {
            match self.events.pop_front()? {
                Pending::Motion { dx, dy, by } if now < by => {
                    // Keep the signed remainder. Late frames catch up and
                    // the final step takes exactly what is still owed.
                    let frames = 1 + (by - now).as_nanos().div_ceil(PICTURE.as_nanos()) as i32;
                    let (x, y) = (dx / frames, dy / frames);
                    self.events.push_front(Pending::Motion {
                        dx: dx - x,
                        dy: dy - y,
                        by,
                    });
                    self.due = Some(by.min(now + PICTURE));
                    return Some(Event::Motion { dx: x, dy: y });
                }
                Pending::Motion { dx, dy, .. } => {
                    self.due = (!self.events.is_empty()).then_some(now);
                    return Some(Event::Motion { dx, dy });
                }
                Pending::Action(event) => {
                    self.due = (!self.events.is_empty()).then_some(now);
                    if let Event::Button(button, press) = event {
                        let held = &mut self.buttons[usize::from(button == Button::Right)];
                        let down = press == Press::Down;
                        if *held == down {
                            continue;
                        }
                        *held = down;
                    } else if event == Event::Cancel {
                        self.buttons = [false; 2];
                    }
                    return Some(event);
                }
            }
        }
        None
    }
}

impl Tv {
    pub(in crate::tv) fn touchpad_count(&self) -> u64 {
        self.touchpad.motions
    }

    pub(in crate::tv) fn touchpad_travel(&self) -> u64 {
        self.touchpad.travel
    }

    pub(in crate::tv) fn pointer_available(&self) -> bool {
        self.accepts_pointer()
            && self
                .menu
                .as_ref()
                .is_none_or(|m| !m.is_opening() && !m.radio_open())
            && (self.choice.is_some() || self.menu.is_some() || self.hub_ready())
    }

    fn release_touchpad(&mut self) {
        self.touchpad.clear();
        if self.pointer.source == Source::Touchpad {
            self.pointer.release();
        }
    }

    pub(in crate::tv) fn touchpad(
        &mut self,
        batch: Batch,
        now: Instant,
    ) -> Result<Option<Order>, &'static str> {
        if self.touchpad.retired.contains(&batch.visit) {
            return Ok(None);
        }
        if let Some((visit, seq)) = self.touchpad.visit {
            if visit != batch.visit {
                self.release_touchpad();
                if self.touchpad.retired.len() == RETIRED {
                    self.touchpad.retired.pop_front();
                }
                self.touchpad.retired.push_back(visit);
                self.touchpad.visit = None;
            } else if batch.seq <= seq {
                // A retry is an acknowledgement, never a keepalive.
                return Ok(None);
            }
        }
        let mut samples = batch.events.as_slice();
        if self.touchpad.expires.is_some_and(|end| end <= now) {
            self.release_touchpad();
        }
        // A leading Cancel immediately discards a pending gesture. A
        // later one follows earlier presses and releases in this batch.
        if let [Sample::Cancel, rest @ ..] = samples {
            self.release_touchpad();
            samples = rest;
        }
        let blocked = if !self.pointer_available() {
            Some("unavailable")
        } else if samples.len() > LIMIT - self.touchpad.events.len()
            || !samples.is_empty()
                && self.pointer.source == Source::Mouse
                && self.pointer.down.is_some()
        {
            Some("busy")
        } else {
            None
        };
        if let Some(reason) = blocked {
            self.release_touchpad();
            // An ending Cancel must be safe even after the menu closed.
            if batch.events.last() != Some(&Sample::Cancel) {
                return Err(reason);
            }
            samples = &[];
        }
        self.touchpad.visit = Some((batch.visit, batch.seq));
        if samples.is_empty() && !batch.events.is_empty() {
            return Ok(None);
        }
        for &event in samples {
            self.touchpad.push(event, now);
        }
        self.touchpad.expires = Some(now + SILENCE);
        Ok(self.touchpad_frame(now))
    }

    pub(in crate::tv) fn touchpad_frame(&mut self, now: Instant) -> Option<Order> {
        let expires = self.touchpad.expires?;
        if now >= expires || !self.pointer_available() {
            self.release_touchpad();
            return None;
        }
        while let Some(event) = self.touchpad.take(now) {
            let order = self.hid_from(Source::Touchpad, event, now);
            if order.is_some()
                || matches!(
                    event,
                    Event::Button(Button::Left, Press::Up)
                        | Event::Button(Button::Right, Press::Down)
                        | Event::Wheel { .. }
                )
            {
                // A navigation can replace the targets. Give the main
                // loop its Order and a frame before the next action.
                if self.touchpad.events.len() == 1
                    && matches!(
                        self.touchpad.events.front(),
                        Some(Pending::Action(Event::Cancel))
                    )
                {
                    self.release_touchpad();
                } else if let Some(due) = self.touchpad.due.as_mut() {
                    *due = now + PICTURE;
                }
                return order;
            }
        }
        None
    }
}
