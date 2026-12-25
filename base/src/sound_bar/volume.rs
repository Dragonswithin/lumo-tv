// SPDX-License-Identifier: GPL-2.0-or-later
//! The volume of the sound bar, which only its keys can change.
//!
//! How much one press does is up to the sound bar. So after each press `Presses` waits for
//! the new level, and a wish for a certain volume becomes as many presses as it takes to
//! get there. This also keeps the wire free: if the TV pressed faster than the sound bar
//! follows, the volume would go on changing after the person has let go of the key.
use super::{Direction, Wish};
use crate::cec::{Button, Level, Say};
use std::time::{Duration, Instant};

/// How long the sound bar may take to say its new level by itself, and then again after a
/// question for it. The standard wants an answer to begin within 200 ms, and it takes
/// another 80 to arrive.
const REPORT: Duration = Duration::from_millis(300);
/// So many quick presses are not lost.
const MOST: i8 = 5;
/// After this many presses that change nothing, the volume is at its end.
const STUCK: u8 = 2;

#[derive(Clone, Debug, Default)]
pub struct Presses {
    /// Presses that are still to do: louder above 0, quieter below.
    steps: i8,
    /// Where the volume shall end, and on which side of it the volume was at first.
    goal: Option<(u8, Option<Direction>)>,
    mute: Option<bool>,
    waits: Option<Wait>,
    /// Presses on the way to the goal that have changed nothing.
    stuck: u8,
}

/// The time after a press or a question.
#[derive(Clone, Debug)]
struct Wait {
    until: Instant,
    asked: bool,
    /// The level before the press.
    before: Option<Level>,
}

impl Direction {
    fn button(self) -> Button {
        match self {
            Self::Louder => Button::Louder,
            Self::Quieter => Button::Quieter,
        }
    }

    fn sign(self) -> i8 {
        match self {
            Self::Louder => 1,
            Self::Quieter => -1,
        }
    }
}

impl Presses {
    pub fn wish(&mut self, wish: Wish) {
        match wish {
            Wish::Step(direction) | Wish::Hold(direction) => {
                self.goal = None;
                let same = (self.steps * direction.sign()).max(0);
                let steps = match wish {
                    Wish::Hold(_) => same.max(1),
                    _ => (same + 1).min(MOST),
                };
                self.steps = steps * direction.sign();
            }
            Wish::Volume(volume) => {
                (self.steps, self.goal, self.stuck) = (0, Some((volume, None)), 0);
            }
            Wish::Mute(muted) => self.mute = Some(muted),
        }
    }

    /// The sound bar has said its level.
    pub fn answered(&mut self, level: Level) {
        let before = self.waits.take().and_then(|wait| wait.before);
        self.stuck = match before == Some(level) {
            true => self.stuck.saturating_add(1),
            false => 0,
        };
        if self.stuck >= STUCK {
            self.goal = None;
        }
    }

    pub fn next(&self) -> Option<Instant> {
        self.waits.as_ref().map(|wait| wait.until)
    }

    /// What to say now.
    pub fn pass(&mut self, level: Option<Level>, now: Instant) -> impl Iterator<Item = Say> {
        let mut says = Vec::new();
        match &mut self.waits {
            Some(wait) if now < wait.until => return says.into_iter(),
            Some(wait) if !wait.asked => {
                (wait.asked, wait.until) = (true, now + REPORT);
                says.push(Say::AskLevel);
                return says.into_iter();
            }
            // Without an answer, nobody knows how far it is to the goal.
            Some(_) => self.goal = None,
            None => {}
        }
        self.waits = None;
        if let Some(button) = self.button(level) {
            says.extend([Say::Press(button), Say::Release]);
            self.wait(false, level, now);
        } else if self.goal.is_some() {
            // The way there is not known yet.
            says.push(Say::AskLevel);
            self.wait(true, None, now);
        }
        says.into_iter()
    }

    fn wait(&mut self, asked: bool, before: Option<Level>, now: Instant) {
        let until = now + REPORT;
        self.waits = Some(Wait {
            until,
            asked,
            before,
        });
    }

    /// The next key, if there is one to press.
    fn button(&mut self, level: Option<Level>) -> Option<Button> {
        if let Some(muted) = self.mute.take()
            && level.is_none_or(|level| level.muted != muted)
        {
            return Some(Button::Mute);
        }
        if self.steps != 0 {
            let direction = match self.steps > 0 {
                true => Direction::Louder,
                false => Direction::Quieter,
            };
            self.steps -= direction.sign();
            return Some(direction.button());
        }
        let (goal, way) = self.goal.take()?;
        let Some(level) = level else {
            self.goal = Some((goal, way));
            return None;
        };
        let volume = level.volume?;
        let direction = match volume < goal {
            true => Direction::Louder,
            false => Direction::Quieter,
        };
        // A step can be wider than what is left. Then this is as close as it gets.
        if volume == goal || way.is_some_and(|way| way != direction) {
            return None;
        }
        self.goal = Some((goal, Some(direction)));
        Some(direction.button())
    }
}
