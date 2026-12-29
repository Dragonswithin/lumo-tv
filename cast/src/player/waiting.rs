// SPDX-License-Identifier: GPL-2.0-or-later
//! The compressed pictures of a movie that wait for FFmpeg, and which of them it never gets.
//!
//! `player` puts every picture in here as soon as it comes, so that sound and controls pass it, and
//! takes the next one out when FFmpeg has finished the last.
//!
//! Our own processors are too slow for many movies. The clock goes by the sound and does not wait
//! for them, so the picture would come later and later. Every picture that FFmpeg does not get
//! brings it closer to its sound again:
//!
//! - One that no other is made from, as soon as a later one would be on the screen instead. In many
//!   movies that is every second one.
//! - All in front of a key picture that is due already, because that one needs nothing from before.
//!
//! In a movie with only the second kind, as many phones record it, the picture falls behind until the
//! next key picture and is on time again from there on. In the base, `media::backlog` does this job
//! for the TV's decoder, whose queue takes nothing back.
use super::worker::Packet;
use lumo_line::cast::h264;
use std::collections::VecDeque;
use std::io::{ErrorKind, Result};

/// Up to so many bytes `player` takes the next one from the receiver: a few seconds of a movie. Then
/// the sound has to wait, too. The clock stops without it, and FFmpeg can catch up.
const ROOM: usize = 16 * 1024 * 1024;

struct Picture {
    pts: i64,
    data: Vec<u8>,
    is_key: bool,
    /// Another one is made from it, or it brings numbers for later ones.
    is_needed: bool,
    has_sets: bool,
}

#[derive(Default)]
pub(super) struct Waiting {
    here: VecDeque<Picture>,
    bytes: usize,
    /// The place of the last picture that FFmpeg got, in the order of the screen.
    latest: Option<i64>,
    /// No other picture will come, and FFmpeg has heard that or not.
    is_closed: bool,
    has_ended: bool,
    left_out: u64,
}

impl Waiting {
    pub fn has_room(&self) -> bool {
        self.bytes <= ROOM
    }

    pub fn is_empty(&self) -> bool {
        self.here.is_empty()
    }

    /// How many FFmpeg did not get that somebody would have seen.
    pub fn left_out(&self) -> u64 {
        self.left_out
    }

    pub fn push(&mut self, pts: i64, data: Vec<u8>) -> Result<()> {
        if self.is_closed {
            return Err(ErrorKind::InvalidData.into());
        }
        self.bytes += data.len();
        self.here.push_back(Picture {
            is_key: h264::is_key(&data),
            is_needed: h264::is_needed(&data),
            has_sets: h264::has_sets(&data),
            pts,
            data,
        });
        Ok(())
    }

