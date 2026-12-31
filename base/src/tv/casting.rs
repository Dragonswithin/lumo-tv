// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV does by itself when somebody casts to it.
//!
//! `lumo-cast` says when somebody starts something on Google's receiver, and when nothing of that
//! runs any more. The TV changes to Chromecast and later back, so nobody has to choose the input
//! for a film from their phone. `SHOW_CASTS` is the owner's switch for it.
//!
//! What a person chooses always counts more. `Tv::show` tells `Casting` about every other input,
//! whoever has chosen it: a key, a phone or a device at a socket. Lumo Hub is an input here, too.
//!
//! - Who chooses something else during a cast has peace from it. The next cast is a new one.
//! - The TV goes back only if nobody has chosen anything since it changed by itself. It waits until
//!   a person has left the menu, and does not light up a dark screen for it.
//! - Nothing here opens an input that needs the PIN, see `locks`. A cast to a locked Chromecast only
//!   gets a sentence on the screen, and turns no TV on. If the input before is a locked one, the TV
//!   stays on Chromecast.
//!
//! A TV that is off turns on for a cast if the owner wants that, `WAKE_FOR_CASTS`, and begins with
//! Chromecast. Only a phone or another program in the same network can do so, because the receiver
//! starts things by itself, too. After the cast nobody needs the TV any more, so `timers` turns it
//! off again. It stays on if somebody has pressed a key or chosen an input meanwhile. Another change
//! of a setting does not count, because home automation does that whenever a TV turns on.
//!
//! An app that fails, or a phone that tries again and again, must not make the TV change to and fro.
//! What begins within `GAP` still belongs to the same cast. If a cast comes later than that, but
//! soon after the TV has gone back, the TV waits twice as long the next time.
//!
//! A film that fails, or that shows no picture for `NO_PICTURE`, gets a sentence and otherwise stays
//! as it is, because the app can still be busy with it. Back then leads to the input before, if the
//! TV has changed by itself. `media::CastMovie` says which films the TV hears of.
use super::missing::CHANGE_TAKES;
use super::{NOTICE_STAYS, OffCause, Order, Tv};
use crate::input::Input;
use crate::settings::cast::{SHOW_CASTS, WAKE_FOR_CASTS};
use crate::worker::CastMovie;
use std::time::{Duration, Instant};

/// The next video of a phone can be a new start for the receiver. That took a second in the logs of
/// real casts, and the change of the input takes about four.
const GAP: Duration = Duration::from_secs(5);
/// The longest wait before the TV goes back. A cast that begins within this time after that comes
/// soon.
const LONGEST: Duration = Duration::from_secs(60);
/// Cold start can include a clock check. Give it the same first-response
/// budget as the other supervised services.
const STARTUP: Duration = Duration::from_secs(30);
/// A healthy idle receiver can restart after a settings change. The
/// first reply took up to ten seconds. Allow two more for supervision.
const RESTART: Duration = Duration::from_secs(12);
/// The slowest film that did begin on the TV took 24.4 s from the phone's request, see
/// `docs/changes/cast-streaming.md`. This time starts a little later, with the receiver's player.
const NO_PICTURE: Duration = Duration::from_secs(30);
/// Somebody may look at the phone at first, and this sentence comes at a time that nobody expects.
const EXPLAINS: Duration = Duration::from_secs(10);
pub(super) const OFFLINE: &str = "To use Chromecast, turn on Network in Settings.";
const RECEIVER: &str = "Chromecast could not start. Check Network and try again.";
const MEDIA: &str = "This cast could not play. Try another video.";
const BACK: &str = "Video failed. Try another or press Back to return.";
const SLOW: &str = "This video is not loading. Try again or choose another input.";
const SLOW_BACK: &str = "This video is not loading. Press Back to return.";
/// The sentences that are wrong as soon as a film begins.
const ABOUT_FILM: [&str; 4] = [MEDIA, BACK, SLOW, SLOW_BACK];

