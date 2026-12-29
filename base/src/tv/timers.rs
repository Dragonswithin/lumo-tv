// SPDX-License-Identifier: GPL-2.0-or-later
//! When the TV turns itself off.
//!
//! There are three reasons: the sleep timer, an input without a picture, and the end of a cast
//! that has turned the TV on, see `casting`. A person sets the first two in `settings::general`.
//! The sleep timer counts for one evening, so its value is here and not in the file with the
//! settings.
//!
//! One minute before the end there is a warning. Any key in that minute keeps the TV on.
//! While the screen is off, nobody can see it, and then a key does what it always does.
//!
//! Somebody who changes something from a phone is there as well, so the time without a
//! picture begins again. That does not end the sleep timer, because home automation changes
//! things at night, too.
use crate::input::Input;
use crate::settings::Settings;
use crate::settings::general::{AUTO_POWER_OFF, SLEEP_TIMER};
use std::time::{Duration, Instant};

const MINUTE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug)]
pub struct Timers {
    /// When somebody has used the TV for the last time.
    used: Instant,
    /// Since when there is no picture.
    dark: Option<Instant>,
    /// The value of `SLEEP_TIMER`, and the end that it means.
    sleep: Option<(i16, Instant)>,
    /// From when on nobody needs a TV any more that only a cast has turned on.
    unneeded: Option<Instant>,
    /// Whether the last minute has begun.
    near: bool,
}

impl Timers {
    pub fn new(now: Instant) -> Self {
        Self {
            used: now,
            dark: Some(now),
            sleep: None,
            unneeded: None,
            near: false,
        }
    }

    pub fn picture(&mut self, is_there: bool, now: Instant) {
        self.dark = if is_there {
            None
        } else {
            self.dark.or(Some(now))
        };
    }

    /// Another input is on the screen. It has the whole time for its picture.
    pub fn another_input(&mut self, now: Instant) {
        self.dark = Some(now);
    }

    /// Somebody uses the TV, but not to keep it on.
    pub fn used(&mut self, now: Instant) {
        self.used = now;
    }

    /// Somebody pressed a key. Returns whether it has kept the TV from turning off.
    pub fn key(&mut self, now: Instant) -> bool {
        self.used(now);
        if self.near {
            self.sleep = self.sleep.filter(|(_, end)| *end > now + MINUTE);
            self.unneeded = None;
        }
        std::mem::take(&mut self.near)
    }

    /// Let the time pass. Returns whether the TV has to turn off now. If it stays on all
    /// the same, the time begins again.
    pub fn pass(&mut self, settings: &Settings, now: Instant) -> bool {
        let end = self.end(settings);
        let over = end.is_some_and(|end| end <= now);
        if over {
            (self.used, self.sleep, self.unneeded) = (now, None, None);
        }
        self.near = !over && end.is_some_and(|end| end <= now + MINUTE);
        over
    }

    /// When `pass` has something to do again.
    pub fn next(&self, settings: &Settings) -> Option<Instant> {
        let end = self.end(settings)?;
        Some(if self.near { end } else { end - MINUTE })
    }

