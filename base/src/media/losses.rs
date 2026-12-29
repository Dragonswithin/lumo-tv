// SPDX-License-Identifier: GPL-2.0-or-later
//! How many pictures of a movie nobody has seen, for the receiver that sent it.
//!
//! A page asks the receiver for this number, and some pages choose a smaller picture when too many
//! are missing. Two parts of a movie leave pictures out: `backlog` in front of a slow decoder, and
//! the decoder itself if the time of a picture is over. The latter also happens at every jump, to
//! all that is older than the chosen place. That is no loss, so only what it leaves out in a movie
//! that has begun counts here.
//!
//! `movie` samples this with the decoder. Cast and Player get
//! `Kind::LeftOut`. A Web sink can ask for both counts together.
use lumo_line::cast::media::{Kind, Message};

#[derive(Default)]
pub(super) struct Losses {
    /// The decoder's own count at the last look, and what of it counts.
    before: u32,
    by_decoder: u32,
    /// Cast assumes an initial zero. Player displays no value before
    /// the first measurement, so it needs one explicit initial count.
    said: Last,
    /// Last pair given to a Web sink. The two counts need to describe
    /// the same clock report, even when only one of them changes.
    web: Option<[u32; 2]>,
}

#[derive(Default)]
enum Last {
    Waiting,
    First,
    #[default]
    Zero,
    Count(u32),
}

impl Losses {
    pub fn web() -> Self {
        Self {
            web: Some([0, 0]),
            ..Self::default()
        }
    }

    pub fn player() -> Self {
        Self {
            said: Last::Waiting,
            ..Self::default()
        }
    }

    /// The decoder has left out `count` pictures since the movie came. `has_begun` is false as long
    /// as the first one is on its way to the screen.
    pub fn look(&mut self, count: u32, has_begun: bool) {
        if has_begun {
            if matches!(self.said, Last::Waiting) {
                self.said = Last::First;
            }
            self.by_decoder = self
                .by_decoder
                .saturating_add(count.saturating_sub(self.before));
        }
        self.before = count;
    }

    /// Read the shown count only for the Web sinks that asked for it.
    /// The first actual picture may be held on screen during a pause.
    pub fn report(
        &mut self,
        number: u32,
        by_backlog: u32,
        shown: impl FnOnce() -> u32,
    ) -> Option<Message> {
        if let Some(last) = &mut self.web {
            let shown = last[0].max(shown());
            let omitted = last[1].max(self.by_decoder.saturating_add(by_backlog));
            if shown == 0 || *last == [shown, omitted] {
                return None;
            }
            *last = [shown, omitted];
            let counts = (i64::from(shown) << 32) | i64::from(omitted);
            return Some(Message::new(number, Kind::VideoCounts, counts));
        }
        self.news(by_backlog)
            .map(|count| Message::new(number, Kind::LeftOut, count.into()))
    }

    /// The number for the receiver together with that of `backlog`, if it is a new one.
    pub fn news(&mut self, by_backlog: u32) -> Option<u32> {
        let all = self.by_decoder.saturating_add(by_backlog);
        match self.said {
            Last::Waiting => return None,
            Last::Zero if all == 0 => return None,
            Last::Count(previous) if previous == all => return None,
            _ => {}
        }
        self.said = Last::Count(all);
        Some(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_distinguishes_no_reading_from_zero_and_counts_after_a_seek() {
        let mut losses = Losses::player();
        assert_eq!(losses.news(0), None);
        losses.look(13, false);
        assert_eq!(losses.news(0), None);
        losses.look(13, true);
        assert_eq!(losses.news(0), Some(0));
        assert_eq!(losses.news(0), None);
        losses.look(15, true);
        assert_eq!(losses.news(1), Some(3));
        losses.look(u32::MAX, true);
        losses.look(0, true);
        losses.look(40, true);
        assert_eq!(losses.news(1), Some(u32::MAX));
    }

    #[test]
    fn what_a_jump_leaves_out_is_no_loss() {
        let mut losses = Losses::default();
        for count in [0, 12, 85] {
            losses.look(count, false);
        }
        assert_eq!(losses.news(0), None);
        losses.look(85, true);
        assert_eq!(losses.news(0), None);
        // Now they are missing on the screen.
        losses.look(88, true);
        assert_eq!((losses.news(0), losses.news(0)), (Some(3), None));
        // The clock waits for a first picture again.
        losses.look(100, false);
        losses.look(101, true);
        assert_eq!(losses.news(0), Some(4));
    }

    #[test]
    fn both_parts_count_together() {
        let mut losses = Losses::default();
        assert_eq!(losses.news(19), Some(19));
        losses.look(2, true);
        assert_eq!((losses.news(19), losses.news(25)), (Some(21), Some(27)));
        // Another count of the decoder's than that of this movie is no reason for a wild number.
        losses.look(0, true);
        assert_eq!(losses.news(25), None);
    }
}
