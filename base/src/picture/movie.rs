// SPDX-License-Identifier: GPL-2.0-or-later
//! A movie from the TV's own decoder on its way through the picture processor.
//!
//! The processor gets such a movie straight from the decoder and recognizes it by itself. In its
//! usual mode it sends each size and rate to the converter in its own way, and covers the screen
//! for half a second or more whenever one of them changes. A stream that follows the speed of the
//! network changes its size all the time. So the processor is in its other mode for movies: it makes
//! each of them a 4K picture by itself, the line to the converter stays as it is, and another size
//! needs no cover.
//!
//! A page alone crosses the line as 1080p over a few lanes, in the usual mode. In the other one the
//! converter in the TV saw nothing of a page before the first movie, whatever the number of lanes
//! was. After a movie it sees the page, because the processor stays with 4K until it gets another
//! source. So the mode and the line change once for each visit to Chromecast, with the first movie,
//! see `Movie::needs_all_lanes`, and nothing can be seen while they do. Standby and the film of an
//! app are no other source.
//!
//! `Movie` keeps count of all that and asks the processor. `picture` calls it from its thread,
//! gives the orders to `link` and closes the cover meanwhile.
use super::{BLANK, BUSY, OWN};
use crate::chips::Chips;
use crate::memory::Shared;
use crate::note;
use crate::signal::{Seen, Signal};
use std::io::Result;
use std::time::{Duration, Instant};

/// Functions of the picture processor.
mod chip {
    use crate::chip::Call;
    /// Writes the measured signal to an address, as for a socket.
    pub const SIGNAL: Call = super::super::chip::SIGNAL;
    /// Writes a byte to each of two addresses: whether the processor covers the picture, and
    /// whether there is one. Lumo's own cover counts, too.
    pub const COVERED: Call = Call::picture("GetPicStatus");
    /// How it goes on when a movie changes: 0 with a new line, 2 with the same. Another number
    /// covers the screen and lets it look for the movie again, so this is not for each movie.
    pub const CHANGES: Call = Call::picture("EnableSeamless");
}

/// Messages to the converter.
mod converter {
    /// Whether it leaves the screen open when its picture changes, for the main picture.
    pub const CHANGES: u16 = 0x1107;
}

/// The number of the main picture for both chips.
const MAIN: u8 = 1;
/// The mode of the processor in which the line stays.
const SAME_LINE: u32 = 2;
/// The words that an answer needs: those of a signal and two for `chip::COVERED`.
pub(super) const ANSWER: usize = super::ANSWER + 2;
/// How often to look at a movie that runs. It can go on in another size.
const LOOK: Duration = Duration::from_millis(100);
/// So long nobody asks after that has happened. The processor needs about half a second for the
/// other size and holds every question meanwhile, and with it the thread that also feeds the sound.
const CHANGING: Duration = Duration::from_millis(700);
/// An answer that takes longer gets into the log.
const HELD: Duration = Duration::from_millis(100);
/// The processor covers a new movie for about a third of a second. If it says so for much longer,
/// that does not count.
const COVERED: Duration = Duration::from_secs(2);

/// The most pictures per second that cross the line twice.
const SLOW: u16 = 30;

#[derive(Default)]
pub(super) struct Movie {
    /// Whether both chips go on with the same line, unknown after the start.
    keeps_line: Option<bool>,
    /// Whether the chosen input can have a movie.
    can_come: bool,
    /// Whether the decoder has a movie or gets one now, whichever input is on the screen.
    is_expected: bool,
    /// Whether the processor has had one from this source.
    has_come: bool,
    /// What the processor sees of it, and until when that is good enough.
    seen: Option<(Signal, Instant)>,
    /// What it saw last, until there is no movie any more.
    name: Option<Signal>,
    /// Since when only the processor covers that, or the time of the last look while Lumo does.
    covered: Option<Instant>,
    /// When the converter has time to say what it sees. It does so once for each signal.
    ask: Option<Instant>,
}