    pub fn warning(&self) -> Option<&'static str> {
        // It is there for the whole minute, so it has to be true until the end.
        let text = "The TV turns off within a minute. Any key keeps it on.";
        self.near.then_some(text)
    }

    fn end(&self, settings: &Settings) -> Option<Instant> {
        let without_picture = self
            .dark
            .zip(settings.time(&AUTO_POWER_OFF))
            .map(|(dark, time)| dark.max(self.used) + time);
        let sleep = self.sleep.map(|(_, end)| end);
        // The warning has its minute here, too.
        let unneeded = self.unneeded.map(|from| from + MINUTE);
        let all = [sleep, without_picture, unneeded];
        all.into_iter().flatten().min()
    }

    /// What `casting` knows about it. It says so again before each `pass`.
    pub fn unneeded(&mut self, from: Option<Instant>) {
        self.unneeded = from;
    }

    /// The value of `SLEEP_TIMER`.
    pub fn sleep(&self) -> i16 {
        self.sleep.map_or(0, |(value, _)| value)
    }

    /// Start the sleep timer from the beginning, or end it with the value 0.
    pub fn set_sleep(&mut self, value: i16, now: Instant) {
        // Only for a moment, because the words for the times are there.
        let mut settings = Settings::default();
        settings.set(&SLEEP_TIMER, Input::ALL[0], value);
        let time = settings.time(&SLEEP_TIMER);
        self.sleep = time.map(|time| (value, now + time));
    }

    /// What the sleep timer is about to do.
    pub fn sleep_text(&self, now: Instant) -> String {
        let Some((_, end)) = self.sleep else {
            return "The sleep timer is off.".into();
        };
        // A minute that has begun counts.
        let left = end.saturating_duration_since(now).as_millis();
        let minutes = left.div_ceil(MINUTE.as_millis());
        format!("The TV turns off in {minutes} minutes.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minutes(minutes: u64) -> Duration {
        minutes as u32 * MINUTE
    }

    #[test]
    fn a_tv_without_a_picture_turns_off_after_a_warning() {
        let (settings, start) = (Settings::default(), Instant::now());
        let mut timers = Timers::new(start);
        assert!(!timers.pass(&settings, start) && timers.warning().is_none());
        let next = timers.next(&settings).unwrap();
        assert_eq!(next - start, minutes(9));
        assert!(!timers.pass(&settings, next) && timers.warning().is_some());
        let end = timers.next(&settings).unwrap();
        assert_eq!(end - start, minutes(10));
        assert!(timers.pass(&settings, end));
        assert!(!timers.pass(&settings, end) && timers.warning().is_none());
        assert_eq!(timers.next(&settings), Some(end + minutes(9)));
    }

    #[test]
    fn it_stays_on_if_somebody_wants_that() {
        let (mut settings, start) = (Settings::default(), Instant::now());
        settings.set(&AUTO_POWER_OFF, Input::ALL[0], 1);
        let mut timers = Timers::new(start);
        assert!(!timers.pass(&settings, start + minutes(999)));
        assert_eq!(timers.next(&settings), None);
    }

    #[test]
    fn a_picture_or_a_key_keeps_it_on() {
        let (settings, start) = (Settings::default(), Instant::now());
        let mut timers = Timers::new(start);
        timers.pass(&settings, start + minutes(9));
        assert!(timers.key(start + minutes(9)), "the key prevents the end");
        assert!(!timers.key(start + minutes(9)), "the next one does not");
        assert!(!timers.pass(&settings, start + minutes(17)));
        timers.picture(true, start + minutes(17));
        assert_eq!(timers.next(&settings), None);
        timers.picture(false, start + minutes(20));
        timers.picture(false, start + minutes(25));
        assert!(timers.pass(&settings, start + minutes(30)));
    }

    #[test]
    fn another_input_has_the_whole_time_for_its_picture() {
        let (settings, start) = (Settings::default(), Instant::now());
        let mut timers = Timers::new(start);
        timers.pass(&settings, start + minutes(9));
        timers.another_input(start + minutes(9));
        assert!(!timers.pass(&settings, start + minutes(10)));
        assert_eq!(timers.warning(), None);
        assert!(timers.pass(&settings, start + minutes(19)));
    }

    #[test]
    fn whoever_uses_the_tv_without_a_key_only_begins_the_time_without_a_picture_again() {
        let (settings, start) = (Settings::default(), Instant::now());
        let mut timers = Timers::new(start);
        timers.set_sleep(1, start);
        timers.pass(&settings, start + minutes(9));
        timers.used(start + minutes(9));
        assert!(!timers.pass(&settings, start + minutes(17)));
        assert!(timers.warning().is_none() && timers.sleep() == 1);
        timers.used(start + minutes(29));
        assert!(!timers.pass(&settings, start + minutes(29)));
        assert!(timers.warning().is_some() && timers.sleep() == 1);
        assert!(timers.pass(&settings, start + minutes(30)));
    }

    #[test]
    fn the_sleep_timer_starts_from_the_beginning_each_time() {
        let start = Instant::now();
        let mut timers = Timers::new(start);
        timers.picture(true, start);
        assert_eq!(timers.sleep_text(start), "The sleep timer is off.");
        timers.set_sleep(2, start);
        let later = start + minutes(20);
        assert_eq!(timers.sleep_text(later), "The TV turns off in 40 minutes.");
        timers.set_sleep(1, later);
        assert_eq!(timers.sleep(), 1);
        assert!(!timers.pass(&Settings::default(), start + minutes(49)));
        assert!(timers.pass(&Settings::default(), start + minutes(50)));
        timers.set_sleep(0, later);
        assert_eq!(
            (timers.sleep(), timers.next(&Settings::default())),
            (0, None)
        );
    }

    #[test]
    fn a_tv_turns_off_a_minute_after_the_cast_that_has_turned_it_on() {
        let (settings, start) = (Settings::default(), Instant::now());
        let mut timers = Timers::new(start);
        timers.picture(true, start);
        timers.unneeded(Some(start + minutes(3)));
        assert_eq!(timers.next(&settings), Some(start + minutes(3)));
        let mut another = timers;
        assert!(!timers.pass(&settings, start + minutes(3)) && timers.warning().is_some());
        assert!(timers.pass(&settings, start + minutes(4)));
        assert_eq!(timers.next(&settings), None);
        // Another cast, and a key.
        another.pass(&settings, start + minutes(3));
        let mut kept = another;
        another.unneeded(None);
        assert!(!another.pass(&settings, start + minutes(9)) && another.warning().is_none());
        assert!(kept.key(start + minutes(3)));
        assert!(!kept.pass(&settings, start + minutes(9)));
    }

    #[test]
    fn a_key_in_the_last_minute_ends_the_sleep_timer_only_if_it_was_the_reason() {
        let (settings, start) = (Settings::default(), Instant::now());
        let mut timers = Timers::new(start);
        timers.set_sleep(1, start);
        timers.pass(&settings, start + minutes(9));
        assert!(timers.key(start + minutes(9)));
        assert_eq!(timers.sleep(), 1);
        timers.picture(true, start + minutes(10));
        timers.pass(&settings, start + minutes(29));
        assert!(timers.key(start + minutes(29)));
        assert_eq!(timers.sleep(), 0);
    }
}
