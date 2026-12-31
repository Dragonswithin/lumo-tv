// SPDX-License-Identifier: GPL-2.0-or-later
//! What happens to an open desktop before the TV loses its power or starts again. Its windows
//! close first. If one has unsaved work, a question comes up in the menu, see `Sheet::Unsaved`
//! in `menu/desktop.rs`. In Quick Start the TV keeps its power and the desktop stays paused,
//! so there is nothing to ask.
//!
//! Without an answer it depends on who wanted this. After Power the desktop closes and the TV
//! turns off. A timer or another device never discards work: the TV looks switched off, as it
//! does in Quick Start, and the desktop waits. A restart doesn't happen.
//!
//! An update asks for its restart itself, again and again while the windows close, and gives up
//! after some seconds. So it gets no question, and only its own order restarts the TV.
//!
//! `Tv::pass` carries it on. `desktop_wish` has the words for the desktop's program. A factory
//! reset doesn't come here, because its page says that everything goes.
use super::{Key, Tv};
use crate::menu::Menu;
use crate::settings::general::POWER_MODE;
use crate::tv::Order;
use crate::tv::hub::{CARD, ROOT};
use lumo_line::desktop::End;
use lumo_start::restart::CLOSING as ASK_AGAIN;
use std::time::{Duration, Instant};

/// The desktop gives its windows two seconds and answers. One that says nothing for this long
/// is taken for one with unsaved work.
const LIMIT: Duration = Duration::from_secs(10);
/// The same for one that has left the memory. It first takes up to 20 seconds to come back.
const FAR: Duration = Duration::from_secs(25);
/// How long somebody may take for the PIN of the Hub on the way back to the desktop.
const WAY_BACK: Duration = Duration::from_secs(60);
/// How much longer the program of an update has for its next order. After that it is gone.
const GONE: Duration = Duration::from_secs(5);
const UNSAVED: &str = "Desktop has unsaved changes";
const CLOSING: &str = "Closing Desktop";
const NO_RESTART: &str = "The TV didn’t restart, because Desktop has unsaved changes.";

/// Who wants the TV to turn off or to start again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Cause {
    /// A person, now.
    Power,
    /// Time, or a device that has turned off. Maybe nobody is there.
    Timer,
    /// A person has chosen this order.
    Restart(Order),
    /// The owner's updater, which asks again.
    Update,
}

/// What the desktop's program has to hear about it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Leave {
    Close(End),
    /// Close with everything that isn't saved.
    GiveUp,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Leaving {
    cause: Cause,
    stage: Stage,
}

#[derive(Clone, Copy, Debug)]
enum Stage {
    /// The windows have until then to close.
    Asked(Instant),
    /// The question is in the menu.
    Question,
    /// It closes with its unsaved work, and has until then.
    GivingUp(Instant),
}

impl Leaving {
    pub(super) fn words(self) -> Leave {
        match (self.stage, self.cause) {
            (Stage::GivingUp(_), _) => Leave::GiveUp,
            (_, Cause::Timer) => Leave::Close(End::Timer),
            _ => Leave::Close(End::Power),
        }
    }
}

impl Tv {
    /// Turn off in the way that a person has chosen. No order means that the desktop comes first.
    pub(in crate::tv) fn turn_off(&mut self, cause: Cause, now: Instant) -> Option<Order> {
        if self.value(&POWER_MODE) != 0 {
            return Some(self.switch_off(now));
        }
        self.leave_for(cause, now)
    }

    /// The same for an order that starts the TV again.
    pub(crate) fn restart(&mut self, order: Order, now: Instant) -> Option<Order> {
        self.leave_for(Cause::Restart(order), now)
    }

    /// Whether something can be open in it. Before its first picture there is nothing.
    pub(in crate::tv) fn desktop_can_lose_work(&self) -> bool {
        let run = self.desktop.run.as_ref();
        run.is_some_and(|run| run.until.is_none())
    }

    /// Who wants it, for the page with the question.
    pub(crate) fn desktop_leaves_for(&self) -> Option<Cause> {
        self.desktop.leaving.map(|leaving| leaving.cause)
    }

