// SPDX-License-Identifier: GPL-2.0-or-later
//! From the start of the TV's decoder to a movie that can play.
//!
//! The clock stands still while the decoder works on the first picture. After a seek this needs all
//! the pictures from the last key picture on. They are older than the place that was asked for, and
//! the decoder throws them away. Then the clock runs until the first picture has left for the
//! display, a few hundredths of a second. The display finds out about a new movie from it. It keeps
//! that covered until its own line is steady, half a second or more, and says when it is visible,
//! see `picture::Picture::shows_movie`. Until then, the clock waits at the start again. Sound and
//! picture begin together, and no picture is lost.
//!
//! The decoder has a black screen of its own over the first five pictures of a movie, unless the
//! clock has another speed than the usual one. While the clock waits, nobody notices the speed.
//! So it changes for that time, but not before the first picture is there to be seen.
//!
//! After a visit to another input only the wait for the display is left. After a seek there is no
//! cover and no black screen: the old picture stays until the first new one takes its place, and
//! the movie begins with that.
//!
//! In a film nobody misses the first picture, but in a slide show it can stand for many seconds, and
//! the next one is no help. So two things matter behind a seek or another movie. The clock waits
//! until the display has looked at the first picture, see `LOOK`. And the decoder's record can be
//! silent about that picture until the next one comes: if it has another size than the one before, or
//! if it goes to the screen at that first look, as with 24 per second. So the display's word counts.
use super::Turn;
use super::clock::Clock;
use super::video::Video;
use crate::note;
use std::io::Result;
use std::time::{Duration, Instant};

/// How long the decoder may work on one picture when it has all that it needs, and how long the
/// first one may take to leave when its time has come.
const PATIENCE: Duration = Duration::from_secs(2);
/// A picture takes 12 ms, and up to 40 with 4K. A decoder that is silent for so long has no room for
/// another one, whatever the count of the old pictures says. A film whose pictures come in two
/// halves counts them in another way.
const FULL: Duration = Duration::from_millis(250);
/// Behind another movie, the display throws the first picture away if it is due within 30 ms when
/// the display looks at it. It looks once in every period of its output, and the slowest output has
/// 24 of them per second. The picture is due only 32 ms after the start. So the clock stands for so
/// long after that picture has come out of the decoder.
const LOOK: Duration = Duration::from_millis(42);
/// The movie begins after so long even if the display does not say that it shows it. The first
/// one after Chromecast was chosen can wait two seconds and more for the line to the panel.
const DISPLAY: Duration = Duration::from_secs(5);
/// The decoder looks at the speed whenever its output takes a picture, at least 24 times per
/// second. Twice as long as two of them.
const LIFT: Duration = Duration::from_millis(170);

/// What the movie knows about its beginning.
pub(super) struct Beginning {
    /// What the clock shows there, in milliseconds.
    pub at: u32,
    /// When the first picture is due that somebody may see. After a jump this can be later, see
    /// `backlog`.
    pub first: u32,
    /// How many pictures went into the decoder up to the last one before that time.
    pub old: u32,
    /// No other ones will come, so there is nothing to see.
    pub is_empty: bool,
    /// Whether the display shows the movie.
    pub is_visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Decoding,
    Showing,
    Settling,
    Ready,
}

/// What the decoder and the display say now.
#[derive(Clone, Copy, Debug, Default)]
struct Look {
    /// The decoder has enough of the movie to give a picture.
    has_enough: bool,
    /// How many pictures it has decoded.
    decoded: u32,
    /// All that came before the first picture that somebody may see are among them.
    is_past_old: bool,
    /// A picture waits for its time.
    is_waiting: bool,
    /// The first one that somebody may see has left for the display.
    is_out: bool,
    /// There is none.
    is_empty: bool,
    /// The display shows it.
    is_visible: bool,
}

/// What to do after that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Wait,
    /// Let the clock run, so that the first picture gets its turn.
    Run,
    /// Back to the start, and take the black screen away.
    Hold,
    /// Back to the start, and that is all.
    Return,
    /// The clock has its usual speed again and waits at the start.
    Begin,
    /// The decoder has no picture.
    GiveUp,
}

