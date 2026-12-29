// SPDX-License-Identifier: GPL-2.0-or-later
//! Something small beside the focus, like the words about a row, that changes with it.
//!
//! The old one fades as soon as the focus moves. The new one comes when the focus rests, so
//! that nothing flickers while somebody holds a key. The help of the menu does the same, see
//! `sheet`.
use crate::motion::Glide;
use std::time::{Duration, Instant};

pub(super) const FADE: Duration = Duration::from_millis(110);

pub(super) struct Soft<T> {
    /// What is on the screen, and how much of it is there, 0 to 1.
    pub value: T,
    pub presence: f32,
    glide: Glide,
    /// Whether another value waits for its turn.
    is_old: bool,
}

impl<T: Clone + PartialEq> Soft<T> {
    pub fn new(value: T) -> Self {
        Self {
            value,
            presence: 1.0,
            glide: Glide::new(1.0, FADE),
            is_old: false,
        }
    }

    /// Go on to this time on the way to `value`. `rests` is whether a new one can come.
    /// Returns whether it looks different now.
    pub fn follow(&mut self, value: &T, rests: bool, now: Instant) -> bool {
        let before = self.presence;
        if rests && before == 0.0 && self.value != *value {
            self.value.clone_from(value);
        }
        self.is_old = self.value != *value;
        let target = if self.is_old { 0.0 } else { 1.0 };
        self.presence = self.glide.toward(target, now);
        self.presence != before
    }

    /// There is nothing to see of the old one, so nobody has to wait until it is gone.
    pub fn vanish(&mut self) {
        self.presence = 0.0;
        self.glide = Glide::new(0.0, FADE);
    }

    /// Change at once, like a number that somebody counts up. Returns whether it looks
    /// different now.
    pub fn set(&mut self, value: &T) -> bool {
        if self.value == *value {
            return false;
        }
        *self = Self::new(value.clone());
        true
    }

    pub fn moves(&self, now: Instant) -> bool {
        self.is_old || self.glide.moves(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refresh::PICTURE;

    #[test]
    fn the_new_one_waits_until_the_focus_rests() {
        let mut now = Instant::now();
        let mut soft = Soft::new(1);
        assert!(!soft.follow(&1, true, now) && !soft.moves(now));
        for value in 2..9 {
            // Somebody holds a key. Only the first value has ever been there.
            assert_eq!(
                soft.follow(&value, false, now),
                soft.presence < 1.0 && value < 9
            );
            assert_eq!(soft.value, 1);
            assert!(soft.moves(now));
            now += PICTURE;
        }
        assert_eq!(soft.presence, 0.0);
        assert!(soft.follow(&9, true, now) && soft.value == 9);
        while soft.moves(now) {
            now += PICTURE;
            let before = soft.presence;
            assert!(soft.follow(&9, true, now) && soft.presence > before);
        }
        assert_eq!(soft.presence, 1.0);
    }

    #[test]
    fn it_turns_around_if_the_old_one_is_right_again() {
        let now = Instant::now();
        let mut soft = Soft::new("a");
        soft.follow(&"b", false, now);
        let before = soft.presence;
        assert!(before < 1.0);
        soft.follow(&"a", false, now + PICTURE);
        assert!(soft.value == "a" && soft.presence > before);
    }
}
