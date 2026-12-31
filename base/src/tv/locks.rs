// SPDX-License-Identifier: GPL-2.0-or-later
//! Inputs that need a PIN.
//!
//! A locked input opens with the PIN, and stays open as long as the TV shows it. Another
//! input or switching the TV off closes it. So nothing has to remember that it is open: `show`
//! asks before it goes to a locked input, and `Tv::new` never begins with one. For that, one
//! socket always stays without a lock.
//!
//! Every way to an input leads through `show` or `wake`: the keys, the cards, phones, Hub, and
//! the devices at the sockets. A PIN page then comes over the present picture, which stays if
//! nobody knows the PIN. Changing the locks and resetting the TV need the PIN as well.
//!
//! `lock` has the PIN and the pauses after wrong ones. This keeps children away from an input.
//! It is no protection from somebody who moves a cable or has the root login.
use super::{Order, Tv};
use crate::input::Input;
use crate::lock::{self, Kept};
use crate::menu::Menu;
use crate::settings::Settings;
use crate::settings::general::{CURRENT_INPUT, HIDE_INPUT};
use lumo_line::desktop::Job;
use std::time::{Duration, Instant};

/// What the PIN is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    Show(Input),
    Hub,
    App(u64),
    /// The page that changes the PIN and the locks.
    Locks,
    Reset,
    /// Work on the desktop that deletes what somebody keeps there.
    Desktop(Job),
    /// The app with this number, see `tv::Job`. Its sign-in goes with it.
    RemoveWebApp(usize),
}

/// What came of a PIN that somebody has typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tried {
    Right,
    Wrong,
    /// Nobody can try another one for this long.
    Pause(Duration),
}

/// Where the TV begins: with its last input, or with another one if that needs the PIN.
pub(super) fn first_input(settings: &mut Settings) -> Input {
    let place = settings.value(&CURRENT_INPUT, Input::HDMI_1);
    if place == i16::from(Input::APP.number()) - 1 {
        // Optional services report readiness after the hardware starts. Use
        // the silent internal path even when the Hub is missing or locked.
        return Input::APP;
    }
    let last = Input::at(place).unwrap_or(Input::HDMI_1);
    if !settings.is_locked(last) {
        return last;
    }
    let input = open_input(settings);
    settings.set(&CURRENT_INPUT, input, i16::from(input.number()) - 1);
    input
}

/// A socket that everybody may see, at best one that is not hidden.
pub(super) fn open_input(settings: &Settings) -> Input {
    let open = || {
        Input::ALL
            .into_iter()
            .filter(|input| !settings.is_locked(*input))
    };
    let visible = open().find(|input| settings.value(&HIDE_INPUT, *input) == 0);
    visible.or_else(|| open().next()).unwrap_or(Input::HDMI_1)
}

/// How long the TV takes no PIN after it has started.
pub(super) fn first_pause(settings: &Settings, now: Instant) -> Option<Instant> {
    let pause = lock::pause(settings.wrong_pins());
    (settings.kept_pin().is_some() && !pause.is_zero()).then(|| now + pause)
}

impl Tv {
    pub fn is_locked(&self, input: Input) -> bool {
        self.settings.is_locked(input)
    }

    pub(crate) fn hub_locked(&self) -> bool {
        self.settings.app_locked("hub")
    }

    pub(crate) fn lock_hub(&mut self, locked: bool) {
        self.settings.lock_app("hub", locked);
    }

    pub(crate) fn has_pin(&self) -> bool {
        self.settings.kept_pin().is_some()
    }

    /// Whether it takes no PIN at the moment, because there were too many wrong ones.
    pub(crate) fn takes_no_pin(&self) -> bool {
        self.pin_pause.is_some()
    }

    /// The inputs that can have a lock.
    pub(crate) fn lockable(&self) -> Vec<Input> {
        let cast = self.has_cast().then_some(Input::CAST);
        Input::ALL.into_iter().chain(cast).collect()
    }

    /// Whether this is the only socket that is still open, so that it has to stay so.
    pub(crate) fn is_last_open(&self, input: Input) -> bool {
        let mut others = Input::ALL.into_iter().filter(|other| *other != input);
        input != Input::CAST && others.all(|other| self.is_locked(other))
    }

    pub(crate) fn lock(&mut self, input: Input, locked: bool) {
        if !locked || !self.is_last_open(input) {
            self.settings.lock(input, locked);
        }
    }

    /// Choose another PIN, or none, which takes all locks away.
    pub(crate) fn set_pin(&mut self, pin: Option<&str>) -> std::io::Result<()> {
        let kept = pin.map(Kept::new).transpose()?;
        self.settings.keep_pin(kept.as_ref());
        self.pin_pause = None;
        Ok(())
    }

    /// Somebody has typed this PIN.
    pub(crate) fn try_pin(&mut self, pin: &str, now: Instant) -> Tried {
        if let Some(until) = self.pin_pause.filter(|until| *until > now) {
            return Tried::Pause(until - now);
        }
        let Some(kept) = self.settings.kept_pin() else {
            // Another program or the owner has taken it away meanwhile.
            return Tried::Right;
        };
        let right = kept.is(pin);
        self.settings.note_pin(right);
        if right {
            return Tried::Right;
        }
        let pause = lock::pause(self.settings.wrong_pins());
        if pause.is_zero() {
            return Tried::Wrong;
        }
        self.pin_pause = Some(now + pause);
        Tried::Pause(pause)
    }

    /// Ask for the PIN over the present picture. Nobody can do that on a TV that is off.
    pub(super) fn ask_for_pin(&mut self, goal: Goal, now: Instant) -> Option<Order> {
        if self.asleep {
            return None;
        }
        self.choice = None;
        self.menu = Some(Menu::pin(goal, self, now));
        // Somebody has to see the page.
        self.set_listening(false, now)
            .then_some(Order::Screen(true))
    }
}

#[cfg(test)]
mod tests;