#[derive(Clone, Debug, Default)]
pub(super) struct Casting {
    /// Whether something runs that somebody has started.
    is_on: bool,
    /// When that last began or ended, or when somebody chose something else during it.
    last: Option<Instant>,
    /// Whether somebody has chosen what to see since the cast began.
    is_refused: bool,
    /// What was there before the TV changed by itself. Any choice takes this away.
    before: Option<Before>,
    /// Whether the TV is on only because of a cast, and nobody has used it since.
    has_woken: bool,
    /// How long the TV waits after the end of the cast.
    wait: Duration,
    /// When it went back by itself, until the next cast shows itself.
    returned: Option<Instant>,
    monitored: bool,
    ready: bool,
    /// Only a failed receiver can force a return while an app is open.
    failure: Option<Instant>,
    /// When a film that has no picture yet gets its sentence.
    slow: Option<Instant>,
}

#[derive(Clone, Copy, Debug)]
struct Before {
    input: Input,
    /// Back remains available after the short notice expires. Also for a film that does not load.
    failed_movie: bool,
}

impl Casting {
    /// Somebody starts something. The answer is whether the TV may show it.
    fn begin(&mut self, now: Instant) -> bool {
        self.is_refused &= self.is_same(now);
        (self.is_on, self.last) = (true, Some(now));
        !self.is_refused
    }

    fn end(&mut self, now: Instant) {
        (self.is_on, self.last) = (false, Some(now));
    }

    /// Somebody has pressed a key, so the TV stays on after the cast.
    pub(super) fn used(&mut self, now: Instant) {
        if std::mem::take(&mut self.has_woken) && !self.is_on {
            // The TV says that it stays on. Only after that it goes back to the input before.
            self.last = Some(now);
        }
    }

    /// From when on nobody needs a TV any more that only a cast has turned on.
    pub(super) fn unneeded(&self) -> Option<Instant> {
        let last = self.last.filter(|_| self.has_woken && !self.is_on)?;
        Some(last + GAP)
    }

    /// Somebody has chosen what the TV shows from now on.
    pub(super) fn choose(&mut self, now: Instant) {
        (self.before, self.has_woken, self.failure) = (None, false, None);
        if self.is_on || self.is_same(now) {
            (self.is_refused, self.last) = (true, Some(now));
        }
    }

    /// The TV has changed by itself. That is no choice, although it goes the same way.
    fn visit(&mut self, before: Before, now: Instant) {
        // A choice by hand in between ends the long waits, because it leaves no return here.
        let returned = self.returned.take();
        let is_soon = returned.is_some_and(|then| now < then + LONGEST);
        self.wait = if is_soon {
            LONGEST.min(2 * self.wait)
        } else {
            GAP
        };
        (self.is_refused, self.before) = (false, Some(before));
    }

    /// Preserve the first deadline across a crash loop. A new visit
    /// after an automatic return has the same growing wait on failure
    /// as on a normal end. A manual choice has no such delay.
    fn fail(&mut self, now: Instant, grace: Duration) {
        let delay = if self.before.is_some() || self.has_woken {
            grace.max(self.wait)
        } else {
            grace
        };
        let until = now + delay;
        self.failure = Some(self.failure.map_or(until, |previous| previous.min(until)));
    }

    /// Whether what happens now belongs to the cast before.
    fn is_same(&self, now: Instant) -> bool {
        self.last.is_some_and(|last| now < last + GAP)
    }
}

impl Tv {
    pub(super) fn cast_network(&self) -> bool {
        self.value(&crate::settings::general::NETWORK) != 0
    }

    /// The supervisor reports exits. Also cover a launcher blocked on the
    /// clock or a receiver that cannot establish its identity on first use.
    pub fn monitor_receiver(&mut self, now: Instant) {
        self.casting.monitored = true;
        if self.input == Input::CAST && self.may_cast() {
            self.expect_receiver(now);
        }
    }

    pub(super) fn expect_receiver(&mut self, now: Instant) {
        if self.casting.monitored && !self.casting.ready && !self.asleep {
            self.casting.failure = Some(now + STARTUP);
        }
    }

    pub(super) fn receiver_available(&self) -> bool {
        self.may_cast() && self.casting.ready && self.casting.failure.is_none()
    }

    fn receiver_ready(&mut self) {
        self.casting.ready = true;
        self.casting.failure = None;
    }

    pub(super) fn forget_receiver(&mut self) {
        self.receiver.number = None;
        self.casting.ready = false;
        self.casting.is_on = false;
        self.clear_movie_error();
        self.casting.failure = None;
    }

