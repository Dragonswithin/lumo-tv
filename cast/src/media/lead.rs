// SPDX-License-Identifier: GPL-2.0-or-later
//! How far the sound and the pictures may be ahead of the clock.
//!
//! `session` asks this after each packet. The receiver gets the next one only when there is room for
//! it. Of the pictures the player's FFmpeg needs little, and the TV's own decoder can take a second.
//! For large ones their bytes count instead of their time.
//!
//! The base stops the clock before the sound runs dry, see `base/src/media/supply.rs`. It cannot go by
//! the pictures, because a mirrored tab sends none while nothing moves in it. So the sound has to end
//! before the pictures do, however far ahead both are. Otherwise the clock would run on without them,
//! and the decoder would leave out those that come after that.
use lumo_line::cast::media::PICTURE;
use std::collections::VecDeque;

/// Keep enough ahead to cover brief interruptions. Throttle each track separately. Plain samples have
/// the volume in them. A change of it is only heard after all that were ahead, so there should not be
/// more of them.
const AHEAD: i64 = 350_000;
/// The sound next to pictures larger than 1080p. It has to wait for megabytes of them on its way to
/// the chips. On a busy TV that has taken 0.4 s, and 0.6 s at times.
///
/// The base keeps one second of sound for the way back from another input, and the largest packet can
/// add a quarter of that.
const SOUND_OF_4K: i64 = 700_000;
/// A little more before the clock has moved for the first time.
const AHEAD_AT_FIRST: i64 = AHEAD + 200_000;
/// One output, two reordered pictures and three decoder threads.
pub(super) const REFERENCES: usize = 6;

/// The TV's own decoder has room for much more. Compressed pictures that wait there cover even a
/// receiver that is busy with its page for a moment.
const AHEAD_OUTSIDE: i64 = 1_000_000;
/// So much earlier than the pictures their sound ends. The latest picture is not the last one to come:
/// the four between it and the one before can follow it. With 24 per second that is a fifth of a second.
const BEFORE_PICTURES: i64 = 200_000;
/// The TV's decoder can want all 16 pictures of the largest store before it gives the first one,
/// and it finishes a picture only when another one follows.
const REFERENCES_OUTSIDE: usize = 18;

/// So many bytes are enough as well, however short their pictures last. A film in 4K with 50 Mbit/s
/// needs a second for them, one with 100 Mbit/s half of that.
///
/// The decoder's queue holds two of the largest pictures, and one can always follow. It must
/// never be full while the movie is paused: nothing would leave it then, and the base gives a movie up
/// when a picture finds no room for two seconds. The same bytes can wait for another input in the
/// memory of the base, and that has to stay small, too.
const BYTES_OUTSIDE: usize = PICTURE;
/// So many pictures the decoder gets in any case. Only 4K has such large ones. A store has at most 6
/// of them, or 8 without black bars (H.265, A.4.2, up to level 5.1). One more is in work, and one
/// has to follow.
const REFERENCES_OF_4K: usize = 10;

/// A second with 60 pictures, and some that come early because others need them.
const KNOWN: usize = 72;

/// How far the sound may be ahead next to pictures of this size, if there are any.
pub(super) fn of_sound(size: Option<[u16; 2]>) -> i64 {
    let is_large = |[width, height]: [u16; 2]| u32::from(width) * u32::from(height) > 1920 * 1088;
    if size.is_some_and(is_large) {
        SOUND_OF_4K
    } else {
        AHEAD
    }
}

/// The same for frames of compressed sound. They are small, and the base changes the volume of all that
/// wait there at once. So they may be as far ahead as the pictures, of which the latest one is so far
/// ahead now. Nothing if there are none to wait for.
pub(super) fn of_frames(size: Option<[u16; 2]>, pictures: Option<i64>) -> i64 {
    let most = pictures.map_or(AHEAD_OUTSIDE, |ahead| ahead.saturating_sub(BEFORE_PICTURES));
    most.clamp(of_sound(size), AHEAD_OUTSIDE)
}

/// The time and the bytes of the latest pictures, the last one at the end.
#[derive(Default)]
pub(super) struct Sent(VecDeque<(i64, usize)>);

impl Sent {
    pub fn note(&mut self, pts: i64, bytes: usize) {
        if self.0.len() == KNOWN {
            self.0.pop_front();
        }
        self.0.push_back((pts, bytes));
    }

    /// The times of the pictures so far, the last one first.
    pub fn times(&self) -> impl Iterator<Item = i64> {
        self.0.iter().rev().map(|&(pts, _)| pts)
    }

    /// How long a picture stays on the screen. They come out of order, and at the start of a stream
    /// some between them are still missing, so the middle one of all steps counts.
    pub fn step(&self) -> Option<i64> {
        let mut times: Vec<_> = self.times().collect();
        times.sort_unstable();
        let mut steps: Vec<_> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
        steps.sort_unstable();
        steps.get(steps.len() / 2).copied()
    }

    /// Whether none of so many pictures was due before the clock, in whatever order they came.
    fn are_ahead(&self, pictures: usize, clock: i64) -> bool {
        self.0.len() >= pictures && self.times().take(pictures).all(|pts| pts >= clock)
    }

    fn bytes_ahead(&self, clock: i64) -> usize {
        let ahead = self.0.iter().filter(|&&(pts, _)| pts >= clock);
        ahead.map(|&(_, bytes)| bytes).sum()
    }

