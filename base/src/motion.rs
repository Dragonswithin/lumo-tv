// SPDX-License-Identifier: GPL-2.0-or-later
//! Numbers that move smoothly from one value to another.
//!
//! The place on the way comes from the time alone. If the TV manages fewer pictures than
//! usual, a movement still takes as long as it should.
//!
//! The elements move for 110 to 240 ms. The eyes can follow that, and nobody has to wait.
//! Short ways and those that somebody sees often take the least.
use crate::refresh::PICTURE;
use std::time::{Duration, Instant};

/// `Pace` gives each picture the time that is so long before it is seen. The number for a
/// picture is the one of that later moment, so the first one of a movement already moves.
const AHEAD: Duration = PICTURE;

/// A number that starts fast and arrives slowly, or the other way around when it leaves.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    from: f32,
    to: f32,
    start: Option<Instant>,
    length: Duration,
    leaves: bool,
}

impl Glide {
    /// A number that rests. `length` is how long each of its movements takes.
    pub const fn new(value: f32, length: Duration) -> Self {
        Self {
            from: value,
            to: value,
            start: None,
            length,
            leaves: false,
        }
    }

    /// The number for a picture that is drawn now, on its way to `target`. Another
    /// target than before begins a new movement from where the number is.
    pub fn toward(&mut self, target: f32, now: Instant) -> f32 {
        if target != self.to {
            self.from = self.at(now - AHEAD);
            self.to = target;
            self.start = Some(now);
            self.leaves = false;
        }
        self.at(now)
    }

    /// The same for something large that goes out of the picture. It is fastest at the end.
    /// Otherwise it would be gone after a few steps, before the eyes can follow.
    pub fn leave(&mut self, target: f32, now: Instant) -> f32 {
        let is_new = target != self.to;
        self.toward(target, now);
        self.leaves |= is_new;
        self.at(now)
    }

    /// Whether the number of a later picture is another one.
    pub fn moves(&self, now: Instant) -> bool {
        self.left(now) > 0.0
    }

    fn at(&self, now: Instant) -> f32 {
        let left = self.left(now);
        let way = if self.leaves {
            left * (2.0 - left)
        } else {
            left.powi(3)
        };
        self.to + (self.from - self.to) * way
    }

    /// How much of the time of the movement is left, 1 to 0.
    fn left(&self, now: Instant) -> f32 {
        self.start.map_or(0.0, |start| {
            let passed = (now + AHEAD).saturating_duration_since(start);
            (1.0 - passed.as_secs_f32() / self.length.as_secs_f32()).max(0.0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LENGTH: Duration = Duration::from_millis(180);

    #[test]
    fn a_movement_takes_its_time_however_many_pictures_there_are() {
        for step in [1, 16, 50, 170] {
            let start = Instant::now();
            let mut glide = Glide::new(0.0, LENGTH);
            let (mut now, mut before) = (start, 0.0);
            while glide.toward(1.0, now) < 1.0 || glide.moves(now) {
                let value = glide.toward(1.0, now);
                assert!(value >= before && value > 0.0, "{value}");
                before = value;
                now += Duration::from_millis(step);
            }
            let took = now + AHEAD - start;
            assert!(took >= LENGTH && took <= LENGTH + Duration::from_millis(step + 1));
        }
    }

    #[test]
    fn what_leaves_becomes_faster_until_it_is_gone() {
        let start = Instant::now();
        let mut glide = Glide::new(1.0, LENGTH);
        let steps = (0..11).map(|step| start + PICTURE * step);
        let places: Vec<_> = steps.map(|now| glide.leave(0.0, now)).collect();
        let ways: Vec<_> = places.windows(2).map(|two| two[0] - two[1]).collect();
        assert!(places[0] < 1.0 && places[9] > 0.0 && places[10] == 0.0);
        assert!(ways[..9].is_sorted(), "{ways:?}");
        // It can still come back, as something that arrives.
        let mut glide = Glide::new(1.0, LENGTH);
        let there = glide.leave(0.0, start);
        let back = glide.toward(1.0, start + PICTURE);
        assert!(there < back && back < 1.0);
        assert_eq!(glide.toward(1.0, start + LENGTH + PICTURE), 1.0);
    }

    #[test]
    fn turning_back_starts_from_where_it_is() {
        let start = Instant::now();
        let mut glide = Glide::new(0.0, LENGTH);
        assert!(!glide.moves(start));
        glide.toward(1.0, start);
        let halfway = start + Duration::from_millis(40);
        let there = glide.toward(1.0, halfway);
        let back = glide.toward(0.0, halfway + AHEAD);
        assert!(back < there + 0.2 && back > there - 0.3, "{there} {back}");
        assert_eq!(glide.toward(0.0, halfway + LENGTH + AHEAD), 0.0);
    }
}
