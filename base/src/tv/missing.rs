// SPDX-License-Identifier: GPL-2.0-or-later
//! What the screen says while there is no picture.
//!
//! A black screen looks like a broken TV. So the name of the input is there for as long as a
//! picture can still come, and after that the words about what is missing. The words must not
//! flash up before a picture, because then they are wrong.
//!
//! How long that is depends on the device:
//! - If it sends nothing, the words come after the time in which others have sent something.
//! - If the chips work on its signal, the words wait, see `coming`. A signal that needs a new
//!   start of the picture processor takes twice as long as others.
//! - A device that starts again and again always seems to send a picture soon. So the words
//!   come after `LONGEST` at the latest.
//!
//! After the words, the next signal is a new chance and brings the name back.
use std::time::{Duration, Instant};

/// Within this time after a change of the input, a device sends something.
pub const CHANGE_TAKES: Duration = Duration::from_secs(5);
/// The same for a socket without a device.
pub const EMPTY_TAKES: Duration = Duration::from_millis(1500);
/// The longest way to a picture that is known took 11 seconds, with 3 seconds until the new
/// start of the processor and some for the lanes to the converter.
const LONGEST: Duration = Duration::from_secs(15);
/// How long the screen is black without a word when a device changes its resolution. Most
/// need more, but a name that is only there for a moment would be one more disturbance.
const GAP: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Picture,
    /// The picture has just gone.
    Gap,
    Name,
    Words,
}

#[derive(Clone, Debug)]
pub struct Missing {
    state: State,
    /// Since when a picture is missing.
    since: Instant,
    /// When a device without a signal is late.
    late: Instant,
    /// Whether a picture can still come of what the device sends.
    coming: bool,
}

impl Missing {
    /// The TV starts and needs its first picture.
    pub fn new(now: Instant) -> Self {
        Self {
            state: State::Name,
            since: now,
            late: now + CHANGE_TAKES,
            coming: false,
        }
    }

    /// A picture should come within this time. There was none, or it was of another input.
    pub fn expect(&mut self, time: Duration, now: Instant) {
        (self.state, self.since, self.late) = (State::Name, now, now + time);
    }

    /// The picture has gone, and another one should come within this time. If the name is still
    /// on the screen, it stays there.
    pub fn lose(&mut self, time: Duration, is_named: bool, now: Instant) {
        self.expect(time, now);
        if !is_named {
            self.state = State::Gap;
        }
    }

    pub fn arrive(&mut self) {
        self.state = State::Picture;
    }

    /// Whether a picture can still come of what the device sends. It can also be there
    /// already without being right.
    pub fn coming(&mut self, coming: bool, now: Instant) {
        self.coming = coming;
        if coming && self.state == State::Words {
            self.expect(CHANGE_TAKES, now);
        }
    }

    pub fn pass(&mut self, now: Instant) {
        if self.state == State::Gap && now >= self.since + GAP {
            self.state = State::Name;
        }
        if self.end().is_some_and(|end| end <= now) {
            self.state = State::Words;
        }
    }

    /// When the words come.
    fn end(&self) -> Option<Instant> {
        match self.state {
            State::Picture | State::Words => None,
            _ if self.coming => Some(self.since + LONGEST),
            _ => Some(self.late),
        }
    }

    /// When `pass` has something to do again.
    pub fn next(&self) -> Option<Instant> {
        let gap = (self.state == State::Gap).then(|| self.since + GAP);
        gap.into_iter().chain(self.end()).min()
    }

    /// Whether the screen needs the name of the input.
    pub fn needs_name(&self) -> bool {
        match self.state {
            State::Picture => self.coming,
            state => state == State::Name,
        }
    }