    pub fn receiver_ended(&mut self, now: Instant) {
        self.receiver.number = None;
        let idle_restart = self.casting.ready && !self.casting.is_on;
        self.casting.ready = false;
        if self.input == Input::CAST && self.may_cast() && !self.asleep {
            // One start after a settings change is normal. A crash loop
            // must not postpone the return with every failed attempt.
            let grace = if idle_restart { RESTART } else { GAP };
            self.casting.fail(now, grace);
            self.casting.end(now);
        } else {
            self.casting.is_on = false;
        }
    }

    /// The app may already be loading another movie. The media link
    /// reports Start only after that load reaches the player. A timer
    /// on failure can therefore interrupt a slow retry at any deadline.
    pub fn cast_movie(&mut self, movie: CastMovie, now: Instant) -> Option<Order> {
        self.casting.slow = None;
        if !self.may_cast() || self.asleep || self.input != Input::CAST {
            return None;
        }
        match movie {
            // The media worker can report a queued Start after the
            // receiver exited. Only receiver activity cancels its timer.
            CastMovie::Runs => self.clear_movie_error(),
            CastMovie::Waits => {
                self.clear_movie_error();
                self.casting.slow = Some(now + NO_PICTURE);
            }
            // Who has read about Back can still press it.
            CastMovie::Ended => {}
            CastMovie::Failed if self.casting.failure.is_none() => {
                let message = if self.offer_back() { BACK } else { MEDIA };
                self.say_through_change(message, now);
            }
            CastMovie::Failed => {}
        }
        None
    }

    /// Back leads to the input before from now on, if the TV has left that by itself.
    fn offer_back(&mut self) -> bool {
        match &mut self.casting.before {
            Some(before) if !self.casting.has_woken => {
                before.failed_movie = true;
                true
            }
            _ => false,
        }
    }

    /// When `explain_slow_cast` has something to do.
    pub(super) fn slow_cast_at(&self) -> Option<Instant> {
        self.casting.slow
    }

    /// Say it once that a film does not begin. A receiver that has failed has its own sentence.
    pub(super) fn explain_slow_cast(&mut self, now: Instant) {
        if self.casting.slow.take_if(|at| *at <= now).is_none()
            || self.asleep
            || self.input != Input::CAST
            || self.casting.failure.is_some()
        {
            return;
        }
        let message = if self.offer_back() { SLOW_BACK } else { SLOW };
        self.say_for(EXPLAINS, message, now);
    }

    fn clear_movie_error(&mut self) {
        if let Some(before) = &mut self.casting.before {
            before.failed_movie = false;
        }
        if self
            .notice
            .as_ref()
            .is_some_and(|(text, _)| ABOUT_FILM.contains(&text.as_str()))
        {
            self.notice = None;
        }
    }

    pub(super) fn choose_during_cast(&mut self, now: Instant) {
        self.clear_movie_error();
        self.casting.choose(now);
    }

    pub(super) fn cast_switched_off(&mut self, network: bool, now: Instant) -> Option<Order> {
        if self.asleep {
            self.input = super::locks::open_input(&self.settings);
            self.remember_input();
            self.casting.choose(now);
            return None;
        }
        let order = self.leave_cast(now);
        if network {
            self.say_through_change(OFFLINE, now);
        }
        order
    }

    /// Somebody has started something on the receiver, or nothing of that runs any more. Whether a
    /// sender has done so matters only for a TV that is off.
    pub(super) fn casts(&mut self, on: bool, by_sender: bool, now: Instant) -> Option<Order> {
        if !on {
            // Opening its own idle page is the receiver's normal first
            // event. A stored number from the launcher cannot replace it.
            if self.may_cast() {
                self.receiver_ready();
            }
            self.casting.end(now);
            return None;
        }
        if !self.may_cast() {
            return None;
        }
        self.receiver_ready();
        if !self.casting.begin(now) {
            return None;
        }
        // This app may still be loading when the last film's
        // deadline arrives. Identity alone is not a new app.
        self.clear_movie_error();
        let before = Before {
            input: self.input,
            failed_movie: false,
        };
        if self.asleep {
            return self.wake_for_cast(by_sender, before, now);
        }
        if self.value(&SHOW_CASTS) == 0 {
            return None;
        }
        if before.input != Input::CAST && self.is_locked(Input::CAST) {
            // One sentence is enough for each cast.
            self.casting.is_refused = true;
            self.say("Chromecast is locked. Choose it to enter the PIN.", now);
            return None;
        }
        self.timers.used(now);
        if before.input == Input::CAST {
            return None;
        }
        let order = self.show(Input::CAST, now);
        self.casting.visit(before, now);
        self.remember_choice(before.input);
        self.say_through_change("Somebody is casting to this TV.", now);
        order
    }