    /// The restart for an update, or why it can't be now. All is decided here and not in
    /// `pass_leaving`, because the TV can also be in standby.
    pub(in crate::tv) fn restart_for_update(
        &mut self,
        now: Instant,
    ) -> Result<Order, &'static str> {
        let run = self.desktop.run.as_ref();
        let is_unsaved = run.is_some_and(|run| run.is_unsaved);
        match self.desktop.leaving {
            _ if !self.desktop_can_lose_work() => Ok(self.go(Cause::Update, now)),
            None => self.leave_for(Cause::Update, now).ok_or(ASK_AGAIN),
            Some(Leaving {
                cause: Cause::Update,
                stage: Stage::Asked(until),
            }) if is_unsaved || until <= now => {
                self.desktop.leaving = None;
                if self.screen_on() {
                    self.say(NO_RESTART, now);
                }
                Err(UNSAVED)
            }
            Some(leaving) if matches!(leaving.stage, Stage::Question) => Err(UNSAVED),
            Some(_) => Err(ASK_AGAIN),
        }
    }

    fn leave_for(&mut self, cause: Cause, now: Instant) -> Option<Order> {
        if !self.desktop_can_lose_work() {
            return Some(self.go(cause, now));
        }
        if let Some(leaving) = &mut self.desktop.leaving {
            // A timer never takes back what a person wants.
            if cause == Cause::Timer || cause == leaving.cause {
                return None;
            }
            leaving.cause = cause;
            if matches!(leaving.stage, Stage::Question) {
                self.menu = Some(Menu::unsaved(now));
            }
            return None;
        }
        let mut limit = LIMIT;
        if let Some(run) = &mut self.desktop.run {
            // It answers again.
            run.is_unsaved = false;
            limit = if run.is_away { FAR } else { LIMIT };
        }
        let stage = Stage::Asked(now + limit);
        self.desktop.leaving = Some(Leaving { cause, stage });
        self.desktop.wanted = None;
        if cause != Cause::Timer && (cause != Cause::Update || self.screen_on()) {
            self.say(CLOSING, now);
        }
        None
    }

    fn go(&mut self, cause: Cause, now: Instant) -> Order {
        self.desktop.leaving = None;
        match cause {
            Cause::Restart(order) => order,
            Cause::Update => Order::Restart,
            Cause::Power | Cause::Timer => self.switch_off(now),
        }
    }

    /// Call it whenever time passes, after the menu had its turn.
    pub(in crate::tv) fn pass_leaving(&mut self, now: Instant) -> Option<Order> {
        let Some(Leaving { cause, stage }) = self.desktop.leaving else {
            return self.find_desktop(now);
        };
        if cause == Cause::Update {
            let until = self.leaving_until();
            if self.desktop.run.is_none() || until.is_some_and(|until| until <= now) {
                self.desktop.leaving = None;
            }
            return None;
        }
        let Some(run) = &self.desktop.run else {
            return Some(self.go(cause, now));
        };
        match stage {
            Stage::Asked(until) if run.is_unsaved || until <= now => self.ask_about_work(now),
            Stage::GivingUp(until) if until <= now => Some(self.go(cause, now)),
            // Somebody has left the question for something else, so the TV stays on.
            Stage::Question if !self.menu.as_ref().is_some_and(Menu::asks_about_work) => {
                self.desktop.leaving = None;
                None
            }
            _ => None,
        }
    }

    /// When `pass_leaving` has something to do again.
    pub(in crate::tv) fn leaving_until(&self) -> Option<Instant> {
        let Leaving { cause, stage } = self.desktop.leaving?;
        match stage {
            Stage::Asked(until) if cause == Cause::Update => Some(until + GONE),
            Stage::Asked(until) | Stage::GivingUp(until) => Some(until),
            Stage::Question => None,
        }
    }

    fn ask_about_work(&mut self, now: Instant) -> Option<Order> {
        let leaving = self.desktop.leaving.as_mut()?;
        if leaving.cause == Cause::Timer && self.listening {
            // The screen is dark on purpose, maybe because somebody sleeps.
            return self.nobody_answers(now);
        }
        leaving.stage = Stage::Question;
        self.notice = None;
        (self.choice, self.menu) = (None, Some(Menu::unsaved(now)));
        self.set_listening(false, now)
            .then_some(Order::Screen(true))
    }

    /// The question was on the screen long enough.
    pub(in crate::tv) fn nobody_answers(&mut self, now: Instant) -> Option<Order> {
        match self.desktop.leaving?.cause {
            Cause::Power => self.give_up_work(now),
            Cause::Timer => {
                self.desktop.leaving = None;
                Some(self.look_off(now))
            }
            Cause::Restart(_) | Cause::Update => {
                self.desktop.leaving = None;
                self.say(NO_RESTART, now);
                None
            }
        }
    }

    /// The answer that closes the desktop. It still ends in order, so Home is written out.
    pub(crate) fn give_up_work(&mut self, now: Instant) -> Option<Order> {
        self.desktop.leaving.as_mut()?.stage = Stage::GivingUp(now + LIMIT);
        self.say(CLOSING, now);
        None
    }

    /// The answer that leads to the desktop, so that somebody can save.
    pub(crate) fn return_to_work(&mut self, now: Instant) -> Option<Order> {
        self.desktop.leaving = None;
        if self.desktop_shown() {
            return None;
        }
        // Like a person who goes to the Hub and presses OK on the card, also with their PINs.
        self.desktop.wanted = Some(now + WAY_BACK);
        self.home_hub(now)
    }

    fn find_desktop(&mut self, now: Instant) -> Option<Order> {
        let until = self.desktop.wanted?;
        if until <= now || self.hub.is_none() && self.menu.is_none() {
            self.desktop.wanted = None;
            return None;
        }
        let ready = self.hub_ready();
        let visit = self.hub.as_mut()?;
        // The first page of the Hub has no name either before it has come.
        if !ready || visit.read_web || visit.busy() {
            return None;
        }
        self.desktop.wanted = None;
        if visit.name != ROOT || visit.has_app() {
            return None;
        }
        visit.focus = Some(visit.page.rows.iter().position(|row| row.id == CARD)?);
        self.act_in_hub(Key::Ok, false, now)
    }

    /// Whether this key does nothing more, because the desktop is closing for a moment. Any key
    /// keeps the TV on if only a timer wants to turn it off.
    pub(in crate::tv) fn leaving_takes(&mut self, key: Key, now: Instant) -> bool {
        let Some(Leaving { cause, stage }) = self.desktop.leaving else {
            return false;
        };
        if matches!(stage, Stage::Question) || matches!(key, Key::Power | Key::Off) {
            return false;
        }
        if cause == Cause::Timer {
            self.desktop.leaving = None;
            self.say("The TV stays on.", now);
        }
        true
    }
}

#[cfg(test)]
mod tests;