    /// The end of the movie comes behind all pictures.
    pub fn close(&mut self) -> Result<()> {
        if std::mem::replace(&mut self.is_closed, true) {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    /// What FFmpeg gets next, a picture or the end. One that it gets now comes out at `due`, and
    /// nobody sees anything from before `origin`, the chosen place in the movie.
    pub fn next(&mut self, due: i64, origin: i64) -> Option<Packet> {
        let count = self.useless(due);
        for picture in self.here.drain(..count) {
            self.bytes -= picture.data.len();
            self.left_out += u64::from(picture.pts >= origin);
        }
        if let Some(picture) = self.here.pop_front() {
            self.bytes -= picture.data.len();
            self.latest = self.latest.max(Some(picture.pts));
            return Some(Some((picture.data, picture.pts)));
        }
        let is_over = self.is_closed && !self.has_ended;
        self.has_ended |= is_over;
        is_over.then_some(None)
    }

    /// How many of the first ones are of no use any more.
    fn useless(&self, due: i64) -> usize {
        // FFmpeg must not miss new numbers, so one that brings some is the last to jump to.
        let sets = self.here.iter().position(|picture| picture.has_sets);
        let most = sets.map_or(self.here.len(), |place| place + 1);
        let mut keys = self.here.iter().take(most);
        let key = keys.rposition(|key| key.is_key && key.pts <= due);
        let before = key.unwrap_or(0);
        // The screen has this one at `due`. They come in another order than they are shown.
        let times = self.here.iter().map(|picture| picture.pts);
        let on_screen = times.chain(self.latest).filter(|pts| *pts <= due).max();
        let rest = self.here.iter().skip(before);
        let late = rest.take_while(|picture| !picture.is_needed && Some(picture.pts) < on_screen);
        before + late.count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: i64 = 40_000;
    /// The first byte of a unit: numbers, a key picture, one that others are made from, and one that
    /// is only there to be seen.
    const SETS: u8 = 0x67;
    const KEY: u8 = 0x65;
    const NEEDED: u8 = 0x41;
    const FREE: u8 = 1;

    fn data(units: &[u8]) -> Vec<u8> {
        let units = units.iter();
        units.flat_map(|unit| [0, 0, 1, *unit, 0x9a]).collect()
    }

    /// One picture after the other, 40 ms apart, each with these units.
    fn waiting(pictures: &[&[u8]]) -> Waiting {
        let mut waiting = Waiting::default();
        for (i, units) in pictures.iter().enumerate() {
            waiting.push(i as i64 * STEP, data(units)).unwrap();
        }
        waiting
    }

    /// The number of the picture that FFmpeg gets at this place of the clock.
    fn at(waiting: &mut Waiting, due: i64) -> Option<i64> {
        let (_, pts) = waiting.next(due, 0)??;
        Some(pts / STEP)
    }

    #[test]
    fn a_fast_decoder_gets_everything_in_order() {
        let mut waiting = waiting(&[&[SETS, KEY], &[FREE], &[NEEDED], &[KEY], &[FREE]]);
        for i in 0..5 {
            assert_eq!(at(&mut waiting, i * STEP), Some(i));
        }
        assert_eq!((waiting.left_out(), waiting.bytes), (0, 0));
        assert!(waiting.is_empty() && waiting.next(0, 0).is_none());
    }

    #[test]
    fn a_late_one_does_without_what_nothing_is_made_from() {
        let mut waiting = waiting(&[&[KEY], &[FREE], &[NEEDED], &[FREE], &[FREE], &[NEEDED]]);
        assert_eq!(at(&mut waiting, 0), Some(0));
        // Everything is due, but only the pictures that others need are worth the time.
        assert_eq!(at(&mut waiting, 9 * STEP), Some(2));
        assert_eq!(at(&mut waiting, 4 * STEP), Some(4));
        assert_eq!(at(&mut waiting, 4 * STEP), Some(5));
        assert_eq!(waiting.left_out(), 2);
    }

    #[test]
    fn the_one_that_belongs_on_the_screen_is_not_late() {
        // Two pictures that come behind the one that they are made from, and its successor.
        let arrive = |waiting: &mut Waiting| {
            for (place, unit) in [(0, KEY), (3, NEEDED), (1, FREE), (2, FREE), (6, NEEDED)] {
                waiting.push(place * STEP, data(&[unit])).unwrap();
            }
        };
        for (due, expected) in [(0, [0, 3, 1]), (2, [0, 3, 2]), (3, [0, 3, 6])] {
            let mut waiting = Waiting::default();
            arrive(&mut waiting);
            let got = expected.map(|_| at(&mut waiting, due * STEP + 1).unwrap());
            assert_eq!(got, expected, "{due}");
        }
    }

    #[test]
    fn it_jumps_to_the_last_key_picture_that_is_due() {
        let group: [&[u8]; 4] = [&[KEY], &[NEEDED], &[NEEDED], &[NEEDED]];
        let mut waiting = waiting(&[group, group, group].concat());
        assert_eq!(at(&mut waiting, 0), Some(0));
        assert_eq!(at(&mut waiting, 4 * STEP - 1), Some(1));
        assert_eq!(at(&mut waiting, 9 * STEP), Some(8));
        assert_eq!(at(&mut waiting, 20 * STEP), Some(9));
        assert_eq!(waiting.left_out(), 6);
    }

    #[test]
    fn it_never_misses_new_numbers() {
        let mut waiting = waiting(&[&[NEEDED], &[SETS, KEY], &[NEEDED], &[KEY], &[SETS, NEEDED]]);
        for expected in [1, 3, 4] {
            assert_eq!(at(&mut waiting, 9 * STEP), Some(expected));
        }
        assert_eq!(waiting.left_out(), 2);
    }

    #[test]
    fn nobody_misses_what_comes_before_the_chosen_place() {
        let mut waiting = waiting(&[&[KEY], &[FREE], &[FREE], &[NEEDED]]);
        waiting.next(2 * STEP, 2 * STEP);
        let (_, pts) = waiting.next(3 * STEP, 2 * STEP).unwrap().unwrap();
        assert_eq!((pts, waiting.left_out()), (3 * STEP, 1));
    }

    #[test]
    fn the_end_comes_once_and_behind_everything() {
        let mut waiting = waiting(&[&[KEY], &[FREE], &[FREE]]);
        waiting.close().unwrap();
        assert!(waiting.close().is_err() && waiting.push(0, data(&[KEY])).is_err());
        assert!(waiting.next(0, 0).unwrap().is_some());
        // The last picture of a movie stays on the screen, however late it is.
        assert_eq!(at(&mut waiting, 9 * STEP), Some(2));
        assert!(waiting.next(9 * STEP, 0).unwrap().is_none());
        assert!(waiting.next(9 * STEP, 0).is_none());
    }

    #[test]
    fn a_flood_stays_with_the_receiver() {
        let mut waiting = Waiting::default();
        waiting.push(0, vec![0; ROOM]).unwrap();
        assert!(waiting.has_room());
        waiting.push(STEP, vec![0; 1]).unwrap();
        assert!(!waiting.has_room());
        waiting.next(0, 0);
        assert!(waiting.has_room());
    }
}
