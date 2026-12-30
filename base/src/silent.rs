// SPDX-License-Identifier: GPL-2.0-or-later
//! A device that is plugged into the chosen socket and sends nothing.
//!
//! A computer asks the TV what it can show (see `edid`) when it starts and when the TV seems to be
//! plugged in. If it gets no answer, it sends nothing and does not ask again. On December 30, 2026
//! a computer started while the TV showed Lumo Hub and got none. It stayed without a picture for 14
//! minutes, also after its socket was chosen, until the whole TV had started again.
//!
//! From here such a device looks like one that is asleep. So there has to be a reason to do
//! something: somebody has chosen the socket, or the device has just got its power. Then it gets
//! the steps in `STEPS`, and nothing more after that. A device that has sent something and stops is
//! left alone, because a computer that turns its screen off would be woken each time.
//!
//! `Silent` only keeps count and decides. `picture::cards` tells it what the device does and
//! gives the orders. A device that sends without a picture is the business of `retimer`,
//! `arrival` and `cable`.
use std::time::{Duration, Instant};

/// What to do, and how long after the reason. A device that is awake sends within about two
/// seconds, and one that the TV wakes needs a few more. The last step is for a computer that has
/// just got its power: it can take most of a minute until it asks.
const STEPS: [(Duration, Step); 3] = [
    (Duration::from_secs(6), Step::Hide),
    (Duration::from_secs(20), Step::Renew),
    (Duration::from_secs(60), Step::Hide),
];
/// How long to hide the TV from the device, for the same reason as in `retimer`: some computers
/// ignore a cable that is back within one and a half seconds.
const UNPLUGGED: Duration = Duration::from_millis(1500);
/// A device can take its power away and give it back because of a step. That is no new reason, or
/// the steps would never end.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The device must not see the TV for a while, see `Silent::hides`.
    Hide,
    /// The sockets need their cards again.
    Renew,
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Self::Hide => "it sees the TV plugged in again",
            Self::Renew => "the sockets get their cards again",
        })
    }
}

#[derive(Debug, Default)]
pub struct Silent {
    /// When there was a reason, until the device sends.
    since: Option<Instant>,
    /// How many of the `STEPS` it has had since then.
    done: usize,
    /// When the last one was.
    last: Option<Instant>,
    /// Since when the device does not see the TV.
    hidden: Option<Instant>,
}

impl Silent {
    /// Somebody has just chosen the socket, maybe once more.
    pub fn chosen(now: Instant) -> Self {
        Self {
            since: Some(now),
            ..Self::default()
        }
    }

    /// The device on the chosen socket has just got its power.
    pub fn powered(&mut self, now: Instant) {
        if self.last.is_none_or(|last| now - last >= ANSWER) {
            (self.since, self.done) = (Some(now), 0);
        }
    }

    /// Take the next look at the device. The answer is what has to be done now.
    pub fn look(&mut self, device: Device, now: Instant) -> Option<Step> {
        if self.hidden.is_some_and(|since| now - since >= UNPLUGGED) {
            self.hidden = None;
        }
        if device == Device::Sends {
            self.since = None;
        }
        let since = self.since.filter(|_| device == Device::Silent)?;
        let (wait, step) = *STEPS.get(self.done)?;
        if now - since < wait {
            return None;
        }
        self.done += 1;
        self.last = Some(now);
        self.hidden = (step == Step::Hide).then_some(now);
        Some(step)
    }

    /// Whether the device must not see the TV now.
    pub fn hides(&self) -> bool {
        self.hidden.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tenths of a second.
    fn at(tenth: u64) -> Duration {
        Duration::from_millis(100 * tenth)
    }

    /// Look ten times per second and write down what happens and when.
    fn follow(
        silent: &mut Silent,
        begin: Instant,
        tenths: std::ops::Range<u64>,
        device: impl Fn(u64) -> Device,
    ) -> Vec<(u64, &'static str)> {
        let mut done = Vec::new();
        for tenth in tenths {
            let before = silent.hides();
            match silent.look(device(tenth), begin + at(tenth)) {
                Some(Step::Hide) => done.push((tenth, "hidden")),
                Some(Step::Renew) => done.push((tenth, "cards")),
                None if before && !silent.hides() => done.push((tenth, "back")),
                None => {}
            }
        }
        done
    }

    #[test]
    fn a_silent_device_gets_three_steps_and_then_its_rest() {
        let now = Instant::now();
        let mut silent = Silent::chosen(now);
        let done = follow(&mut silent, now, 0..6000, |_| Device::Silent);
        let steps = [
            (60, "hidden"),
            (75, "back"),
            (200, "cards"),
            (600, "hidden"),
            (615, "back"),
        ];
        assert_eq!(done, steps);
    }

    #[test]
    fn whatever_the_device_sends_ends_the_steps_for_good() {
        let now = Instant::now();
        for (begins, count) in [(20, 0), (80, 2), (250, 3)] {
            // It turns its screen off a little later. Nobody may wake it then.
            let device = |tenth| match tenth {
                t if t < begins || t > begins + 100 => Device::Silent,
                _ => Device::Sends,
            };
            let mut silent = Silent::chosen(now);
            let done = follow(&mut silent, now, 0..6000, device);
            assert_eq!(done.len(), count, "sends after {begins}: {done:?}");
        }
    }

    #[test]
    fn nothing_happens_without_a_reason_or_a_device() {
        let now = Instant::now();
        let mut nobody = Silent::default();
        assert_eq!(follow(&mut nobody, now, 0..1000, |_| Device::Silent), []);
        let mut empty = Silent::chosen(now);
        assert_eq!(follow(&mut empty, now, 0..1000, |_| Device::Absent), []);
    }

    #[test]
    fn power_is_a_new_reason_but_not_as_the_answer_to_a_step() {
        let now = Instant::now();
        let mut silent = Silent::chosen(now);
        assert_eq!(
            follow(&mut silent, now, 0..70, |_| Device::Silent),
            [(60, "hidden")]
        );
        silent.powered(now + at(70));
        let rest = follow(&mut silent, now, 70..700, |_| Device::Silent);
        assert_eq!(rest.len(), 4, "the steps go on: {rest:?}");
        silent.powered(now + at(1000));
        let again = follow(&mut silent, now, 1000..2000, |_| Device::Silent);
        assert_eq!(again.first(), Some(&(1060, "hidden")));
        assert_eq!(again.len(), 5);
    }

    #[test]
    fn a_device_that_is_pulled_out_meanwhile_sees_the_tv_again() {
        let now = Instant::now();
        let mut silent = Silent::chosen(now);
        let device = |tenth| match tenth {
            0..62 => Device::Silent,
            _ => Device::Absent,
        };
        let done = follow(&mut silent, now, 0..1000, device);
        assert_eq!(done, [(60, "hidden"), (75, "back")]);
    }
}
