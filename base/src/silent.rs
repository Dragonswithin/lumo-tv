// SPDX-License-Identifier: GPL-2.0-or-later
//! A device that has power and sends nothing.
//!
//! A computer asks the TV what it can show (see `edid`) when it starts, and when the TV seems to be
//! plugged in. If the plug is there and nobody answers, it sends nothing and does not ask again by
//! itself. It asks for the first time some seconds after it got its power, and once more when its
//! system takes over from its firmware. For one computer that was after 51 seconds.
//!
//! So a device that has just got its power is left alone at first: its socket answers, and the TV
//! stays plugged in, see `STARTING`. On December 30, 2026 the TV was plugged in anew several times in
//! the first 20 seconds of a computer, and that computer showed nothing of its start. If nothing has
//! come by then, the device sees the TV plugged in anew from time to time, see `PAUSE` and
//! `GIVE_UP`.
//!
//! Whoever chooses a socket does the same with it. The chips hide the TV for a moment then, so this
//! module only has to wait before the next attempt. A device that has sent something and stops is
//! left alone, because a computer that turns its screen off would be woken each time.
//!
//! `Silent` only keeps count and decides. `picture::cards` tells it what the device does and gives
//! the orders. A device that sends without a picture is the business of `retimer`, `arrival` and
//! `cable`, and `cable` also waits until a device `is_starting` no more. That HDMI-5 answers while
//! something else is on the screen is the work of `picture::resting`.
use crate::input::Input;
use std::time::{Duration, Instant};

/// How long a device has for its start. The computer above needed 51 seconds until its system asked,
/// and an attempt must not come into that question.
const STARTING: Duration = Duration::from_secs(60);
/// The time from one attempt to the next. A device that is awake sends within about two seconds after
/// one, and one that has to wake up first needs a few more.
const PAUSE: Duration = Duration::from_secs(15);
/// How long after the power the attempts end. What sends nothing for so long is asleep.
const GIVE_UP: Duration = Duration::from_secs(180);
/// How long to hide the TV from the device, for the same reason as in `retimer`: some computers
/// ignore a cable that is back within one and a half seconds. The converter has a time of its own for
/// HDMI-5.
const UNPLUGGED: Duration = Duration::from_millis(1500);
/// A device can take its power away and give it back because of an attempt. That is no new start, or
/// the attempts would never end.
const ANSWER: Duration = Duration::from_secs(10);

/// What the device on the chosen socket does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    /// Nothing is plugged in, or nobody knows.
    Absent,
    /// It has power and sends nothing.
    Silent,
    Sends,
}

#[derive(Debug, Default)]
pub struct Silent {
    /// When the device on each socket got its power, in the order of their numbers. For what was
    /// there before the TV, this is the first look at it.
    powered: [Option<Instant>; Input::ALL.len()],
    /// The chosen socket, and whether its device has sent anything since the choice or its power.
    input: Option<Input>,
    has_sent: bool,
    /// When that device saw the TV plugged in anew for the last time, by the choice or an attempt.
    last: Option<Instant>,
    /// When the last attempt was.
    attempt: Option<Instant>,
    /// Since when the device does not see the TV.
    hidden: Option<Instant>,
}

impl Silent {
    /// Somebody has just chosen this socket, maybe once more, or something without a socket.
    pub fn choose(&mut self, input: Option<Input>, now: Instant) {
        *self = Self {
            powered: self.powered,
            input,
            last: Some(now),
            ..Self::default()
        };
    }

    /// The device on this socket has just got its power.
    pub fn powered(&mut self, input: Input, now: Instant) {
        let is_chosen = self.input == Some(input);
        if is_chosen && self.attempt.is_some_and(|at| now - at < ANSWER) {
            return;
        }
        self.powered[place(input)] = Some(now);
        if is_chosen {
            self.has_sent = false;
        }
    }

    /// Whether the device on this socket has got its power so recently that it needs its rest.
    pub fn is_starting(&self, input: Input, now: Instant) -> bool {
        self.powered[place(input)].is_some_and(|since| now - since < STARTING)
    }

    /// Take the next look at the device on the chosen socket. The answer is whether it has to see
    /// the TV plugged in anew now.
    pub fn look(&mut self, device: Device, now: Instant) -> bool {
        if self.hidden.is_some_and(|since| now - since >= UNPLUGGED) {
            self.hidden = None;
        }
        self.has_sent |= device == Device::Sends;
        let Some(since) = self.input.and_then(|input| self.powered[place(input)]) else {
            return false;
        };
        let is_time = (STARTING..GIVE_UP).contains(&(now - since))
            && self.last.is_none_or(|last| now - last >= PAUSE);
        let has_to = device == Device::Silent && !self.has_sent && is_time;
        if has_to {
            (self.last, self.attempt, self.hidden) = (Some(now), Some(now), Some(now));
        }
        has_to
    }

    /// Whether the device must not see the TV now.
    pub fn hides(&self) -> bool {
        self.hidden.is_some()
    }
}

