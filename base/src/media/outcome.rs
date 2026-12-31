// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV hears of a movie of the Cast receiver, for its sentences on the screen (`tv::casting`).
//!
//! The chips thread looks at the movie many times a second, and the TV only hears of a change. If more
//! than one happens between two looks, the last one counts. A failure comes before everything else,
//! because the movie is over then.
//!
//! `Waits` needs the word of the receiver that pictures will come. So it is never about music, which
//! comes without that word, and never about photos, which the receiver's page draws without a movie.
//! It also cannot be about a video that the page refuses before it opens its player: nobody here hears
//! of that one.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CastMovie {
    /// A new stream, possibly while another input is on the screen, or its first picture has come.
    Runs,
    /// The stream on the screen will have pictures, and none has come yet.
    Waits,
    /// It is over or no longer on the screen, and still had no picture.
    Ended,
    /// It cannot go on.
    Failed,
}

#[derive(Default)]
pub(super) struct Outcome {
    latest: Option<CastMovie>,
    waits: bool,
}

impl Outcome {
    pub fn set(&mut self, movie: CastMovie) {
        self.latest = Some(movie);
    }

    /// Another input is on the screen. A movie that still waits when it comes back begins anew.
    pub fn leave(&mut self) {
        *self = Self::default();
    }

    /// The change since the last look. `movie` is there if a movie of the receiver is on the screen,
    /// and says whether it waits for its first picture.
    pub fn take(&mut self, movie: Option<bool>) -> Option<CastMovie> {
        let waits = movie == Some(true);
        let waited = std::mem::replace(&mut self.waits, waits);
        match self.latest.take() {
            // The next stream, with a time of its own.
            Some(CastMovie::Runs) if waits => Some(CastMovie::Waits),
            None if waits && !waited => Some(CastMovie::Waits),
            None if waited && movie.is_some() && !waits => Some(CastMovie::Runs),
            None if waited && !waits => Some(CastMovie::Ended),
            latest => latest,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CastMovie::*;

    #[test]
    fn the_tv_hears_once_of_each_change() {
        let mut outcome = Outcome::default();
        assert_eq!(outcome.take(None), None);
        outcome.set(Runs);
        assert_eq!(outcome.take(Some(true)), Some(Waits));
        assert_eq!(outcome.take(Some(true)), None);
        assert_eq!(outcome.take(Some(false)), Some(Runs));
        assert_eq!(outcome.take(Some(false)), None);
        assert_eq!(outcome.take(None), None);
        // Another try right after the first one has a time of its own.
        for _ in 0..2 {
            outcome.set(Runs);
            assert_eq!(outcome.take(Some(true)), Some(Waits));
        }
        assert_eq!(outcome.take(None), Some(Ended));
        // Sound alone, or a picture within the same look.
        outcome.set(Runs);
        assert_eq!(outcome.take(Some(false)), Some(Runs));
    }

    #[test]
    fn a_failure_counts_more_than_waiting() {
        for movie in [None, Some(true)] {
            let mut outcome = Outcome::default();
            outcome.set(Runs);
            outcome.take(Some(true));
            outcome.set(Failed);
            assert_eq!(outcome.take(movie), Some(Failed));
            assert_eq!(outcome.take(movie), None);
        }
    }

    #[test]
    fn a_movie_that_comes_back_to_the_screen_waits_anew() {
        let mut outcome = Outcome::default();
        outcome.set(Runs);
        assert_eq!(outcome.take(None), Some(Runs));
        assert_eq!(outcome.take(Some(true)), Some(Waits));
        outcome.leave();
        assert_eq!(outcome.take(None), None);
        assert_eq!(outcome.take(Some(true)), Some(Waits));
    }
}