impl Movie {
    /// Somebody has chosen an input, and its picture can be a movie or not.
    pub fn choose(&mut self, can_come: bool) {
        let has_same_source = can_come && self.keeps_line == Some(true);
        *self = Self {
            keeps_line: self.keeps_line,
            can_come,
            is_expected: self.is_expected,
            has_come: self.has_come && has_same_source,
            ..Self::default()
        };
    }

    /// Whether the chips are in the wrong mode for what comes now.
    pub fn needs_other_mode(&self) -> bool {
        self.keeps_line != Some(self.needs_all_lanes())
    }

    /// Bring them into the right one, for movies only while the processor has no source.
    pub fn change_mode(&mut self, chips: &Chips) {
        let keeps_line = self.needs_all_lanes();
        if self.can_come {
            let purpose = if keeps_line { "movies" } else { "a page alone" };
            note!("the chips get ready for {purpose}");
        }
        self.keeps_line = Some(keeps_line);
        let mode = if keeps_line { SAME_LINE } else { 0 };
        chips.call(chip::CHANGES, &[MAIN.into(), mode]);
        let message = [MAIN, keeps_line.into(), 0, 0, 0];
        chips.tell(converter::CHANGES, &message);
    }

    /// Whether the decoder has a movie or gets one now.
    pub fn expect(&mut self, is_there: bool) {
        self.is_expected = is_there;
        self.name = self.name.filter(|_| is_there);
    }

    /// This stays true during a seek and briefly between two titles.
    pub fn is_expected(&self) -> bool {
        self.can_come && self.is_expected
    }

    /// Whether the processor has had a movie from its present source.
    pub fn is_known(&self) -> bool {
        self.has_come
    }

    /// Whether the line has to be ready for 4K: a movie is on its way, or the processor stays with
    /// what the last one has brought.
    pub fn needs_all_lanes(&self) -> bool {
        self.can_come && (self.is_expected || self.has_come)
    }

    /// What the processor sees of the movie now.
    pub fn signal(&self) -> Option<Signal> {
        self.seen.map(|(signal, _)| signal)
    }

    /// What everybody else hears: the movie, and between movies the page. Some movies need a new start
    /// of the decoder to go on at another place. That is no other picture for anybody.
    pub fn name(&self) -> Signal {
        self.name.unwrap_or(OWN)
    }

    /// Whether the processor shows something: the movie without a cover, or only a page.
    pub fn is_open(&self) -> bool {
        self.covered.is_none()
    }

    /// Look for the movie, often until it is visible. The answer is what the line carries: the
    /// movie or the page alone. While the line is about to change, that is nothing.
    /// `is_shut` says whether Lumo's own cover is closed.
    pub fn look(
        &mut self,
        chips: &Chips,
        answer: &Shared,
        is_shut: bool,
        now: Instant,
    ) -> Result<Seen> {
        let is_steady = |until| self.is_open() && now < until;
        if !self.is_expected {
            (self.seen, self.covered, self.ask) = (None, None, None);
        } else if self.seen.is_none_or(|(_, until)| !is_steady(until)) {
            answer.set(1, 0);
            let asked = Instant::now();
            chips.chip.call(chip::SIGNAL, &[0, answer.address()])?;
            let time = asked.elapsed();
            if time >= HELD && self.is_open() {
                note!("the processor held a question about the movie for {time:?}");
            }
            self.take(Signal::of_movie(answer.read()), now);
            if is_shut {
                self.hide(now);
            } else if self.covered.is_some() {
                let is_covered = is_covered(chips, answer)?;
                self.uncover(is_covered, now);
            }
        }
        Ok(self.on_the_line())
    }

    fn on_the_line(&self) -> Seen {
        match self.signal() {
            Some(signal) => Seen::Picture(signal),
            None if self.is_expected && !self.has_come => Seen::Nothing,
            None => Seen::Picture(OWN),
        }
    }

    fn take(&mut self, signal: Option<Signal>, now: Instant) {
        let before = self.signal();
        let is_other = signal.is_some() && before.is_some() && signal != before;
        let time = if is_other { CHANGING } else { LOOK };
        self.seen = signal.map(|signal| (signal, now + time));
        self.name = match signal {
            // Lumo's own picture, so everybody goes on with the page.
            Some(BLANK) => None,
            _ => signal.or(self.name),
        };
        if let Some(signal) = signal.filter(|_| signal != before) {
            note!("the processor has a movie: {signal}");
            self.has_come = true;
            self.ask = Some(now + BUSY);
            self.covered = Some(now);
        }
    }

