// SPDX-License-Identifier: GPL-2.0-or-later
//! How many pictures per second a movie has, from their times.
//!
//! The TV's decoder goes by the stream itself if that says so. Many streams do not, and then the
//! decoder has to hear it before it starts, or it takes 60 for granted, and 50 for PAL. The
//! times in a file are often whole milliseconds, and a picture can be missing among them. So the
//! middle one of all distances counts, and it only has to be near a usual rate.
//!
//! A site that changes the quality in the middle of a movie can change the rate, too. `highest`
//! follows that for VP9, whose stream says nothing about it.

/// So many pictures are enough, and with fewer distances than the second number nobody can tell.
const ENOUGH: usize = 32;
const LEAST: usize = 3;
/// What movies have. 23.976 and its like are in the whole number: the decoder treats them alike.
const USUAL: [i64; 9] = [10, 12, 15, 24, 25, 30, 48, 50, 60];
/// Whole milliseconds are up to 3 percent away from 60 pictures per second.
const NEAR_PERCENT: i64 = 4;

/// The times of pictures, in microseconds and in the order of the stream.
#[derive(Default)]
pub(super) struct Pace {
    first: [i64; ENOUGH],
    count: usize,
    last: [i64; LEAST + 1],
    highest: Option<u32>,
}

impl Pace {
    pub fn note(&mut self, pts: i64) {
        if self.count < ENOUGH {
            self.first[self.count] = pts;
            self.count += 1;
        }
        // Once we reach the fastest rate we recognize, no later
        // window can raise it. Still finish collecting the opening.
        if self.highest == Some(60) {
            return;
        }
        self.last.rotate_left(1);
        self.last[LEAST] = pts;
        if self.count > LEAST {
            let mut last = self.last;
            self.highest = self.highest.max(rate(&mut last));
        }
    }

    /// What the movie begins with.
    pub fn rate(&self) -> Option<u32> {
        let mut first = self.first;
        rate(&mut first[..self.count])
    }

    /// The highest rate of some pictures in a row until now. A decoder that takes a movie for
    /// slower than it is leaves pictures out. The other way round it loses none, so this never
    /// falls: the quality can change back and forth.
    pub fn highest(&self) -> Option<u32> {
        self.highest
    }
}

/// Use a copy of the times as space for the gaps. Each gap ends
/// after the position where we store it. Repeated timestamps count once.
fn rate(times: &mut [i64]) -> Option<u32> {
    times.sort_unstable();
    let mut count = 0;
    for i in 1..times.len() {
        let step = times[i].saturating_sub(times[i - 1]);
        if step > 0 {
            times[count] = step;
            count += 1;
        }
    }
    if count < LEAST {
        return None;
    }
    let steps = &mut times[..count];
    steps.sort_unstable();
    usual(steps[count / 2])
}

fn usual(step: i64) -> Option<u32> {
    let distance = |rate: i64| (1_000_000 / rate).abs_diff(step);
    let rate = USUAL.into_iter().min_by_key(|&rate| distance(rate))?;
    let near = 1_000_000 / rate * NEAR_PERCENT / 100;
    let is_near = distance(rate) <= near as u64;
    is_near.then_some(rate as u32)
}

/// The panel can repeat 24 and 25 fps evenly on its 48 and 50 Hz
/// lines. Start there even for a stream without a file declaration.
/// A switch costs pictures, but holding a slow opening rate for a
/// 60 fps section lost up to 108 in three seconds on the TV.
///
///
/// Use presentation order to allow reordered pictures. A steady film
/// cadence takes six of the last eight gaps. Three short gaps can raise
/// the ceiling sooner: a missing picture cannot shorten a gap. Once a
/// faster section has appeared, keep room for it until a seek. Dropping
/// the ceiling can discard fast pictures still queued for display.
#[derive(Default)]
pub(super) struct Avc {
    file: Option<u32>,
    timed: bool,
    times: [i64; 9],
    count: usize,
    rate: Option<u32>,
}

impl Avc {
    pub fn file(&mut self, rate: lumo_line::player::FilmRate) {
        self.file = Some(rate as u32);
    }

    /// The decoder uses a clock from the sequence header in preference
    /// to this number. In its absence, only use the file's declared
    /// duration if the observed opening independently supports it.
    pub fn opening(&self, measured: u32, ceiling: Option<u16>) -> u32 {
        if self.timed || self.file.is_some_and(|declared| declared != measured) {
            return ceiling.map(u32::from).unwrap_or(measured);
        }
        // The first 32 samples can be followed by faster pictures
        // before the decoder even starts.
        self.rate.map_or(measured, |seen| measured.max(seen))
    }

