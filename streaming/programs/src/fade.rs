// SPDX-License-Identifier: GPL-2.0-or-later
//! How loud the program wants its film: a level that is reached in some time along a curve.
//!
//! Netflix's program fades the sound of a film with it, for example when a preview ends, and mutes a
//! film with a level of 0. It is the film's own level. The volume of the TV belongs to the person and
//! is not touched. `film` asks for the level at each look and has the base play the frames so loud, in
//! steps of a quarter decibel.
use crate::film::with;
use crate::{FAILED, say};
use std::mem::MaybeUninit;
use std::time::{Duration, Instant};

/// What `Tplf_TDP_SetAudio` can want. The other numbers are not known, and no program has used one.
const FADE: u32 = 3;
/// The level of a film that is as loud as it was made.
const FULL: f32 = 65536.0;

/// The third power of the time, as the usual curves with "cubic" in their name have it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Curve {
    #[default]
    Even,
    SlowAtFirst,
    SlowAtTheEnd,
}

impl Curve {
    fn read(number: u32) -> Option<Self> {
        match number {
            0 => Some(Self::Even),
            4 => Some(Self::SlowAtFirst),
            5 => Some(Self::SlowAtTheEnd),
            _ => None,
        }
    }

    /// How much of the way is done after this part of the time, both from 0 to 1.
    fn at(self, time: f32) -> f32 {
        match self {
            Self::Even => time,
            Self::SlowAtFirst => time.powi(3),
            Self::SlowAtTheEnd => 1.0 - (1.0 - time).powi(3),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Fade {
    from: f32,
    to: f32,
    /// None if the level has always been this one.
    since: Option<Instant>,
    lasts: Duration,
    curve: Curve,
}

/// A film begins as loud as it was made.
impl Default for Fade {
    fn default() -> Self {
        Self {
            from: 1.0,
            to: 1.0,
            since: None,
            lasts: Duration::ZERO,
            curve: Curve::Even,
        }
    }
}

impl Fade {
    /// The level now, from 0 to 1.
    pub fn level(&self, now: Instant) -> f32 {
        let Some(since) = self.since.filter(|_| !self.is_over(now)) else {
            return self.to;
        };
        let time = (now - since).as_secs_f32() / self.lasts.as_secs_f32();
        self.from + (self.to - self.from) * self.curve.at(time)
    }

    pub fn is_over(&self, now: Instant) -> bool {
        self.since
            .is_none_or(|since| now.saturating_duration_since(since) >= self.lasts)
    }

    /// Another one follows, from where the level is now.
    pub fn next(&self, to: f32, lasts: Duration, curve: Curve, now: Instant) -> Self {
        Self {
            from: self.level(now),
            to: to.clamp(0.0, 1.0),
            since: Some(now),
            lasts,
            curve,
        }
    }
}

/// The program's words. The second one is not set.
#[repr(C)]
#[derive(Clone, Copy)]
struct Wish {
    what: u32,
    _unused: MaybeUninit<u32>,
    level: i32,
    milliseconds: u32,
    curve: u32,
}

#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_TDP_SetAudio(_: u32, id: u32, wish: *const Wish) -> i32 {
    // SAFETY: the program gives its words.
    let wish = unsafe { wish.read() };
    let curve = Curve::read(wish.curve).filter(|_| wish.what == FADE);
    let Some(curve) = curve else {
        say(&format!(
            "no sound of kind {}, curve {}",
            wish.what, wish.curve
        ));
        return FAILED;
    };
    let lasts = Duration::from_millis(wish.milliseconds.into());
    let level = wish.level as f32 / FULL;
    crate::answer(with(|film| {
        let is_there = film.side(id).is_some();
        if is_there {
            film.fade = film.fade.next(level, lasts, curve, Instant::now());
        }
        is_there
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_begins_where_the_last_one_is_and_ends_at_its_level() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let whole = Fade::default();
        assert!(whole.level(start) == 1.0 && whole.is_over(start));
        let second = Duration::from_secs(1);
        let out = whole.next(0.0, second, Curve::Even, start);
        assert_eq!(
            [0, 250, 1000, 5000].map(|ms| out.level(after(ms))),
            [1.0, 0.75, 0.0, 0.0]
        );
        assert!(!out.is_over(after(999)) && out.is_over(after(1000)));
        // The person comes back to the film before it is silent.
        let back = out.next(1.0, second, Curve::SlowAtFirst, after(500));
        assert_eq!(
            [500, 1000, 1500].map(|ms| back.level(after(ms))),
            [0.5, 0.5625, 1.0]
        );
        let back = out.next(1.0, second, Curve::SlowAtTheEnd, after(500));
        assert_eq!(back.level(after(1000)), 0.9375);
        // At once, and never louder than it was made.
        let now = back.next(3.0, Duration::ZERO, Curve::Even, after(600));
        assert_eq!(now.level(after(600)), 1.0);
    }
}