/// How far a movie is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Progress {
    Opening,
    Ready,
    /// No picture comes out of the decoder. It has decoded so many.
    Nothing(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Opening {
    step: Step,
    since: Instant,
    decoded: u32,
    /// The display has another movie from this decoder, so it looks at the first picture, see `LOOK`.
    is_behind: bool,
    /// Since when a picture has been there for that.
    there: Option<Instant>,
    /// Nothing covers the first picture, see `Video::goes_on`.
    goes_on: bool,
}

impl Opening {
    /// The decoder has just started with a new movie.
    pub fn new(now: Instant) -> Self {
        Self {
            step: Step::Decoding,
            since: now,
            decoded: 0,
            is_behind: false,
            there: None,
            goes_on: false,
        }
    }

    /// The decoder goes on with this movie after another one, or at another place after a seek.
    pub fn behind(now: Instant, goes_on: bool) -> Self {
        Self {
            is_behind: true,
            goes_on,
            ..Self::new(now)
        }
    }

    /// The movie is back from a visit to another input, with its picture still in the decoder.
    pub fn again(now: Instant) -> Self {
        Self {
            step: Step::Settling,
            ..Self::new(now)
        }
    }

    /// Whether the first picture that somebody may see is still on its way out of the decoder.
    pub fn waits_for_picture(&self) -> bool {
        matches!(self.step, Step::Decoding | Step::Showing)
    }

    /// Only Run starts the clock, and the next transition holds it again.
    pub fn runs_clock(&self) -> bool {
        self.step == Step::Showing
    }

    fn go_to(&mut self, step: Step, now: Instant) {
        self.step = step;
        self.since = now;
    }

    fn decide(&mut self, look: Look, now: Instant) -> Next {
        let is_at_work = std::mem::replace(&mut self.decoded, look.decoded) != look.decoded;
        if is_at_work && self.waits_for_picture() {
            self.since = now;
        }
        let wait = now.saturating_duration_since(self.since);
        let is_there = look.is_waiting && (look.is_past_old || wait >= FULL);
        // Old pictures that the display throws away begin this again.
        self.there = is_there.then(|| self.there.unwrap_or(now));
        let looks = if self.is_behind { LOOK } else { Duration::ZERO };
        let may_run = (self.there).is_some_and(|at| now.saturating_duration_since(at) >= looks);
        // The record can be silent about the first picture, but then the display shows it.
        let is_shown = self.step == Step::Showing && wait >= FULL && look.is_visible;
        match self.step {
            Step::Decoding | Step::Showing if look.is_out || is_shown => {
                if self.goes_on && look.is_visible {
                    self.go_to(Step::Ready, now);
                    return Next::Return;
                }
                self.go_to(Step::Settling, now);
                Next::Hold
            }
            Step::Decoding if look.is_empty => {
                self.go_to(Step::Ready, now);
                Next::Begin
            }
            Step::Decoding if may_run => {
                self.go_to(Step::Showing, now);
                Next::Run
            }
            Step::Decoding if is_there => Next::Wait,
            // A sender that is slow at the start does not count.
            Step::Decoding if !look.has_enough => {
                self.since = now;
                Next::Wait
            }
            Step::Decoding | Step::Showing if wait > PATIENCE => Next::GiveUp,
            Step::Settling if wait >= LIFT && look.is_visible || wait >= DISPLAY => {
                self.go_to(Step::Ready, now);
                Next::Begin
            }
            _ => Next::Wait,
        }
    }

    /// Look at the decoder again.
    pub fn follow(
        &mut self,
        video: &Video,
        clock: &mut Clock,
        beginning: Beginning,
        now: Instant,
        turn: Turn,
    ) -> Result<Progress> {
        let status = video.status()?;
        let last = status.last();
        let look = Look {
            has_enough: video.has_enough(),
            decoded: status.decoded(),
            is_past_old: video.is_past(beginning.old),
            is_waiting: status.waiting() != 0,
            // Some codes also show the old ones, as fast as they come.
            is_out: last.is_some_and(|time| time >= u64::from(beginning.at)),
            is_empty: beginning.is_empty,
            is_visible: beginning.is_visible,
        };
        let (since, was) = (self.since, self.step);
        match self.decide(look, now) {
            Next::Wait => {}
            Next::Run => {
                if beginning.first != beginning.at {
                    clock.set(beginning.first, turn)?;
                }
                clock.run(turn)?;
            }
            Next::Hold => {
                clock.hold(turn)?;
                clock.set(beginning.at, turn)?;
                clock.lift(true, turn)?;
            }
            Next::Return => {
                clock.hold(turn)?;
                clock.set(beginning.at, turn)?;
            }
            Next::Begin => clock.lift(false, turn)?,
            Next::GiveUp => return Ok(Progress::Nothing(look.decoded)),
        }
        if self.step != Step::Ready {
            return Ok(Progress::Opening);
        }
        if was != Step::Ready {
            let wait = now.saturating_duration_since(since);
            let seen = look.is_visible;
            if self.is_behind
                && let Some(ms) = last.and_then(|t| t.checked_sub(beginning.at.into()))
            {
                note!(
                    "media: on the display: {seen}, {wait:?} after the decoder, handoff at +{ms} ms"
                );
            } else {
                note!("media: on the display: {seen}, {wait:?} after the decoder");
            }
        }
        Ok(Progress::Ready)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);
    const BUSY: Look = Look {
        has_enough: true,
        decoded: 0,
        is_past_old: false,
        is_waiting: false,
        is_out: false,
        is_empty: false,
        is_visible: false,
    };

    #[test]
    fn the_first_picture_is_on_the_screen_before_the_movie_begins() {
        let now = Instant::now();
        let mut opening = Opening::new(now);
        assert_eq!(opening.decide(BUSY, now), Next::Wait);
        let waiting = Look {
            decoded: 1,
            is_past_old: true,
            is_waiting: true,
            ..BUSY
        };
        assert_eq!(opening.decide(waiting, now), Next::Run);
        assert_eq!(opening.decide(waiting, now), Next::Wait);
        let out = Look {
            is_out: true,
            ..BUSY
        };
        assert_eq!(opening.decide(out, now), Next::Hold);
        // The display covers it, for longer than the black screen of the decoder.
        assert_eq!(opening.decide(out, now + LIFT), Next::Wait);
        let visible = Look {
            is_visible: true,
            ..out
        };
        assert_eq!(opening.decide(visible, now + LIFT), Next::Begin);
        assert_eq!(opening.step, Step::Ready);
        // While the movie is paused, this goes on and says nothing new.
        assert_eq!(opening.decide(visible, now + DISPLAY), Next::Wait);
    }

    #[test]
    fn a_picture_that_comes_out_by_itself_needs_no_clock() {
        let now = Instant::now();
        let mut opening = Opening::new(now);
        let visible = Look {
            is_out: true,
            is_visible: true,
            ..BUSY
        };
        assert_eq!(opening.decide(visible, now), Next::Hold);
        // The black screen needs its time even if the display has no cover.
        assert_eq!(opening.decide(visible, now + LIFT - MS), Next::Wait);
        assert_eq!(opening.decide(visible, now + LIFT), Next::Begin);
    }

    #[test]
    fn after_a_seek_the_movie_begins_with_its_first_picture() {
        let now = Instant::now();
        let out = Look {
            is_out: true,
            is_visible: true,
            ..BUSY
        };
        let mut opening = Opening::behind(now, true);
        assert_eq!(opening.decide(BUSY, now), Next::Wait);
        assert_eq!(opening.decide(out, now), Next::Return);
        assert_eq!(opening.step, Step::Ready);
        // The display can have something to do nevertheless.
        let covered = Look {
            is_visible: false,
            ..out
        };
        let mut opening = Opening::behind(now, true);
        assert_eq!(opening.decide(covered, now), Next::Hold);
        assert_eq!(opening.decide(covered, now + LIFT), Next::Wait);
        assert_eq!(opening.decide(out, now + LIFT), Next::Begin);
    }

    #[test]
    fn behind_another_movie_the_display_looks_at_the_first_picture_before_the_clock_runs() {
        let now = Instant::now();
        let first = Look {
            decoded: 1,
            is_past_old: true,
            is_waiting: true,
            ..BUSY
        };
        let mut opening = Opening::behind(now, false);
        assert_eq!(opening.decide(first, now), Next::Wait);
        // The decoder goes on in the meantime, and that changes nothing.
        let more = Look {
            decoded: 3,
            ..first
        };
        assert_eq!(opening.decide(more, now + LOOK - MS), Next::Wait);
        assert_eq!(opening.decide(more, now + LOOK), Next::Run);
        // An old one is gone after such a look, and the first one comes after it.
        let gone = Look {
            is_waiting: false,
            ..first
        };
        let mut opening = Opening::behind(now, true);
        assert_eq!(opening.decide(first, now), Next::Wait);
        assert_eq!(opening.decide(gone, now + 20 * MS), Next::Wait);
        assert_eq!(opening.decide(first, now + 30 * MS), Next::Wait);
        assert_eq!(opening.decide(first, now + LOOK), Next::Wait);
        assert_eq!(opening.decide(first, now + 30 * MS + LOOK), Next::Run);
    }

    #[test]
    fn a_first_picture_that_the_record_does_not_mention_is_out_when_the_display_shows_it() {
        let now = Instant::now();
        let waiting = Look {
            decoded: 14,
            is_past_old: true,
            is_waiting: true,
            ..BUSY
        };
        let shown = Look {
            is_visible: true,
            ..waiting
        };
        let mut opening = Opening::behind(now, false);
        assert_eq!(opening.decide(waiting, now), Next::Wait);
        let ran = now + LOOK;
        assert_eq!(opening.decide(waiting, ran), Next::Run);
        // The display may still mean the movie before this one.
        assert_eq!(opening.decide(shown, ran + FULL - MS), Next::Wait);
        assert_eq!(opening.decide(shown, ran + FULL), Next::Hold);
        assert_eq!(opening.decide(shown, ran + FULL + LIFT), Next::Begin);
        // Without a word from either of them there is no picture.
        let mut opening = Opening::behind(now, false);
        assert_eq!(opening.decide(waiting, now), Next::Wait);
        assert_eq!(opening.decide(waiting, ran), Next::Run);
        assert_eq!(opening.decide(waiting, ran + PATIENCE), Next::Wait);
        assert_eq!(opening.decide(waiting, ran + PATIENCE + MS), Next::GiveUp);
    }

    #[test]
    fn a_display_that_says_nothing_only_delays_the_movie() {
        let now = Instant::now();
        let mut opening = Opening::again(now);
        assert_eq!(opening.decide(BUSY, now + DISPLAY - MS), Next::Wait);
        assert_eq!(opening.decide(BUSY, now + DISPLAY), Next::Begin);
    }

    #[test]
    fn only_the_running_part_of_a_paused_seek_needs_short_waits() {
        let now = Instant::now();
        let mut opening = Opening::behind(now, true);
        let waiting = Look {
            decoded: 2,
            is_waiting: true,
            is_past_old: true,
            is_visible: true,
            ..Look::default()
        };
        assert_eq!(opening.decide(waiting, now), Next::Wait);
        assert!(!opening.runs_clock());
        let ran = now + LOOK;
        assert_eq!(opening.decide(waiting, ran), Next::Run);
        assert!(opening.runs_clock());
        assert_eq!(
            opening.decide(waiting, ran + super::super::PLAYING),
            Next::Wait
        );
        assert!(opening.runs_clock());
        let out = Look {
            is_out: true,
            ..waiting
        };
        assert_eq!(
            opening.decide(out, ran + 2 * super::super::PLAYING),
            Next::Return
        );
        assert!(!opening.runs_clock());
        assert_eq!(opening.decide(out, ran + super::super::HELD), Next::Wait);
        assert!(!opening.runs_clock());
    }

    #[test]
    fn a_seek_waits_for_all_pictures_from_the_last_key_picture_on() {
        let mut now = Instant::now();
        let mut opening = Opening::new(now);
        // Ten seconds of old ones. Some of them wait to be thrown away.
        for decoded in 1..=600 {
            now += 16 * MS;
            let old = Look {
                decoded,
                is_waiting: true,
                ..BUSY
            };
            assert_eq!(opening.decide(old, now), Next::Wait);
        }
        let last = Look {
            decoded: 601,
            is_past_old: true,
            ..BUSY
        };
        assert_eq!(opening.decide(last, now + PATIENCE), Next::Wait);
        let first = Look {
            is_waiting: true,
            ..last
        };
        assert_eq!(opening.decide(first, now + PATIENCE), Next::Run);
    }

    #[test]
    fn a_seek_behind_the_last_picture_has_nothing_to_wait_for() {
        let now = Instant::now();
        let mut opening = Opening::new(now);
        let nothing = Look {
            is_empty: true,
            ..BUSY
        };
        assert_eq!(opening.decide(nothing, now), Next::Begin);
        assert_eq!(opening.step, Step::Ready);
    }

    #[test]
    fn a_decoder_without_room_for_another_old_picture_needs_the_clock() {
        let now = Instant::now();
        let mut opening = Opening::new(now);
        let stuck = Look {
            decoded: 14,
            is_waiting: true,
            ..BUSY
        };
        assert_eq!(opening.decide(stuck, now), Next::Wait);
        assert_eq!(opening.decide(stuck, now + FULL - MS), Next::Wait);
        assert_eq!(opening.decide(stuck, now + FULL), Next::Run);
    }

    #[test]
    fn only_a_decoder_with_enough_to_do_can_be_too_late() {
        let now = Instant::now();
        let mut opening = Opening::new(now);
        let later = now + 5 * PATIENCE;
        assert_eq!(opening.decide(Look::default(), later), Next::Wait);
        assert_eq!(opening.decide(BUSY, later + PATIENCE), Next::Wait);
        let end = later + PATIENCE + MS;
        assert_eq!(opening.decide(BUSY, end), Next::GiveUp);
    }
}