    fn wake_for_cast(&mut self, by_sender: bool, before: Before, now: Instant) -> Option<Order> {
        let is_wanted =
            self.value(&WAKE_FOR_CASTS) != 0 && self.obstacle(&WAKE_FOR_CASTS).is_none();
        // Nobody has to be there for the PIN.
        if !by_sender || !is_wanted || self.is_locked(Input::CAST) {
            return None;
        }
        let order = self.wake(Some(Input::CAST), now);
        if before.input != Input::CAST {
            self.casting.visit(before, now);
            self.remember_choice(before.input);
        }
        self.casting.has_woken = true;
        self.say_through_change("Somebody is casting to this TV.", now);
        Some(order)
    }

    /// Go back after a cast, when it is time.
    pub(super) fn leave_visit(&mut self, now: Instant) -> Option<Order> {
        if self.visit_ends()? > now {
            return None;
        }
        let failed_receiver = self.casting.failure.take().is_some();
        if self.casting.before.is_some() || self.casting.has_woken {
            self.casting.returned = Some(now);
        }
        if self.casting.has_woken {
            return self.turn_off(OffCause::Timer, now);
        }

        let order = self.restore_before_cast(failed_receiver, now);
        self.casting.is_refused = false;
        self.say_through_change(
            if failed_receiver {
                RECEIVER
            } else {
                "The cast is over."
            },
            now,
        );
        order
    }

    /// Only an automatic visit has a destination for Back. A key press
    /// is a choice, so a late Start cannot bring that same app back.
    pub(super) fn can_leave_failed_movie(&self) -> bool {
        self.input == Input::CAST && self.casting.before.is_some_and(|old| old.failed_movie)
    }

    pub(super) fn restore_before_cast(
        &mut self,
        failed_receiver: bool,
        now: Instant,
    ) -> Option<Order> {
        let before = self.casting.before.take();
        // The previous input or the Hub may now require a PIN. A
        // failed visit can still leave for an unlocked input.
        match before {
            Some(old) if old.input == Input::APP => self.return_to_hub(now),
            Some(old) if !self.is_locked(old.input) => self.show(old.input, now),
            _ if failed_receiver || before.is_some_and(|old| old.failed_movie) => {
                self.leave_cast(now)
            }
            _ => None,
        }
    }

    /// Never visit HDMI between Cast and the Hub, even when losing
    /// the receiver or network. A lock asks for the PIN and a missing
    /// service leaves the input chooser in control.
    pub(super) fn return_to_hub(&mut self, now: Instant) -> Option<Order> {
        if self.has_hub() && !self.hub_locked() {
            return self.open_hub(now);
        }
        let order = self.show_open(Input::APP, now);
        self.open_hub(now);
        self.ensure_input_choice(now);
        order
    }

    /// When the TV goes back. There is no such time while a person is busy with something or
    /// listens in the dark, and none if the TV turns off instead. `pass` has nothing to do for it
    /// then.
    pub(super) fn visit_ends(&self) -> Option<Instant> {
        let is_free = !self.is_open() && !self.listening && self.pin.is_none();
        if let Some(deadline) = self.casting.failure {
            return (is_free && !self.asleep && self.input == Input::CAST).then_some(deadline);
        }
        let is_over = self.casting.before.is_some() && !self.casting.is_on;
        let is_over = is_over && !self.casting.has_woken;
        let end = self.casting.last? + self.casting.wait;
        (is_free && is_over).then_some(end)
    }

    /// The TV goes off, and it has to begin with what a person has chosen. The cast that runs now
    /// does not turn it on again.
    pub(super) fn forget_visit(&mut self, now: Instant) {
        if let Some(before) = self.casting.before.take() {
            self.input = before.input;
            self.remember_input();
        }
        self.casting.choose(now);
    }

    /// The screen stays black for most of the change, so the sentence has to outlast that.
    fn say_through_change(&mut self, text: &str, now: Instant) {
        self.notice = Some((text.into(), now + CHANGE_TAKES + NOTICE_STAYS));
    }
}

#[cfg(test)]
mod tests;