fn place(input: Input) -> usize {
    usize::from(input.number()) - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    const HDMI_5: Input = Input::ALL[4];
    /// No attempt at all.
    const NONE: [u64; 0] = [];

    fn at(second: u64) -> Duration {
        Duration::from_secs(second)
    }

    /// Look ten times per second and write down the seconds of all attempts.
    fn follow(
        silent: &mut Silent,
        begin: Instant,
        seconds: std::ops::Range<u64>,
        device: impl Fn(u64) -> Device,
    ) -> Vec<u64> {
        let tenths = seconds.start * 10..seconds.end * 10;
        tenths
            .filter(|tenth| {
                let now = begin + Duration::from_millis(100 * tenth);
                silent.look(device(tenth / 10), now)
            })
            .map(|tenth| tenth / 10)
            .collect()
    }

    #[test]
    fn a_computer_that_starts_on_the_chosen_socket_has_its_rest() {
        let now = Instant::now();
        let mut silent = Silent::default();
        silent.choose(Some(HDMI_5), now);
        silent.powered(HDMI_5, now + at(100));
        assert!(silent.is_starting(HDMI_5, now + at(159)));
        assert!(!silent.is_starting(HDMI_5, now + at(160)));
        let done = follow(&mut silent, now, 0..1000, |_| Device::Silent);
        assert_eq!(done, [160, 175, 190, 205, 220, 235, 250, 265]);
        // What comes in time needs no attempt at all.
        let mut silent = Silent::default();
        silent.choose(Some(HDMI_5), now);
        silent.powered(HDMI_5, now);
        let boots = |second| match second {
            0..9 | 40..51 => Device::Silent,
            _ => Device::Sends,
        };
        assert_eq!(follow(&mut silent, now, 0..1000, boots), NONE);
    }

    #[test]
    fn a_choice_is_an_attempt_and_the_next_one_comes_later() {
        let now = Instant::now();
        let mut silent = Silent::default();
        silent.powered(HDMI_5, now);
        // The socket was not chosen at first, and nobody hides it.
        assert_eq!(follow(&mut silent, now, 0..70, |_| Device::Silent), NONE);
        silent.choose(Some(HDMI_5), now + at(70));
        assert!(!silent.hides());
        let done = follow(&mut silent, now, 70..110, |_| Device::Silent);
        assert_eq!(done, [85, 100]);
        // The choice of something else ends that.
        silent.choose(None, now + at(110));
        assert_eq!(follow(&mut silent, now, 110..170, |_| Device::Silent), NONE);
        // Long after the power, only the choice itself counts.
        silent.choose(Some(HDMI_5), now + at(500));
        assert_eq!(follow(&mut silent, now, 500..900, |_| Device::Silent), NONE);
    }

    #[test]
    fn whatever_the_device_sends_ends_the_attempts() {
        let now = Instant::now();
        // It sends for ten seconds and turns its screen off. Nobody may wake it then.
        for (begins, attempts) in [(20, 0), (65, 1), (80, 2)] {
            let device = |second| match second {
                t if t < begins || t > begins + 10 => Device::Silent,
                _ => Device::Sends,
            };
            let mut silent = Silent::default();
            silent.powered(HDMI_5, now);
            silent.choose(Some(HDMI_5), now);
            let done = follow(&mut silent, now, 0..1000, device);
            assert_eq!(done.len(), attempts, "sends after {begins}: {done:?}");
        }
    }

    #[test]
    fn power_is_a_new_start_but_not_as_the_answer_to_an_attempt() {
        let now = Instant::now();
        let mut silent = Silent::default();
        silent.powered(HDMI_5, now);
        silent.choose(Some(HDMI_5), now);
        assert_eq!(follow(&mut silent, now, 0..62, |_| Device::Silent), [60]);
        silent.powered(HDMI_5, now + at(62));
        assert_eq!(follow(&mut silent, now, 62..80, |_| Device::Silent), [75]);
        // The next one is real, also after a picture.
        assert_eq!(follow(&mut silent, now, 80..90, |_| Device::Sends), NONE);
        silent.powered(HDMI_5, now + at(90));
        let done = follow(&mut silent, now, 90..170, |_| Device::Silent);
        assert_eq!(done, [150, 165]);
    }

    #[test]
    fn nothing_happens_without_a_device_and_the_tv_comes_back_in_any_case() {
        let now = Instant::now();
        let mut silent = Silent::default();
        silent.choose(Some(HDMI_5), now);
        assert_eq!(follow(&mut silent, now, 0..300, |_| Device::Silent), NONE);
        silent.powered(HDMI_5, now + at(300));
        assert_eq!(follow(&mut silent, now, 300..400, |_| Device::Absent), NONE);
        assert!(silent.look(Device::Silent, now + at(400)) && silent.hides());
        let soon = now + at(400) + UNPLUGGED;
        assert!(!silent.look(Device::Absent, soon) && !silent.hides());
    }
}
