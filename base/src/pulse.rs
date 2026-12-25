// SPDX-License-Identifier: GPL-2.0-or-later
//! Whether the frame converter is still the one that Lumo has set up.
//!
//! The converter has a watchdog of its own. It starts again when its program hangs, or when
//! the panel has lost the picture's line for ten seconds. Then it has forgotten everything
//! that Lumo told it, and the screen stays dark. Nobody says so, but it counts how often it
//! was asked for its pulse since its start. An answer that does not continue the count
//! comes from a new start.
//!
//! The same question makes the converter look at the line to the panel. It gives up when it
//! finds the line broken and has last seen it whole ten seconds ago or more. So `EVERY` has
//! to be a lot shorter: a line that is only disturbed for a moment is whole again at the
//! next question.
//!
//! `Pulse` also waits for the converter's start, and it pulls the reset line of one that
//! does not answer any more. After an error of `start` or `check` the converter has to be
//! set up again: `worker` reports its end, and with it the whole program ends and starts
//! again, see `guard`. If nothing of this helps, the program ends too often, and the power
//! controller starts the whole TV again.
use crate::controller::Controller;
use crate::converter::Converter;
use crate::note;
use std::io::{Error, ErrorKind, Result};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

const STARTED: u16 = 0x0105;
/// The answer to `STARTED` once the start is over.
const OVER: u8 = 2;
const PULSE: u16 = 0x0106;
/// A new picture puts the next question off by up to 1.5 seconds more, see `Picture::is_busy`.
const EVERY: Duration = Duration::from_secs(2);
/// How long the converter may be silent. Some orders kept the one in the TV busy for up to
/// 2.4 seconds.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long its start may take. The loader has started it long before Lumo, but after a
/// reset the one in the TV listened after 5.5 seconds. `guard` counts five ends in a minute
/// as too many, and that has to stay possible.
const START: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(100);

/// The answers so far.
#[derive(Debug, Default)]
struct Count {
    /// The last answer.
    last: Option<u8>,
    /// The questions without an answer since then, and when the first of them was. The
    /// converter can have counted them.
    missed: u8,
    silent: Option<Instant>,
}

impl Count {
    /// Take the next answer, or `None` if there was none. An error is the end of the
    /// converter that Lumo knows. Only a silent one has the kind `TimedOut`.
    fn hear(&mut self, answer: Option<u8>, now: Instant) -> Result<()> {
        let Some(count) = answer else {
            self.missed = self.missed.saturating_add(1);
            let since = *self.silent.get_or_insert(now);
            return match now - since {
                time if time < PATIENCE => Ok(()),
                _ => Err(Error::new(ErrorKind::TimedOut, "the converter is silent")),
            };
        };
        let (before, missed) = (self.last.replace(count), self.missed);
        (self.missed, self.silent) = (0, None);
        match before.map(|before| count.wrapping_sub(before)) {
            Some(more) if more == 0 || more - 1 > missed => {
                Err(Error::other("the converter has started again"))
            }
            _ => Ok(()),
        }
    }
}

pub struct Pulse {
    converter: Arc<Converter>,
    controller: Arc<Controller>,
    count: Count,
    next: Instant,
}

impl Pulse {
    /// Wait for the end of the converter's start. Call this before it hears its first
    /// settings, so that no new start after them goes unnoticed.
    pub fn start(converter: Arc<Converter>, controller: Arc<Controller>) -> Result<Self> {
        let end = Instant::now() + START;
        let mut pulse = Self {
            converter,
            controller,
            count: Count::default(),
            next: Instant::now(),
        };
        if let Err(error) = pulse.converter.wait_for_start(START) {
            note!("{error}");
            pulse.restart();
            return Err(Error::other("the converter has not finished its start"));
        }
        loop {
            let answer = pulse.converter.ask(STARTED, &[]);
            if answer.as_ref().is_ok_and(|answer| *answer == [OVER]) {
                pulse.check()?;
                return Ok(pulse);
            }
            if Instant::now() >= end {
                if answer.is_err() {
                    pulse.restart();
                }
                return Err(Error::other("the converter has not finished its start"));
            }
            sleep(PAUSE);
        }
    }

    /// Ask when it is time for it. After an error, the converter has to be set up again.
    pub fn check(&mut self) -> Result<()> {
        if Instant::now() < self.next {
            return Ok(());
        }
        let answer = match self.converter.ask(PULSE, &[]) {
            Ok(answer) => answer.first().copied(),
            Err(error) => {
                note!("the pulse of the converter: {error}");
                None
            }
        };
        self.next = Instant::now() + EVERY;
        let heard = self.count.hear(answer, Instant::now());
        if let Err(error) = &heard
            && error.kind() == ErrorKind::TimedOut
        {
            self.restart();
        }
        heard
    }

    fn restart(&self) {
        note!("the converter does not answer, so Lumo starts it again");
        if let Err(error) = self.controller.restart_converter() {
            note!("{error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the converter counts as the same after the last of these answers, one per
    /// second. The ones before it must not end it.
    fn is_the_same_after(answers: &[Option<u8>]) -> bool {
        let (mut count, start) = (Count::default(), Instant::now());
        let mut hear = |(i, answer): (u64, &Option<u8>)| {
            count.hear(*answer, start + Duration::from_secs(i)).is_ok()
        };
        let mut heard: Vec<bool> = (0..).zip(answers).map(&mut hear).collect();
        let last = heard.pop().unwrap();
        assert!(heard.into_iter().all(|same| same), "{answers:?}");
        last
    }

    #[test]
    fn a_count_that_does_not_go_on_is_a_new_start() {
        assert!(is_the_same_after(&[Some(17)]));
        assert!(is_the_same_after(&[Some(17), Some(18), Some(19)]));
        assert!(is_the_same_after(&[Some(255), Some(0)]));
        assert!(!is_the_same_after(&[Some(17), Some(1)]));
        assert!(!is_the_same_after(&[Some(1), Some(1)]));
        assert!(!is_the_same_after(&[Some(17), Some(19)]));
    }

    #[test]
    fn a_question_without_an_answer_can_have_been_counted() {
        assert!(is_the_same_after(&[Some(17), None, None, Some(18)]));
        assert!(is_the_same_after(&[Some(17), None, None, Some(20)]));
        assert!(!is_the_same_after(&[Some(17), None, None, Some(21)]));
        assert!(!is_the_same_after(&[Some(17), None, None, Some(1)]));
        // Only the questions since the last answer count.
        assert!(!is_the_same_after(&[Some(17), None, Some(18), Some(20)]));
    }

    #[test]
    fn a_silent_converter_gets_a_few_seconds() {
        assert!(is_the_same_after(&[None; 5]));
        assert!(!is_the_same_after(&[None; 6]));
        // An answer starts the time again.
        let mut answers = [None; 10];
        answers[4] = Some(3);
        assert!(is_the_same_after(&answers));
    }
}
