// SPDX-License-Identifier: GPL-2.0-or-later
//! The clock of the sound and video processor, by which both of its decoders play.
//!
//! One movie owns it, from its first packet to its end. It starts at the same place with each one,
//! see `movie`, and every time that a decoder gets counts from there. A visit to another input or
//! new sound outputs only hold it: the pictures that wait in the decoder's queue have their times
//! already.
use super::{Turn, call};
use crate::chip::Chip;
use std::io::{Error, ErrorKind, Result};
use std::sync::Arc;

/// The clock of the main decoder.
const MAIN: u32 = 0;
/// It runs by itself, at its own speed. In any other mode it would wait for a time in the stream.
const OWN: u32 = 2;
/// Real time, in parts of 1024.
const SPEED: u32 = 1024;
/// As good as real time, but not the same for the decoder, see `Clock::lift`.
const ANOTHER: u32 = 1023;

pub(super) struct Clock {
    chip: Arc<Chip>,
    runs: bool,
}

impl Clock {
    /// Take the clock and hold it at so many milliseconds.
    pub fn open(chip: Arc<Chip>, at: u32, turn: Turn) -> Result<Self> {
        turn.expect(&chip, "Timer_SetMode", &[MAIN, OWN], 1)?;
        turn.expect(&chip, "Timer_Pause", &[MAIN], 1)?;
        turn.expect(&chip, "Timer_SetTime", &[MAIN, at], 1)?;
        turn.expect(&chip, "Timer_SetSpeed", &[MAIN, SPEED], 0)?;
        Ok(Self { chip, runs: false })
    }

    /// Go on from where it is.
    pub fn run(&mut self, turn: Turn) -> Result<()> {
        if !self.runs {
            turn.expect(&self.chip, "Timer_Unpause", &[MAIN], 1)?;
            self.runs = true;
        }
        Ok(())
    }

    pub fn hold(&mut self, turn: Turn) -> Result<()> {
        if self.runs {
            turn.expect(&self.chip, "Timer_Pause", &[MAIN], 1)?;
            self.runs = false;
        }
        Ok(())
    }

    /// Put it to so many milliseconds. It has to be held.
    pub fn set(&self, at: u32, turn: Turn) -> Result<()> {
        turn.expect(&self.chip, "Timer_SetTime", &[MAIN, at], 1)
    }

    /// Let the decoder take away the black screen that it has over the first pictures, or go back
    /// to real time. It only looks whether the speed is another one, so this works while the clock
    /// is held. The answer is about the sound processor, which does not play then.
    pub fn lift(&self, on: bool, turn: Turn) -> Result<()> {
        let speed = if on { ANOTHER } else { SPEED };
        turn.call(&self.chip, "Timer_SetSpeed", &[MAIN, speed])?;
        turn.check()
    }

    /// The milliseconds that it shows.
    pub fn now(&self, turn: Turn) -> Result<u32> {
        let answer = turn.call(&self.chip, "Timer_GetTime", &[MAIN])?;
        turn.check()?;
        match answer.values() {
            &[1, ms] => Ok(ms),
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        // This must still happen when a late answer has ended the movie.
        if self.runs {
            let _ = call(&self.chip, "Timer_Pause", &[MAIN]);
        }
    }
}

/// Microseconds in the ticks of 90 kHz that both decoders count. They have the 33 bits of a packet
/// for that, which are over after 26 hours. Nobody knows what the chip does then, so a stream that
/// goes on for so long without a seek ends before it. The multiplication is in two parts, because
/// a wrong time can be of any size.
pub(super) fn ticks(us: i64) -> Result<u64> {
    let us = us.max(0) as u64;
    let ticks = us / 100 * 9 + (us % 100 * 9 + 50) / 100;
    if ticks >> 33 == 0 {
        Ok(ticks)
    } else {
        Err(Error::other("a time beyond the clock"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_relative_to_the_start_and_end_with_33_bits() {
        let times = [-3000, 20_000, 33_333, 1_000_000].map(|us| ticks(us).unwrap());
        assert_eq!(times, [0, 1800, 3000, 90_000]);
        assert_eq!(ticks(95_443_717_683).unwrap(), (1 << 33) - 1);
        assert!(ticks(95_443_717_689).is_err() && ticks(i64::MAX).is_err());
    }
}
