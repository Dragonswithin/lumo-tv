// SPDX-License-Identifier: GPL-2.0-or-later
//! Whether enough of a movie has come for its clock to go on.
//!
//! The chip's clock runs by itself, however late the receiver is. The decoder then leaves pictures
//! out. The sound processor is worse: it skips sound that comes after its time, and the room of that
//! in its queue is lost until the sound is closed, see `packets`. So `movie` holds the clock before a
//! track runs dry, and lets it go on when both are well ahead again. A TV or a network that is too
//! slow then costs a moment, and nothing of the movie.
//!
//! Sound has no pauses, even silence is sent. So the clock stops as soon as there is little of it
//! left. Pictures are different: a tab of a browser that somebody mirrors sends none while nothing
//! moves in it. Their absence means nothing, only one that comes too late does.
//!
//! A wait ends because the marks here are below the ones at which the receiver stops sending, see
//! `cast/src/media/lead.rs`. A mirrored tab is never that far ahead, but it goes on sending while the
//! clock stands. A track that is over does not count, so the receiver says when that is so:
//! `Kind::VideoEnd` and `Kind::SoundEnd`. One that just stops coming does not count for long either.
//! Somebody who stops sending below the marks waits for the clock, so it goes on with what there is.
//!
//! After pictures that came too late the TV's decoder has nothing finished either. If the clock went on
//! at once, the sound would run ahead and the decoder would leave out what it finishes too late. So the
//! clock also waits for its first picture, but not for long, see `goes_on_with`.
use lumo_line::cast::media::PICTURE;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The clock stops when less sound than this is left, or when a picture comes that is due sooner, in
/// microseconds. `movie` looks every 30 ms, and a busy TV can make that three times as long.
pub(super) const LOW: i64 = 120_000;
/// It goes on with so much of both. The receiver sends 350 ms of sound and a second of pictures.
const SOUND: i64 = 300_000;
const PICTURES: i64 = 700_000;
/// So many bytes of pictures are enough as well. The receiver stops at the size of the largest one.
const BYTES: usize = PICTURE / 4 * 3;
/// The senders normally stay within a second, up to 60 pictures
/// plus reorder and decoder lead. Keep two seconds and some margin.
/// A smooth film may never ask whether it can resume.
const RECORDS: usize = 128;
/// A track without anything new for so long does not hold up the other one. A busy TV has had gaps
/// of 0.6 s in a movie that went on.
const GONE: Duration = Duration::from_secs(1);
/// The clock waits no longer than this for the decoder once enough has come. After another size on the
/// TV its first picture took 0.45 s. One that says nothing must not stop the movie.
const DECODER: Duration = Duration::from_millis(500);

/// What has come of the sound or of the pictures.
#[derive(Clone, Copy)]
struct Track {
    /// It reaches up to this time of the movie.
    until: i64,
    /// When the last piece came.
    at: Instant,
}

impl Track {
    fn with(before: Option<Self>, until: i64, at: Instant) -> Self {
        let until = before.map_or(until, |track| track.until.max(until));
        Self { until, at }
    }

    fn ahead(&self, position: i64) -> i64 {
        self.until.saturating_sub(position)
    }

    fn is_gone(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.at) >= GONE
    }
}

/// A track that has not begun or is over is `None`.
#[derive(Default)]
pub(super) struct Supply {
    sound: Option<Track>,
    /// Only an explicit SoundEnd permits flushing a compressed decoder.
    /// Remember this across a temporary release of the output hardware.
    sound_ended: bool,
    /// Up to the largest time of a picture so far.
    pictures: Option<Track>,
    /// The time and the bytes of those that the clock has not reached.
    waiting: VecDeque<(i64, usize)>,
    /// Whether a picture came too late since the clock went on.
    is_late: bool,
    /// Since when only the decoder holds up the clock.
    enough: Option<Instant>,
}