    pub fn header(&mut self, timed: bool) {
        if self.timed != timed {
            self.timed = timed;
            self.count = 0;
            self.rate = None;
        }
    }

    pub fn note(&mut self, pts: i64) -> Option<u32> {
        if self.timed || self.rate == Some(60) {
            return None;
        }
        self.times.rotate_left(1);
        self.times[8] = pts;
        self.count = (self.count + 1).min(self.times.len());
        if self.count < self.times.len() {
            return None;
        }
        let mut times = self.times;
        times.sort_unstable();
        let mut steps = [0; 8];
        for (gap, pair) in steps.iter_mut().zip(times.windows(2)) {
            *gap = pair[1].saturating_sub(pair[0]);
        }
        let mut rates = steps.map(|gap| usual(gap).unwrap_or(0));
        rates.sort_unstable();
        let voted = if rates[5] == 60 {
            60 // Three distinct short intervals.
        } else {
            let middle = rates[4];
            if middle == 0 || rates.iter().filter(|&&hz| hz == middle).count() < 6 {
                return None;
            }
            middle
        };
        if self.rate.is_some_and(|old| old >= voted) {
            return None;
        }
        self.rate = Some(voted);
        self.rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate(times: impl IntoIterator<Item = i64>) -> Option<u32> {
        let mut pace = Pace::default();
        times.into_iter().for_each(|time| pace.note(time));
        pace.rate()
    }

    fn declared(rate: i64) -> Avc {
        let mut stream = Avc::default();
        stream.file(lumo_line::player::FilmRate::from_ns((1_000_000_000 / rate) as u64).unwrap());
        stream
    }

    #[test]
    fn untimed_avc_measures_adaptive_streams_and_checks_file_hints() {
        for slow in [24, 25, 30] {
            let mut adaptive = Avc::default();
            let mut rates = Vec::new();
            for (part, rate) in [slow, 60, slow].into_iter().enumerate() {
                adaptive.header(false);
                for i in 0..3 * rate {
                    rates.extend(adaptive.note(part as i64 * 3_000_000 + i * 1_000_000 / rate));
                }
                let expected = if part == 0 { slow as u32 } else { 60 };
                assert_eq!(adaptive.opening(slow as u32, Some(60)), expected);
            }
            assert_eq!(rates, [slow as u32, 60]);
        }
        let mut wrong = declared(24);
        assert_eq!(wrong.opening(25, Some(60)), 60);
        for i in 0..24 {
            wrong.note(i * 16_666);
        }
        assert_eq!(wrong.opening(24, Some(60)), 60);
        assert_eq!(Avc::default().opening(24, Some(60)), 24);
    }

    #[test]
    fn untimed_avc_ignore_one_early_or_missing_frame() {
        let mut movie = Avc::default();
        assert_eq!(movie.opening(24, Some(60)), 24);
        let mut rates = Vec::new();
        for i in (0..50).filter(|&i| i != 15) {
            let time = i * 40_000;
            if i == 28 {
                rates.extend(movie.note(time - 16_667));
            }
            rates.extend(movie.note(time));
        }
        assert_eq!(rates, [25]);
        assert_eq!(movie.opening(25, Some(60)), 25);
    }

    #[test]
    fn untimed_avc_keeps_room_for_a_faster_part_of_the_same_movie() {
        for slow in [24, 25] {
            let mut stream = declared(slow);
            let mut changes = Vec::new();
            let mut start = 0;
            for rate in [slow, 60, slow] {
                // Three-picture reordering, millisecond time stamps and
                // another untimed SPS at the next key picture.
                for g in 0..12 {
                    if g % 6 == 0 {
                        stream.header(false);
                    }
                    for i in [0, 3, 1, 2] {
                        let t = start + (g * 4 + i) * 1_000_000 / rate;
                        changes.extend(stream.note((t / 1000) * 1000));
                    }
                }
                start += 48 * 1_000_000 / rate;
            }
            assert_eq!(changes, [slow as u32, 60]);
        }
    }

    #[test]
    fn short_movies_and_the_next_seek_can_each_pick_their_own_rate() {
        for rate in [24, 25] {
            let mut stream = declared(rate);
            for t in 0..5 {
                assert_eq!(stream.note(t * 1_000_000 / rate), None);
            }
            assert_eq!(stream.opening(rate as u32, Some(60)), rate as u32);
            for t in 5..30 {
                stream.note(t * 1_000_000 / rate);
            }
            assert_eq!(stream.rate, Some(rate as u32));
        }
    }

    #[test]
    fn untimed_avc_ignores_isolated_gaps_and_never_overrides_sps_timing() {
        let mut stream = declared(25);
        let times = (0..24).filter(|i| *i != 14).map(|i| i * 40_000);
        assert_eq!(
            times.filter_map(|t| stream.note(t)).collect::<Vec<_>>(),
            [25]
        );
        for t in [i64::MAX, i64::MIN, 1, 1, 1] {
            assert!(stream.note(t).is_none());
        }
        assert_eq!(stream.opening(25, Some(60)), 25);
        assert_eq!(stream.opening(30, Some(60)), 60);
        stream.header(true);
        assert_eq!(stream.opening(24, Some(60)), 60);
        assert_eq!(stream.opening(25, None), 25);
        assert!(stream.rate.is_none());
        assert!((0..32).all(|i| stream.note(i * 16_666).is_none()));
        stream.header(false);
        assert_eq!(
            (0..24)
                .filter_map(|i| stream.note(i * 41_667))
                .collect::<Vec<_>>(),
            [24]
        );
    }

    #[test]
    fn the_first_pictures_tell_the_rate_of_a_movie() {
        for (rate_1001, whole) in [(23_976, 24), (25_000, 25), (29_970, 30), (59_940, 60)] {
            let exact = |i: i64| i * 1_000_000_000 / rate_1001;
            assert_eq!(rate((0..12).map(exact)), Some(whole));
            // In whole milliseconds, and from the middle of a movie.
            let rough = |i| (7_000_000 + exact(i)) / 1000 * 1000;
            assert_eq!(rate((0..12).map(rough)), Some(whole));
        }
        // In the order of a stream whose pictures need later ones, and with one missing.
        let stream = [0, 3, 1, 2, 6, 4, 8, 7, 9].map(|i| i * 40_000);
        assert_eq!(rate(stream), Some(25));
    }

    #[test]
    fn the_opening_still_counts_after_an_early_fast_burst() {
        let mut pace = Pace::default();
        for i in 0..4 {
            pace.note(i * 16_667);
        }
        assert_eq!((pace.rate(), pace.highest()), (Some(60), Some(60)));
        for i in 0..28 {
            pace.note(70_000 + i * 41_667);
        }
        for i in 0..64 {
            pace.note(2_000_000 + i * 33_333);
        }
        assert_eq!((pace.rate(), pace.highest()), (Some(24), Some(60)));
    }

    #[test]
    fn a_slide_show_or_the_first_two_pictures_tell_nothing() {
        assert_eq!(rate([0, 33_333, 66_667]), None);
        assert_eq!(rate([0, 0, 0, 0, 0]), None);
        assert_eq!(rate((0..5).map(|i| i * 1_000_000)), None);
        assert_eq!(rate([i64::MIN, 0, i64::MAX, 5]), None);
    }

    /// The highest rate after each picture of parts that follow each other: so many pictures with
    /// so many per second, in whole milliseconds.
    fn highest(parts: &[(i64, i64)]) -> Vec<Option<u32>> {
        let (mut pace, mut at) = (Pace::default(), 5_000_000);
        let mut all = Vec::new();
        for &(count, rate) in parts {
            for i in 0..count {
                pace.note((at + i * 1_000_000 / rate) / 1000 * 1000);
                all.push(pace.highest());
            }
            at += count * 1_000_000 / rate;
        }
        all
    }

    #[test]
    fn a_faster_part_counts_from_its_third_picture_on_and_a_slower_one_never() {
        for (slow, fast) in [(30, 60), (25, 50), (24, 48), (24, 60)] {
            let all = highest(&[(90, slow), (90, fast), (90, slow), (90, fast)]);
            assert_eq!(all[..3], [None; 3]);
            assert!(all[3..92].iter().all(|&rate| rate == Some(slow as u32)));
            let rest = &all[92..];
            assert!(rest.iter().all(|&rate| rate == Some(fast as u32)), "{fast}");
        }
        // The start still says what the movie began with.
        let mut pace = Pace::default();
        (0..40).for_each(|i| pace.note(i * 33_333));
        (0..40).for_each(|i| pace.note(40 * 33_333 + i * 16_667));
        assert_eq!((pace.rate(), pace.highest()), (Some(30), Some(60)));
    }

    #[test]
    fn a_missing_picture_or_another_order_never_looks_like_a_higher_rate() {
        let highest = |order: &[i64]| {
            let mut pace = Pace::default();
            order.iter().for_each(|i| pace.note(i * 33_333));
            pace.highest()
        };
        assert_eq!(highest(&[0, 1, 2, 3, 5, 6, 8, 9, 10, 14, 15]), Some(30));
        assert_eq!(
            highest(&[0, 4, 2, 1, 3, 8, 6, 5, 7, 12, 10, 9, 11]),
            Some(30)
        );
        assert_eq!(highest(&[7, 7, 7, 7, 8, 8]), None);
    }
}