    /// Whether the screen needs the words about what is missing.
    pub fn needs_words(&self) -> bool {
        self.state == State::Words
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tenths of a second.
    fn at(tenth: u64) -> Duration {
        Duration::from_millis(100 * tenth)
    }

    /// What is on the screen of a TV that starts: a name, words, a picture or nothing, each with
    /// the tenth of a second at which it begins. `event` can change something before each look.
    fn screen(tenths: u64, event: impl Fn(u64, &mut Missing, Instant)) -> String {
        let start = Instant::now();
        let mut missing = Missing::new(start);
        let (mut all, mut last) = (Vec::new(), None);
        for tenth in 0..tenths {
            let now = start + at(tenth);
            event(tenth, &mut missing, now);
            // Whoever sleeps until `next` misses nothing.
            let (due, before) = (
                missing.next().is_some_and(|next| next <= now),
                missing.state,
            );
            missing.pass(now);
            assert!(due || before == missing.state, "{tenth}");
            let kind = match (missing.needs_name(), missing.needs_words(), missing.state) {
                (true, false, _) => "name",
                (false, true, _) => "words",
                (false, false, State::Picture) => "picture",
                _ => "nothing",
            };
            if last.replace(kind) != Some(kind) {
                all.push(format!("{kind} {tenth}"));
            }
        }
        all.join(", ")
    }

    #[test]
    fn a_device_that_sends_nothing_gets_words() {
        assert_eq!(screen(300, |_, _, _| {}), "name 0, words 50");
        let empty = |tenth, missing: &mut Missing, now| {
            if tenth == 100 {
                missing.expect(EMPTY_TAKES, now);
            }
        };
        assert_eq!(screen(300, empty), "name 0, words 50, name 100, words 115");
    }

    #[test]
    fn words_never_come_shortly_before_a_picture() {
        // It needs a new start of the processor and other lanes.
        let slow = |tenth, missing: &mut Missing, now| match tenth {
            20 => missing.coming(true, now),
            110 => missing.arrive(),
            115 => missing.coming(false, now),
            _ => {}
        };
        assert_eq!(screen(300, slow), "name 0, picture 115");
        // It only wakes up after the words.
        let late = |tenth, missing: &mut Missing, now| match tenth {
            90 => missing.coming(true, now),
            130 => {
                missing.arrive();
                missing.coming(false, now);
            }
            _ => {}
        };
        assert_eq!(screen(300, late), "name 0, words 50, name 90, picture 130");
    }

    #[test]
    fn what_the_tv_cannot_show_gets_words_as_soon_as_that_is_certain() {
        let unknown = |tenth, missing: &mut Missing, now| match tenth {
            10 => missing.coming(true, now),
            80 => missing.coming(false, now),
            _ => {}
        };
        assert_eq!(screen(300, unknown), "name 0, words 80");
    }

    #[test]
    fn a_device_that_starts_again_and_again_gets_words_too() {
        // There is always new hope.
        let hope = |tenth, missing: &mut Missing, now| {
            if tenth == 10 {
                missing.coming(true, now);
            }
        };
        assert_eq!(screen(1000, hope), "name 0, words 150");
        // With pauses, each time is a new chance.
        let pauses = |tenth, missing: &mut Missing, now| match tenth % 200 {
            10 => missing.coming(true, now),
            70 => missing.coming(false, now),
            _ => {}
        };
        assert_eq!(
            screen(500, pauses),
            "name 0, words 70, name 210, words 270, name 410, words 470"
        );
    }

    #[test]
    fn a_device_that_changes_its_resolution_only_gets_its_name_after_a_moment() {
        let change = |length: u64, is_named| {
            move |tenth: u64, missing: &mut Missing, now| {
                if tenth == 0 || tenth == 100 + length {
                    missing.arrive();
                } else if tenth == 100 {
                    missing.lose(CHANGE_TAKES, is_named, now);
                }
            }
        };
        assert_eq!(
            screen(300, change(8, false)),
            "picture 0, nothing 100, picture 108"
        );
        assert_eq!(
            screen(300, change(40, false)),
            "picture 0, nothing 100, name 110, picture 140"
        );
        assert_eq!(
            screen(300, change(500, false)),
            "picture 0, nothing 100, name 110, words 150"
        );
        assert_eq!(
            screen(300, change(40, true)),
            "picture 0, name 100, picture 140"
        );
    }

    #[test]
    fn a_picture_that_is_not_right_keeps_its_name() {
        let doubt = |tenth, missing: &mut Missing, now| match tenth {
            30 => missing.arrive(),
            60 => missing.coming(true, now),
            90 => missing.coming(false, now),
            _ => {}
        };
        assert_eq!(
            screen(1000, doubt),
            "name 0, picture 30, name 60, picture 90"
        );
    }
}