    /// With a slow slide show a time limit alone can stall the decoder
    /// before it has the references for the current picture. Keep feeding
    /// it until enough recent timestamps are at or beyond the clock, even if
    /// they arrived out of order. Socket backpressure always takes priority.
    pub fn is_enough(&self, until: i64, clock: i64, is_first: bool) -> bool {
        let limit = if is_first { AHEAD_AT_FIRST } else { AHEAD };
        until.saturating_sub(clock) >= limit && self.are_ahead(REFERENCES, clock)
    }

    /// The same for the TV's own decoder.
    pub fn is_enough_outside(&self, until: i64, clock: i64) -> bool {
        let in_time = until.saturating_sub(clock) >= AHEAD_OUTSIDE;
        in_time && self.are_ahead(REFERENCES_OUTSIDE, clock)
            || self.bytes_ahead(clock) >= BYTES_OUTSIDE && self.are_ahead(REFERENCES_OF_4K, clock)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::cast::media::SOUND;

    #[test]
    fn sound_gets_a_longer_lead_only_next_to_large_pictures() {
        for size in [
            None,
            Some([1280, 720]),
            Some([1920, 1080]),
            Some([1080, 1920]),
        ] {
            assert_eq!(of_sound(size), AHEAD);
        }
        for size in [[2560, 1440], [3840, 1608], [3840, 2160]] {
            assert_eq!(of_sound(Some(size)), SOUND_OF_4K);
        }
        // The base keeps four of the largest packets, see `media::audio::Samples` there.
        let packet = SOUND as i64 / 4 * 1_000_000 / 48_000;
        assert!(SOUND_OF_4K + packet < 4 * packet);
    }

    #[test]
    fn frames_of_sound_go_as_far_ahead_as_the_pictures_and_end_before_them() {
        let hd = Some([1920, 1080]);
        // A film that comes fast enough, one that has just begun, and what the player's FFmpeg gets.
        let leads = [AHEAD_OUTSIDE, 0, -40_000, AHEAD].map(|ahead| of_frames(hd, Some(ahead)));
        assert_eq!(leads, [800_000, AHEAD, AHEAD, AHEAD]);
        // The largest pictures only last for half a second. Nine seconds of a slide show are no reason
        // for as much sound, and neither is music.
        assert_eq!(of_frames(Some([3840, 2160]), Some(480_000)), SOUND_OF_4K);
        for pictures in [Some(9_000_000), None] {
            assert_eq!(of_frames(hd, pictures), AHEAD_OUTSIDE);
        }
    }

    /// How many pictures of a film the TV's decoder has before the receiver has to wait, and their
    /// bytes. One in 24 is a key with ten times the bytes of the others.
    fn lead(rate: i64, megabits: usize) -> (usize, usize) {
        let small = megabits * 125_000 / rate as usize * 24 / 33;
        let mut sent = Sent::default();
        for i in 0..KNOWN as i64 {
            let pts = i * 1_000_000 / rate;
            sent.note(pts, if i % 24 == 0 { 10 * small } else { small });
            if sent.is_enough_outside(pts, 0) {
                break;
            }
        }
        (sent.0.len(), sent.bytes_ahead(0))
    }

    #[test]
    fn small_pictures_wait_by_time_and_large_ones_by_bytes() {
        // One second of every common movie, and still of 4K from the net.
        let counts = [(24, 8), (60, 12), (60, 40)].map(|(rate, bits)| lead(rate, bits).0);
        assert_eq!(counts, [25, 61, 61]);
        // Films from a disc in 4K. The last rate is the highest of level 5.1 (H.265, table A.9).
        for megabits in [60, 100, 160] {
            let (count, bytes) = lead(24, megabits);
            assert!((10..25).contains(&count), "{megabits}: {count}");
            assert!(
                (PICTURE..2 * PICTURE).contains(&bytes),
                "{megabits}: {bytes}"
            );
        }
    }

    #[test]
    fn bytes_never_keep_the_decoder_from_its_references() {
        let mut sent = Sent::default();
        for i in 0..9 {
            sent.note(i * 40_000, PICTURE);
            assert!(!sent.is_enough_outside(i * 40_000, 0));
        }
        sent.note(360_000, 4);
        assert!(sent.is_enough_outside(360_000, 0));
        // The first two are over, and eight are not enough.
        assert!(!sent.is_enough_outside(360_000, 80_000));
        // After a seek all of them can be old. The one for the new place still has to come.
        assert!(!sent.is_enough_outside(360_000, 1_000_000));
    }

    #[test]
    fn the_step_between_pictures_is_known_soon_and_in_any_order() {
        let mut sent = Sent::default();
        assert_eq!(sent.step(), None);
        sent.note(0, 1);
        assert_eq!(sent.step(), None);
        // As HEVC sends the first pictures of a film with 60 per second.
        let order = [
            16, 8, 4, 2, 1, 3, 6, 5, 7, 12, 10, 9, 11, 14, 13, 15, 32, 24,
        ];
        for (count, place) in (2..).zip(order) {
            sent.note(place * 16_667, 1);
            let step = sent.step().unwrap();
            assert!(
                step >= 16_667 && (count < 7 || step == 16_667),
                "{count}: {step}"
            );
        }
    }

    #[test]
    fn only_a_second_of_pictures_stays_known() {
        let mut sent = Sent::default();
        for i in 0..1000 {
            sent.note(i, 1);
        }
        assert_eq!(sent.bytes_ahead(0), KNOWN);
        assert_eq!(sent.times().next(), Some(999));
        assert!(!sent.is_enough_outside(999, 0));
    }
}
