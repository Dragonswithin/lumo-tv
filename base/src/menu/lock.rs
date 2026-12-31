// SPDX-License-Identifier: GPL-2.0-or-later
//! What the menu does with the PIN of the locked inputs: it asks for it, for a new one, and
//! goes on with what the PIN was for.
//!
//! The question is a page like all others, with the keyboard over it from the start. So the
//! remote control, the buttons on the TV and a phone can all give the answer. Who leaves the
//! keyboard also leaves the page. It is only seen while the TV takes no PIN, and then says
//! why. `tv::locks` knows what is locked.
use super::pages::{Entry, Place};
use super::{Menu, STAYS, Typing};
use crate::keyboard::Keyboard;
use crate::tv::locks::{Goal, Tried};
use crate::tv::{Job, Order, Tv};
use std::time::{Duration, Instant};

impl Menu {
    /// Only ask for the PIN, because somebody wants something that needs it.
    pub fn pin(goal: Goal, tv: &Tv, now: Instant) -> Self {
        let mut menu = Self {
            pages: Vec::new(),
            until: now + STAYS,
            ..Self::open(now)
        };
        menu.ask_for_pin(goal, tv, now);
        menu
    }

    pub(super) fn ask_for_pin(&mut self, goal: Goal, tv: &Tv, now: Instant) {
        self.pages.push((Place::Pin(goal), Some(0)));
        if !tv.takes_no_pin() {
            self.type_pin(goal, now);
        }
    }

    pub(super) fn type_pin(&mut self, goal: Goal, now: Instant) {
        let title = match goal {
            Goal::Show(input) => format!("PIN for {input}"),
            Goal::Hub => "PIN for Lumo Hub".into(),
            Goal::App(_) | Goal::Locks | Goal::Reset | Goal::Desktop(_) | Goal::RemoveWebApp(_) => {
                "PIN".into()
            }
        };
        self.type_digits(Entry::EnterPin(goal), Keyboard::pin(&title, false), now);
    }

    pub(super) fn type_new_pin(&mut self, now: Instant) {
        self.type_digits(Entry::NewPin, Keyboard::pin("New PIN", true), now);
    }

    fn type_digits(&mut self, entry: Entry, keyboard: Keyboard, now: Instant) {
        let typing = Typing {
            entry,
            row: None,
            keyboard,
        };
        self.keep(typing, now);
    }

    /// The question is over, whatever came of it.
    pub(super) fn leave_pin(&mut self) {
        self.pages
            .pop_if(|(place, _)| matches!(place, Place::Pin(_)));
    }

    /// Somebody has typed this PIN.
    pub(super) fn use_pin(
        &mut self,
        goal: Goal,
        pin: &str,
        tv: &mut Tv,
        now: Instant,
    ) -> Option<Order> {
        match tv.try_pin(pin, now) {
            Tried::Wrong => {
                tv.say("This is not the PIN.", now);
                self.type_pin(goal, now);
                return None;
            }
            Tried::Pause(pause) => {
                tv.say(&format!("Wrong PIN. Try again in {}.", words(pause)), now);
                self.until = now + STAYS;
                return None;
            }
            Tried::Right => self.leave_pin(),
        }
        match goal {
            Goal::Show(input) => {
                self.pages.clear();
                tv.show_open(input, now)
            }
            Goal::App(ticket) => {
                self.pages.clear();
                tv.approve_app(ticket, now);
                None
            }
            Goal::Hub => {
                self.pages.clear();
                tv.open_hub_with_pin(now)
            }
            Goal::Locks => {
                self.pages.push((Place::Locks, Some(0)));
                self.until = now + STAYS;
                None
            }
            Goal::Reset => Some(Order::Reset),
            Goal::Desktop(job) => {
                self.leave_desktop_question();
                tv.begin_desktop_work(job);
                None
            }
            Goal::RemoveWebApp(number) => {
                let job = Job::Remove(number);
                self.leave_web_app(job);
                tv.begin_package_work(job);
                None
            }
        }
    }

    pub(super) fn use_new_pin(&mut self, pin: &str, tv: &mut Tv, now: Instant) {
        self.until = now + STAYS;
        // The rows of the page are others now.
        if let Some((_, focus)) = self.pages.last_mut() {
            *focus = Some(0);
        }
        match tv.set_pin(Some(pin)) {
            Ok(()) => tv.say("The PIN is set. Now choose what it locks.", now),
            Err(error) => {
                crate::note!("no PIN: {error}");
                tv.say("That did not work.", now);
            }
        }
    }

    pub(super) fn remove_pin(&mut self, tv: &mut Tv, now: Instant) {
        self.pages.pop();
        if tv.set_pin(None).is_ok() {
            tv.say("All inputs are open.", now);
        }
    }
}

/// A pause for a person, not shorter than it is.
fn words(pause: Duration) -> String {
    match pause.as_secs_f32().ceil() as u32 {
        ..=60 => "a minute".into(),
        seconds => format!("{} minutes", seconds.div_ceil(60)),
    }
}