    /// Lumo's own cover is closed. What the processor says about its own one counts after that.
    fn hide(&mut self, now: Instant) {
        self.covered = self.covered.map(|_| now);
    }

    fn uncover(&mut self, is_covered: bool, now: Instant) {
        let Some(since) = self.covered else { return };
        let time = now - since;
        if !is_covered || time >= COVERED {
            let doubt = if is_covered { ", or never" } else { "" };
            note!("the movie is visible after {time:?}{doubt}");
            self.covered = None;
        }
    }

    /// Whether it is time to ask the converter once about this movie.
    pub fn is_news(&mut self, now: Instant) -> bool {
        self.ask.take_if(|time| now >= *time).is_some()
    }
}

/// How many pictures per second the converter gets of a movie. The processor sends those of a slow
/// one twice.
pub(super) fn rate_on_the_line(rate: u16) -> u16 {
    if rate <= SLOW { 2 * rate } else { rate }
}

/// Whether the processor covers the picture.
fn is_covered(chips: &Chips, answer: &Shared) -> Result<bool> {
    let words = [ANSWER - 2, ANSWER - 1];
    words.iter().for_each(|word| answer.set(*word, 0));
    let [covered, any] = words.map(|word| answer.address() + 4 * word as u32);
    let question = [MAIN.into(), covered, any];
    chips.chip.call(chip::COVERED, &question)?;
    Ok(answer.get(words[0]) as u8 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: Signal = Signal {
        width: 1280,
        height: 720,
        interlaced: false,
        rate: 30,
        hdr: None,
    };

    /// What is chosen, with the chips in the mode for it.
    fn chosen(mut movie: Movie, can_come: bool) -> Movie {
        movie.choose(can_come);
        tell(&mut movie);
        movie
    }

    fn tell(movie: &mut Movie) {
        movie.keeps_line = Some(movie.needs_all_lanes());
    }

    #[test]
    fn only_a_movie_brings_the_other_mode_and_the_page_after_it_keeps_that() {
        let now = Instant::now();
        assert!(Movie::default().needs_other_mode());
        let mut movie = chosen(Movie::default(), false);
        // A page alone is no reason for a change, and neither is a movie behind a socket.
        movie.choose(true);
        assert!(!movie.needs_other_mode());
        movie.choose(false);
        movie.expect(true);
        assert!(!movie.needs_other_mode());
        movie.choose(true);
        assert!(movie.needs_other_mode());
        tell(&mut movie);
        movie.take(Some(HD), now);
        movie.expect(false);
        movie.take(None, now);
        assert!(!movie.needs_other_mode());
        // Standby leaves the source as it is, and a socket does not.
        movie.choose(true);
        assert!(!movie.needs_other_mode());
        movie.choose(false);
        assert!(movie.needs_other_mode());
        tell(&mut movie);
        movie.choose(true);
        assert!(!movie.needs_other_mode());
    }

    #[test]
    fn the_first_movie_changes_the_line_and_the_next_ones_find_it_ready() {
        let now = Instant::now();
        let mut movie = chosen(Movie::default(), true);
        assert!(!movie.needs_all_lanes());
        assert_eq!(movie.on_the_line(), Seen::Picture(OWN));
        // The decoder has one, but the processor still sends the page alone.
        movie.expect(true);
        assert!(movie.needs_all_lanes());
        assert_eq!(movie.on_the_line(), Seen::Nothing);
        movie.take(Some(HD), now);
        assert_eq!(movie.on_the_line(), Seen::Picture(HD));
        // It ends, and the page stays on the same line, also until the next movie is there.
        movie.expect(false);
        movie.take(None, now);
        assert!(movie.needs_all_lanes());
        assert_eq!(movie.on_the_line(), Seen::Picture(OWN));
        movie.expect(true);
        assert_eq!(movie.on_the_line(), Seen::Picture(OWN));
    }

    #[test]
    fn a_new_start_of_the_decoder_is_no_other_picture_for_anybody() {
        let now = Instant::now();
        let mut movie = chosen(Movie::default(), true);
        movie.expect(true);
        assert_eq!(movie.name(), OWN);
        movie.take(Some(HD), now);
        // The line carries the page until the movie goes on at another place.
        movie.take(None, now);
        assert_eq!(movie.on_the_line(), Seen::Picture(OWN));
        movie.expect(true);
        assert_eq!(movie.name(), HD);
        // Nothing has followed.
        movie.expect(false);
        assert_eq!(movie.name(), OWN);
        movie.expect(true);
        assert_eq!(movie.name(), OWN);
    }

    #[test]
    fn nobody_hears_of_the_black_picture_before_the_first_movie_or_after_the_last_one() {
        let now = Instant::now();
        let mut movie = chosen(Movie::default(), true);
        movie.expect(true);
        movie.take(Some(BLANK), now);
        assert_eq!((movie.name(), movie.signal()), (OWN, Some(BLANK)));
        // The processor can still see it when the first movie is on its way.
        movie.take(None, now);
        assert_eq!(movie.name(), OWN);
        movie.take(Some(HD), now);
        assert_eq!(movie.name(), HD);
        movie.take(None, now);
        movie.take(Some(BLANK), now);
        assert_eq!(movie.name(), OWN);
    }

    #[test]
    fn a_movie_that_never_came_leaves_the_line_to_the_page() {
        let mut movie = chosen(Movie::default(), true);
        movie.expect(true);
        assert!(movie.needs_other_mode());
        tell(&mut movie);
        movie.expect(false);
        assert!(!movie.needs_all_lanes() && movie.needs_other_mode());
        assert_eq!(movie.on_the_line(), Seen::Picture(OWN));
    }

    #[test]
    fn a_movie_counts_as_visible_when_the_processor_says_so_or_never_does() {
        let now = Instant::now();
        let mut movie = Movie::default();
        movie.expect(true);
        movie.take(Some(HD), now);
        assert!(!movie.is_open());
        movie.uncover(true, now + LOOK);
        assert!(!movie.is_open());
        movie.uncover(false, now + LOOK);
        assert!(movie.is_open());
        // The same signal again is nothing new, another size is. The processor is busy with it.
        movie.take(Some(HD), now);
        assert!(movie.is_open());
        assert_eq!(movie.seen, Some((HD, now + LOOK)));
        let full = Signal { height: 1080, ..HD };
        movie.take(Some(full), now);
        assert!(!movie.is_open());
        assert_eq!(movie.seen, Some((full, now + CHANGING)));
        movie.uncover(true, now + COVERED);
        assert!(movie.is_open());
    }

    #[test]
    fn a_movie_waits_for_the_processor_after_the_end_of_our_own_cover() {
        let now = Instant::now();
        let mut movie = Movie::default();
        movie.expect(true);
        movie.take(Some(HD), now);
        // The line needs its time first.
        let open = now + 2 * COVERED;
        movie.hide(open);
        movie.uncover(true, open + LOOK);
        assert!(!movie.is_open());
        movie.uncover(false, open + 2 * LOOK);
        assert!(movie.is_open());
        // The end of our cover says nothing about a movie that is visible.
        movie.hide(open + 3 * LOOK);
        assert!(movie.is_open());
    }

    #[test]
    fn a_slow_movie_crosses_the_line_twice() {
        let rates = [24, 25, 30, 50, 60];
        assert_eq!(rates.map(rate_on_the_line), [48, 50, 60, 50, 60]);
    }

    #[test]
    fn the_converter_is_asked_once_about_each_movie_and_not_at_once() {
        let now = Instant::now();
        let mut movie = Movie::default();
        movie.expect(true);
        assert!(!movie.is_news(now));
        movie.take(Some(HD), now);
        assert!(!movie.is_news(now));
        assert!(movie.is_news(now + BUSY));
        assert!(!movie.is_news(now + BUSY));
    }
}