impl Supply {
    /// There is sound up to this time.
    pub fn sound(&mut self, until: i64, now: Instant) {
        self.sound = Some(Track::with(self.sound, until, now));
        self.sound_ended = false;
    }

    pub fn end_of_sound(&mut self) {
        self.sound = None;
        self.sound_ended = true;
    }

    /// The current sound must play out before opening another format.
    pub fn changing_sound(&mut self) {
        self.sound = None;
        self.sound_ended = false;
    }

    pub fn sound_ended(&self) -> bool {
        self.sound_ended
    }

    /// Whether more sound is to come, as far as anybody knows.
    pub fn expects_sound(&self) -> bool {
        self.sound.is_some()
    }

    /// One more picture, while the clock is at this position.
    pub fn picture(&mut self, pts: i64, bytes: usize, position: i64, now: Instant) {
        self.pictures = Some(Track::with(self.pictures, pts, now));
        if self.waiting.len() == RECORDS {
            // The clock only moves forward within this movie. Prune in
            // batches and look past early references to older timestamps.
            self.waiting.retain(|&(time, _)| time >= position);
            if self.waiting.len() == RECORDS {
                // Unusual bursts at a held clock. Count the oldest pair
                // together only until the earlier timestamp passes. An
                // underestimate can prolong a wait but never end it early.
                let (time, amount) = self.waiting.pop_front().unwrap();
                let next = &mut self.waiting[0];
                next.0 = next.0.min(time);
                next.1 = next.1.saturating_add(amount).min(BYTES);
            }
        }
        self.waiting.push_back((pts, bytes));
        self.is_late |= pts.saturating_sub(position) < LOW;
    }

    /// The last picture has come, or somebody else shows them.
    pub fn end_of_pictures(&mut self) {
        self.pictures = None;
        self.waiting.clear();
        self.is_late = false;
    }

    /// Whether a picture came too late, as far as anybody has looked since then.
    pub fn is_late(&self) -> bool {
        self.is_late
    }

    /// How many milliseconds of sound and of pictures are ahead of this position.
    pub fn ahead(&self, position: i64) -> [Option<i64>; 2] {
        [self.sound, self.pictures].map(|track| track.map(|track| track.ahead(position) / 1000))
    }

    fn has_pictures(&mut self, position: i64) -> bool {
        self.waiting.retain(|&(pts, _)| pts >= position);
        let bytes: usize = self.waiting.iter().map(|&(_, bytes)| bytes).sum();
        let is_ahead = |track: Track| track.ahead(position) >= PICTURES;
        self.pictures.is_none_or(is_ahead) || bytes >= BYTES
    }

    /// Whether the clock has to stop at this position.
    pub fn is_short(&mut self, position: i64) -> bool {
        // They can also have waited for us, all of them together.
        self.is_late = self.is_late && !self.has_pictures(position);
        self.is_late || self.sound.is_some_and(|sound| sound.ahead(position) < LOW)
    }

    /// Whether enough has come for the clock to go on from this position.
    fn has_enough(&mut self, position: i64, now: Instant) -> bool {
        let is_gone = |track: Option<Track>| track.is_some_and(|track| track.is_gone(now));
        let is_ahead = |sound: Track| sound.ahead(position) >= SOUND;
        let has_sound = self.sound.is_none_or(is_ahead);
        match (has_sound, self.has_pictures(position)) {
            (true, true) => true,
            (true, false) => is_gone(self.pictures),
            (false, true) => is_gone(self.sound),
            // Either nothing comes at all, or the sender waits for the clock. That can only be so
            // while something of both is left.
            (false, false) => [self.sound, self.pictures]
                .iter()
                .flatten()
                .all(|track| track.is_gone(now) && track.ahead(position) >= LOW),
        }
    }

