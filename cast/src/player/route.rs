// SPDX-License-Identifier: GPL-2.0-or-later
//! Which decoder gets the pictures of a movie: the TV's own one, through the base, or FFmpeg in
//! this process.
//!
//! The TV's decoder gets every movie first. It can refuse until its first picture has come out.
//! FFmpeg only has H.264, so a copy of everything that such a movie sent stays here until then.
//! After a refusal it begins with these copies again, see `waiting`. A refused movie of another code
//! or with encrypted pictures is over.
use lumo_line::cast::media::{Kind, Message};
use std::collections::VecDeque;

/// Give up the copies when they get larger than this. The decoder has had more than any first
/// picture of H.264 needs then. The usual ones take less than a tenth of it.
const COPIES: usize = 16 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub(super) enum Route {
    /// To the base, with a copy.
    Trying(VecDeque<Message>),
    /// To the base only.
    Outside,
    /// To FFmpeg.
    Here,
}

impl Route {
    pub fn is_outside(&self) -> bool {
        *self != Self::Here
    }

    /// This went to the base.
    pub fn passed(&mut self, message: Message) {
        if let Self::Trying(copies) = self
            && matches!(message.kind, Kind::Picture | Kind::VideoEnd)
        {
            copies.push_back(message);
            if copies.iter().map(|m| m.data.len()).sum::<usize>() > COPIES {
                self.settle();
            }
        }
    }

    /// The TV's decoder works and can no longer refuse this movie, or nobody else could take it.
    pub fn settle(&mut self) {
        *self = Self::Outside;
    }

    /// Take the movie back. The answer is everything that went to the base so far, or nothing if
    /// that is gone.
    pub fn refuse(&mut self) -> Option<VecDeque<Message>> {
        let Self::Trying(copies) = self else {
            return None;
        };
        let copies = std::mem::take(copies);
        *self = Self::Here;
        Some(copies)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(kind: Kind, pts: i64, length: usize) -> Message {
        let mut message = Message::new(1, kind, pts);
        message.data = vec![1; length];
        message
    }

    #[test]
    fn a_refused_movie_starts_again_with_everything_in_order() {
        let mut route = Route::Trying(VecDeque::new());
        route.passed(message(Kind::VideoShape, 5, 0));
        for (pts, length) in [(0, 4), (80_000, 5), (40_000, 6)] {
            route.passed(message(Kind::Picture, pts, length));
        }
        route.passed(message(Kind::VideoEnd, 120_000, 0));
        assert!(route.is_outside());
        let copies = route.refuse().unwrap();
        let times: Vec<_> = copies.iter().map(|m| (m.kind, m.pts)).collect();
        assert_eq!(times[1], (Kind::Picture, 80_000));
        assert_eq!(times[3], (Kind::VideoEnd, 120_000));
        assert!(!route.is_outside());
        assert_eq!(route.refuse(), None);
    }

    #[test]
    fn a_working_decoder_or_too_many_bytes_end_the_copies() {
        let mut route = Route::Trying(VecDeque::new());
        route.passed(message(Kind::Picture, 0, 4));
        route.settle();
        route.passed(message(Kind::Picture, 0, 4));
        assert_eq!(route, Route::Outside);
        assert_eq!(route.refuse(), None);
        let mut route = Route::Trying(VecDeque::new());
        for _ in 0..8 {
            route.passed(message(Kind::Picture, 0, COPIES / 8));
        }
        assert!(matches!(route, Route::Trying(_)));
        route.passed(message(Kind::Picture, 0, 4));
        assert_eq!(route, Route::Outside);
    }
}