    /// Whether the clock goes on from this position now. What was late before counts no longer.
    pub fn goes_on(&mut self, position: i64, now: Instant) -> bool {
        let goes_on = self.has_enough(position, now);
        if goes_on {
            self.is_late = false;
            self.enough = None;
            self.sound = self.sound.filter(|sound| sound.ahead(position) >= LOW);
        }
        goes_on
    }

    /// The same after a wait. If it was for late pictures, the decoder must also have one of them for
    /// the display. Only then does anybody ask it.
    pub fn goes_on_with(
        &mut self,
        position: i64,
        now: Instant,
        is_finished: impl FnOnce() -> bool,
    ) -> bool {
        if self.is_late && self.has_enough(position, now) {
            let since = *self.enough.get_or_insert(now);
            if now.saturating_duration_since(since) < DECODER && !is_finished() {
                return false;
            }
        }
        self.goes_on(position, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the receiver sends ahead, see `lead::AHEAD` and `lead::AHEAD_OUTSIDE` there.
    const RECEIVER: [i64; 2] = [350_000, 1_000_000];

    /// A movie that has just begun or goes on, with a receiver that is fast enough.
    fn full(position: i64, now: Instant) -> Supply {
        let mut supply = Supply::default();
        supply.sound(position + RECEIVER[0], now);
        for i in 0..=60 {
            supply.picture(position + i * RECEIVER[1] / 60, 60_000, position, now);
        }
        assert!(supply.goes_on(position, now), "a movie begins like that");
        supply
    }

    #[test]
    fn the_last_aac_frame_needs_an_explicit_end() {
        let now = Instant::now();
        let mut supply = Supply::default();
        assert!(!supply.sound_ended());
        supply.sound(40_000, now);
        // A gap can release the clock without a SoundEnd.
        assert!(supply.goes_on(40_000, now + GONE));
        assert!(!supply.expects_sound() && !supply.sound_ended());
        supply.sound(80_000, now);
        supply.changing_sound();
        assert!(!supply.expects_sound() && !supply.sound_ended());
        supply.sound(120_000, now);
        supply.end_of_sound();
        // The final signal releases the clock even with a full sound queue.
        assert!(supply.goes_on(120_000, now));
        assert!(!supply.expects_sound() && supply.sound_ended());
        supply.sound(160_000, now);
        assert!(supply.expects_sound() && !supply.sound_ended());
    }

    #[test]
    fn a_movie_waits_before_its_sound_runs_dry_and_until_it_has_a_lead_again() {
        let now = Instant::now();
        let mut supply = full(5_000_000, now);
        assert!(!supply.is_short(5_000_000) && supply.goes_on(5_000_000, now));
        let last = 5_350_000 - LOW;
        assert!(!supply.is_short(last) && supply.is_short(last + 1));
        // Another small piece does not end the wait, or the next one would follow at once.
        supply.sound(5_400_000, now);
        assert!(!supply.goes_on(last + 1, now));
        supply.sound(last + 1 + SOUND, now);
        assert!(supply.goes_on(last + 1, now));
    }

    #[test]
    fn a_picture_that_comes_too_late_stops_the_clock_and_a_missing_one_does_not() {
        let now = Instant::now();
        let mut supply = full(0, now);
        supply.end_of_sound();
        // Nothing moves in a mirrored tab. The next picture is as early as the ones before.
        assert!(!supply.is_short(20_000_000));
        supply.picture(20_000_000 + LOW, 9, 20_000_000, now);
        assert!(!supply.is_short(20_000_000));
        // A film comes slower than it plays.
        supply.picture(20_100_000 + LOW - 1, 9, 20_100_000, now);
        assert!(supply.is_short(20_100_000) && !supply.goes_on(20_100_000, now));
        supply.picture(20_100_000 + PICTURES, 9, 20_100_000, now);
        assert!(supply.goes_on(20_100_000, now));
        // What was late before the wait does not count after it.
        assert!(!supply.is_short(20_700_000));
    }

    #[test]
    fn after_late_pictures_the_clock_waits_for_the_decoder_but_not_for_long() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        // The first piece of a film ended here, and the next one came after the clock had stopped.
        let position = 1_930_000;
        let stopped = || {
            let mut supply = full(position - 300_000, now);
            assert!(supply.is_short(position) && !supply.is_late());
            supply.picture(position + 46_000, 9, position, now);
            assert!(supply.is_late());
            // Nobody asks the decoder before enough has come.
            assert!(!supply.goes_on_with(position, now, || unreachable!()));
            supply.sound(position + SOUND, now);
            supply.picture(position + PICTURES, 9, position, now);
            supply
        };
        let mut supply = stopped();
        assert!(!supply.goes_on_with(position, now, || false));
        assert!(!supply.goes_on_with(position, now + ms(90), || false));
        assert!(supply.goes_on_with(position, now + ms(120), || true));
        assert!(!supply.is_late() && !supply.is_short(position));
        // A decoder that never has one, and then the same again: the next wait has its own time.
        let mut supply = stopped();
        for begin in [now, now + ms(9000)] {
            assert!(!supply.goes_on_with(position, begin, || false));
            let end = begin + DECODER;
            assert!(!supply.goes_on_with(position, end - ms(1), || false));
            assert!(supply.goes_on_with(position, end, || false));
            supply.picture(position, 9, position, begin);
        }
        // The last picture has come.
        let mut supply = stopped();
        assert!(!supply.goes_on_with(position, now, || false));
        supply.end_of_pictures();
        assert!(supply.goes_on_with(position, now, || unreachable!()));
        // Only the sound was late.
        let mut supply = full(position, now);
        assert!(supply.goes_on_with(position, now, || unreachable!()));
    }

    #[test]
    fn pictures_that_waited_for_this_program_are_not_late() {
        let now = Instant::now();
        let mut supply = full(0, now);
        // It did something else for a second, and now reads all of them at once.
        for i in 60..=120 {
            supply.picture(i * 16_667, 9, 1_000_000, now);
        }
        supply.sound(2_000_000, now);
        assert!(!supply.is_short(1_000_000));
        assert!(!supply.is_short(1_900_000 - LOW));
    }

    #[test]
    fn a_track_that_just_stops_holds_the_other_one_up_for_a_moment_only() {
        let now = Instant::now();
        let later = now + GONE;
        // The sound, without its end.
        let mut supply = full(0, now);
        supply.picture(1_300_000, 9, 300_000, later);
        assert!(supply.is_short(300_000));
        assert!(!supply.goes_on(300_000, later - Duration::from_millis(1)));
        assert!(supply.goes_on(300_000, later) && !supply.is_short(900_000));
        // It counts again as soon as it comes again.
        supply.sound(1_000_000, later);
        assert!(supply.is_short(900_000));
        // The pictures: one was late, and then the page stood still.
        let mut supply = full(0, now);
        supply.picture(1_050_000, 9, 1_000_000, now);
        supply.sound(1_350_000, later);
        assert!(supply.is_short(1_000_000) && !supply.goes_on(1_000_000, now));
        assert!(supply.goes_on(1_000_000, later) && !supply.is_short(1_200_000));
        // Without anything new of both, a clock that goes on would only lose what comes next.
        let mut supply = full(0, now);
        assert!(supply.is_short(900_000) && !supply.goes_on(900_000, later + GONE));
    }

    #[test]
    fn a_sender_that_never_gets_far_ahead_and_the_clock_do_not_wait_for_each_other() {
        let mut now = Instant::now();
        let mut supply = Supply::default();
        let send = |supply: &mut Supply, position: i64, now: Instant| {
            supply.sound(position + 200_000, now);
            supply.picture(position + 400_000, 9, position, now);
        };
        send(&mut supply, 0, now);
        assert!(!supply.goes_on(0, now) && supply.goes_on(0, now + GONE));
        // Then it costs nothing more, as long as they come.
        now += GONE;
        for i in 1..=100 {
            let position = i * 20_000;
            now += Duration::from_millis(20);
            send(&mut supply, position, now);
            assert!(!supply.is_short(position + 79_999), "{position}");
        }
        // They stop. The clock takes what is left up to the last mark, and no more than that.
        now += GONE;
        assert!(supply.is_short(2_080_001) && !supply.goes_on(2_080_001, now));
        supply.sound(2_200_001, now);
        assert!(!supply.goes_on(2_080_001, now) && supply.goes_on(2_080_001, now + GONE));
        assert!(supply.is_short(2_080_002) && supply.expects_sound());
    }

    #[test]
    fn a_track_that_is_over_or_has_not_begun_holds_nothing_up() {
        let now = Instant::now();
        let mut supply = Supply::default();
        assert!(!supply.is_short(0) && supply.goes_on(0, now));
        assert_eq!(supply.ahead(0), [None; 2]);
        assert!(!supply.expects_sound());
        supply = full(0, now);
        assert_eq!(supply.ahead(50_000), [Some(300), Some(950)]);
        assert!(supply.expects_sound());
        supply.end_of_sound();
        assert!(!supply.expects_sound());
        assert!(!supply.is_short(900_000) && !supply.goes_on(900_000, now));
        supply.end_of_pictures();
        assert!(!supply.is_short(2_000_000) && supply.goes_on(2_000_000, now));
    }

    #[test]
    fn an_on_time_film_keeps_no_history_of_whole_hours() {
        let mut supply = Supply::default();
        let now = Instant::now();
        for i in 0..432_000_i64 {
            let position = i * 1_000_000 / 60;
            supply.picture(position + 500_000, 1000, position, now);
            assert!(!supply.is_short(position));
            assert!(supply.waiting.len() <= RECORDS);
        }
        let end = 7_200_000_000;
        supply.picture(end + 1000, 1000, end, now);
        assert!(supply.is_short(end));
        // Half a second of future pictures and the one late arrival.
        assert_eq!(supply.waiting.len(), 31);
        assert!(!supply.goes_on(end, now));
        supply.picture(end + PICTURES, 1000, end, now);
        assert!(supply.goes_on(end, now));
    }

    #[test]
    fn a_future_picture_does_not_keep_expired_bytes_in_the_count() {
        let mut supply = Supply::default();
        let now = Instant::now();
        let position = 500_000;
        supply.picture(position + 1, BYTES - 2, 0, now);
        for _ in 1..RECORDS {
            supply.picture(position - 1, BYTES, 0, now);
        }
        supply.picture(position, 1, position, now);
        assert_eq!(supply.waiting.len(), 2);
        assert!(!supply.goes_on(position, now));
        supply.picture(position + 2, 1, position, now);
        assert!(supply.goes_on(position, now));
        assert!(!supply.goes_on(position + 1, now));
    }

    #[test]
    fn a_held_clock_cannot_grow_the_picture_history_forever() {
        let mut supply = Supply::default();
        let now = Instant::now();
        for i in 0..(RECORDS * 16) {
            supply.picture((i % 2) as i64, PICTURE, 0, now);
            assert!(supply.waiting.len() <= RECORDS);
        }
        assert!(supply.goes_on(0, now));
        assert!(!supply.goes_on(2, now));
        supply.end_of_pictures();
        assert!(supply.goes_on(2, now));
    }

    #[test]
    fn large_pictures_count_by_their_bytes() {
        let now = Instant::now();
        let mut supply = Supply::default();
        for i in 0..12 {
            supply.picture(i * 16_667, BYTES / 10, 0, now);
        }
        // A fifth of a second, but the receiver sends no more than that.
        assert!(supply.goes_on(0, now) && supply.goes_on(33_334, now));
        // What the clock has passed does not count any more.
        assert!(!supply.goes_on(50_001, now));
    }
}
