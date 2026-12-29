// SPDX-License-Identifier: GPL-2.0-or-later
//! What a movie does when the TV's decoder is slower than its pictures come.
//!
//! The clock goes by the sound and does not wait for the decoder. One that finishes 56 pictures of
//! 60 is a second late after 16 seconds, and nothing would ever bring it back. A jump into the
//! middle of a group is the same thing at the start of a movie: all pictures from the last key
//! picture on have to be decoded before the first one can be seen.
//!
//! In VP9 no single picture can be left out. Even one that no other refers to hands on the
//! movements and probabilities with which the next one is written, and everything up to the next
//! key picture would look wrong. In VP8, every picture of a usual file is needed for the next one.
//! Only a key picture needs nothing from before it. So the rest of a group is left out in front of
//! one:
//!
//! - While the clock runs, as soon as a late decoder has just enough to do until that picture is due.
//!   The sound goes on, and the picture jumps ahead by as much as it was late. From there on it comes
//!   a little before its sound, because the decoder will fall behind again.
//! - While the clock waits for the first picture after a jump, if everything is together sooner that
//!   way. The sound then begins at the chosen place, and the key picture stands until its time.
//!
//! What is in the decoder's queue cannot be taken back. So a late decoder gets only what it needs
//! for the next half second, and the rest waits here. One that is on time gets every picture at once.
//!
//! `movie` asks this at every look and hands the pictures over. Only movies in VP9 and VP8 come here.
//! With H.264 in 1080p and HEVC in 4K, the TV's decoder has kept up with 60 pictures per second. After
//! a jump into these, single pictures can be left out, see `cast::h264`, or their decoder does it by
//! itself.
use super::vp8;
use super::vp9::{self, Needs};
use lumo_line::cast::video::Code;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// So many microseconds behind the clock the decoder counts as late. On average, people notice sound
/// that comes 45 ms before its picture, and accept up to 90 ms (ITU-R BT.1359-1).
const LATE: i64 = 60_000;
/// Sound can come so many microseconds after its picture before people notice, on average (the same
/// recommendation). A decoder that finishes 56 pictures of 60 is then as late as they accept after
/// three seconds, and not after one.
const BEFORE_SOUND: i64 = 125_000;
const MILLISECOND: i64 = 1_000;
/// What a late decoder has to do at any time. A busy TV has kept this program away from its work
/// for up to half a second.
const WORK: i64 = 500_000;
/// So many pictures it gets in any case. Before it gives the first one, `video` wants 17 in it that
/// somebody sees. In VP8, some can be hidden: in our test films, one of 16 to 18.
const LEAST: usize = 20;
/// And so many as long as nobody knows how fast it is: half a second of the fastest movies.
const UNKNOWN: usize = 30;
/// After so long its speed is known to a few percent.
const MEASURED: Duration = Duration::from_millis(300);
/// After a jump, everything has to be together sooner by so many microseconds. Otherwise the
/// picture better begins at the chosen place.
const WORTH: i64 = 300_000;
/// With more bytes than this, the decoder gets the next picture in any case. After a jump, all from
/// the last key picture to a second after the place have to fit here: this is six seconds with
/// 33 Mbit/s. YouTube's groups in 4K had up to 5.3 seconds and 9 MB.
const ROOM: usize = 24 * 1024 * 1024;

/// What the clock of the movie does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pulse {
    Runs,
    /// It waits for the first picture that somebody may see.
    Waits,
    /// It waits for something else. In a pause, a late decoder does not catch up: it finishes a few
    /// pictures more and keeps them.
    Stands,
}

/// One whole message from the net with its time.
pub(super) struct Picture {
    pub pts: i64,
    pub data: Vec<u8>,
    is_key: bool,
    is_shown: bool,
}

impl Picture {
    fn new(code: Code, pts: i64, data: Vec<u8>) -> Self {
        let nature = match code {
            Code::Vp8 => vp8::nature(&data),
            _ => vp9_key(&data).map(|is_key| [is_key, true]),
        };
        // What nobody can read is up to the decoder.
        let [is_key, is_shown] = nature.unwrap_or([false, true]);
        Self {
            pts,
            data,
            is_key,
            is_shown,
        }
    }
}

/// Whether the decoder can begin with this message in VP9. A hidden picture is in one with the next
/// that somebody sees.
fn vp9_key(message: &[u8]) -> Option<bool> {
    let pictures = vp9::pictures(message).ok()?;
    Some(pictures.first()?.head().ok()?.needs == Needs::Nothing)
}

/// Pictures that are left out now, and by how many microseconds the decoder is late.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Gap {
    pub count: usize,
    pub late: i64,
}

#[derive(Default)]
pub(super) struct Backlog {
    here: VecDeque<Picture>,
    bytes: usize,
    /// A part of the first one is in the decoder's queue already, so the rest of it has to follow
    /// before anything else.
    has_begun: bool,
    /// So many microseconds before its own time the next picture is due.
    early: i64,
    /// When the last one is due that the decoder has got.
    last: Option<i64>,
    /// When those are due that the decoder has and has not finished, the next one first.
    inside: VecDeque<i64>,
    /// When the decoder began to be late, and how many it had finished then. It was never without
    /// work since.
    since: Option<(Instant, u32)>,
    /// So many it may have now, or nothing if it may have all.
    most: Option<usize>,
    left_out: u32,
    /// No other picture will come.
    is_closed: bool,
}

impl Backlog {
    /// Whether movies in this code come here.
    pub fn is_for(code: Code) -> bool {
        matches!(code, Code::Vp9 | Code::Vp8)
    }

    /// Whether another picture can wait here.
    pub fn has_room(&self) -> bool {
        self.bytes <= ROOM
    }

    pub fn push(&mut self, code: Code, pts: i64, data: Vec<u8>) {
        self.bytes += data.len();
        self.here.push_back(Picture::new(code, pts, data));
    }

    pub fn close(&mut self) {
        self.is_closed = true;
    }

    /// Whether the decoder has got the last picture of the movie.
    pub fn is_over(&self) -> bool {
        self.is_closed && self.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.here.is_empty()
    }

    /// The time of the picture that is next.
    pub fn first(&self) -> Option<i64> {
        self.here.front().map(|picture| picture.pts)
    }

    pub fn has_begun(&self) -> bool {
        self.has_begun
    }

    /// How many were left out so far that somebody would have seen.
    pub fn left_out(&self) -> u32 {
        self.left_out
    }

    /// The decoder has got `written` pictures and finished so many of them, and the clock is at
    /// `position`. See how late that is, and leave out what helps.
    pub fn look(
        &mut self,
        [written, finished]: [u32; 2],
        position: i64,
        pulse: Pulse,
        now: Instant,
    ) -> Option<Gap> {
        if self.has_begun {
            return None;
        }
        // The decoder counts by itself. If it was ever ahead of us, it has nothing to do.
        let unfinished = written.saturating_sub(finished) as usize;
        let done = self.inside.len().saturating_sub(unfinished);
        self.inside.drain(..done);
        let first = self.first().map(|pts| pts - self.early);
        let next = self.inside.front().copied().or(first);
        let late = next.map_or(0, |next| position.saturating_sub(next));
        if late <= LATE {
            (self.since, self.most) = (None, None);
            return None;
        }
        if pulse == Pulse::Stands {
            self.since = None;
            self.most.get_or_insert(UNKNOWN);
            return None;
        }
        let Some(each) = self.time_of_one(finished, now) else {
            self.most = Some(UNKNOWN);
            return None;
        };
        self.most = Some(LEAST.max((WORK / each) as usize));
        let count = match pulse {
            Pulse::Waits => self.rest_before_first(position, each),
            _ => self.rest_of_group(position, each),
        }?;
        let late = late - self.early;
        for picture in self.here.drain(..count) {
            self.bytes -= picture.data.len();
            // Nobody would have seen what is older than the chosen place.
            let is_old = pulse == Pulse::Waits && picture.pts < position;
            self.left_out += u32::from(!is_old && picture.is_shown);
        }
        if pulse == Pulse::Runs {
            // The chip never gets a time that lies before the last one.
            let gap = self
                .first()
                .zip(self.last)
                .map_or(0, |(key, last)| key - last);
            self.early = (gap - MILLISECOND).clamp(0, BEFORE_SOUND);
        }
        Some(Gap { count, late })
    }

    /// The microseconds that a late decoder needs for one picture, if that is known.
    fn time_of_one(&mut self, finished: u32, now: Instant) -> Option<i64> {
        // It has nothing to do, or it is still starting. In VP8, it only sees that a picture is whole
        // when the next one comes.
        if self.inside.len() <= 1 || finished == 0 {
            self.since = None;
            return None;
        }
        let &mut (since, before) = self.since.get_or_insert((now, finished));
        let time = now.saturating_duration_since(since);
        let count = finished.wrapping_sub(before);
        (time >= MEASURED && count != 0)
            .then(|| (time.as_micros() as i64 / i64::from(count)).max(1))
    }

    /// The key pictures behind the first one here: how many come before each, and its time.
    fn keys(&self) -> impl DoubleEndedIterator<Item = (usize, i64)> {
        let later = self.here.iter().enumerate().skip(1);
        let keys = later.filter(|(_, picture)| picture.is_key);
        keys.map(|(before, picture)| (before, picture.pts))
    }

    /// How many pictures to leave out while the clock runs: all in front of a key picture that would
    /// be late, as soon as the decoder has enough to do until then.
    fn rest_of_group(&self, position: i64, each: i64) -> Option<usize> {
        let work = |count: usize| count as i64 * each;
        let inside = self.inside.len();
        let helps = |&(before, pts): &(usize, i64)| {
            let left = pts.saturating_sub(BEFORE_SOUND + position);
            work(inside) >= left && work(inside + before) > left.saturating_add(LATE)
        };
        self.keys().rev().find(helps).map(|(before, _)| before)
    }

    /// The same while the clock waits for the first picture. If that is a key picture behind the
    /// chosen place, sound and picture are together when its time comes.
    fn rest_before_first(&self, position: i64, each: i64) -> Option<usize> {
        let work = |count: usize| count as i64 * each;
        let is_old = |pts: i64| pts < position;
        let old_from = |place: usize| {
            let here = self.here.iter().skip(place);
            here.take_while(|picture| is_old(picture.pts)).count()
        };
        let inside = self.inside.len();
        let ready = |&(before, pts): &(usize, i64)| {
            let after = work(old_from(before)).max(pts.saturating_sub(position));
            work(inside) + after
        };
        let old_inside = self.inside.iter().filter(|pts| is_old(**pts)).count();
        let usual = work(old_inside + old_from(0));
        let best = self.keys().min_by_key(ready)?;
        (ready(&best) + WORTH <= usual).then_some(best.0)
    }

    /// The next picture, if the decoder may have it now, and by how much it comes before its time.
    pub fn take(&mut self) -> Option<(Picture, i64)> {
        let is_enough = self.most.is_some_and(|most| self.inside.len() >= most);
        if is_enough && self.has_room() {
            return None;
        }
        let picture = self.here.pop_front()?;
        self.has_begun = false;
        self.bytes -= picture.data.len();
        if picture.is_key && self.most.is_none() {
            // The decoder is fast enough now, maybe because the pictures are smaller.
            self.early = 0;
        }
        Some((picture, self.early))
    }

    /// There was no room for it in the decoder's queue, or only a part of it is there.
    pub fn put_back(&mut self, picture: Picture, has_begun: bool) {
        self.has_begun = has_begun;
        self.bytes += picture.data.len();
        self.here.push_front(picture);
    }

    /// The decoder has got it, and has to finish so many pictures more now. A hidden one of VP8 only
    /// goes there with the next.
    pub fn given(&mut self, pts: i64, count: u32) {
        let due = pts - self.early;
        self.last = Some(due);
        self.inside.extend((0..count).map(|_| due));
    }
}

#[cfg(test)]
mod tests {
    use super::super::vp9::tests::key;
    use super::*;

    /// One picture of a movie with 60 per second.
    const STEP: i64 = 16_667;
    /// The receiver is so far ahead of the clock, see `cast/src/media/lead.rs`.
    const AHEAD: i64 = 1_000_000;
    /// How often `movie` looks.
    const LOOK: i64 = 15_000;

    /// A decoder that takes `each` microseconds for a picture, with a backlog in front of it and the
    /// clock of a movie.
    struct Trial {
        backlog: Backlog,
        each: i64,
        /// The places of the key pictures. All others are ordinary ones of so many bytes.
        keys: Vec<i64>,
        size: usize,
        begun: Instant,
        time: i64,
        position: i64,
        pulse: Pulse,
        /// The next one that comes from the receiver, and the one after the last.
        next: i64,
        end: i64,
        /// The times of the pictures in the decoder, and by how much each one is due before that.
        queue: VecDeque<(i64, i64)>,
        /// When the last one is due that it got.
        due: i64,
        /// The work on the first one in the queue so far.
        spent: i64,
        written: u32,
        finished: Vec<i64>,
        /// How long after its sound each one was on the screen that came out while the clock ran.
        late: Vec<i64>,
        most_here: usize,
    }

    impl Trial {
        fn new(each: i64, keys: impl IntoIterator<Item = i64>, end: i64) -> Self {
            Self {
                backlog: Backlog::default(),
                each,
                keys: keys.into_iter().collect(),
                size: 8,
                begun: Instant::now(),
                time: 0,
                position: 0,
                pulse: Pulse::Runs,
                next: 0,
                end,
                queue: VecDeque::new(),
                due: i64::MIN,
                spent: 0,
                written: 0,
                finished: Vec::new(),
                late: Vec::new(),
                most_here: 0,
            }
        }

        fn picture(&self, place: i64) -> Vec<u8> {
            match self.keys.contains(&place) {
                true => key([2560, 1440]),
                false => vec![0x86; self.size],
            }
        }

        /// It has room for 20 finished ones that wait for their time.
        fn has_work(&self) -> bool {
            let last = self.finished.iter().rev();
            let waiting = last.take_while(|pts| **pts > self.position).count();
            !self.queue.is_empty() && waiting < 20
        }

        /// One look of `movie`, and what the decoder does until the next one.
        fn look(&mut self) -> Option<Gap> {
            assert!(self.time < 120_000_000, "the decoder never gets there");
            while self.next < self.end && self.next * STEP <= self.position + AHEAD {
                let data = self.picture(self.next);
                self.backlog.push(Code::Vp9, self.next * STEP, data);
                self.next += 1;
            }
            let counts = [self.written, self.finished.len() as u32];
            let now = self.begun + Duration::from_micros(self.time as u64);
            let gap = self.backlog.look(counts, self.position, self.pulse, now);
            while let Some((picture, early)) = self.backlog.take() {
                let due = picture.pts - early;
                assert!(
                    due > self.due,
                    "the time goes back from {} to {due}",
                    self.due
                );
                self.due = due;
                self.queue.push_back((picture.pts, early));
                self.written += 1;
                self.backlog.given(picture.pts, 1);
            }
            self.most_here = self.most_here.max(self.backlog.here.len());
            self.spent += LOOK;
            while self.has_work() && self.spent >= self.each {
                let (pts, early) = self.queue.pop_front().unwrap();
                self.spent -= self.each;
                self.finished.push(pts);
                if self.pulse == Pulse::Runs {
                    self.late.push((self.position - pts).max(-early));
                }
            }
            if !self.has_work() {
                self.spent = 0;
            }
            self.time += LOOK;
            if self.pulse == Pulse::Runs {
                self.position += LOOK;
            }
            gap
        }

        /// The first one that somebody may see.
        fn first_new(&self) -> Option<i64> {
            let mut all = self.finished.iter().copied();
            all.find(|pts| *pts >= self.position)
        }

        /// The gaps in what the decoder got, by the places before and after each.
        fn gaps(&self) -> Vec<[i64; 2]> {
            let places: Vec<_> = self.finished.iter().map(|pts| pts / STEP).collect();
            let pairs = places.windows(2).map(|pair| [pair[0], pair[1]]);
            pairs.filter(|[one, next]| *next != one + 1).collect()
        }
    }

    #[test]
    fn a_decoder_that_is_fast_enough_gets_every_picture_at_once() {
        for each in [2_000, 12_000, 16_000] {
            let mut trial = Trial::new(each, [0, 300, 600], 900);
            for _ in 0..1000 {
                assert_eq!(trial.look(), None);
            }
            assert_eq!((trial.finished.len(), trial.most_here), (900, 0));
            assert_eq!(trial.backlog.left_out(), 0);
        }
    }

    #[test]
    fn a_slow_decoder_stays_near_the_sound_and_every_gap_ends_with_a_key_picture() {
        // As YouTube has them: 2 to 6 seconds apart.
        let keys = [0, 360, 480, 720, 960, 1080, 1385, 1705, 2025];
        let mut trial = Trial::new(1_000_000 * 10 / 564, keys, 2345);
        while trial.position < 39_000_000 {
            trial.look();
        }
        let most = trial.late.iter().max().unwrap();
        assert!((250_000..400_000).contains(most), "{most}");
        assert!(trial.late.iter().all(|late| *late >= -BEFORE_SOUND));
        // After the first group, nobody notices anything at most of them.
        let later = &trial.late[360..];
        let good = later.iter().filter(|late| **late <= 45_000).count();
        assert!(good * 100 / later.len() > 50, "{good}");
        let gaps = trial.gaps();
        assert!(gaps.len() >= 6, "{gaps:?}");
        assert!(gaps.iter().all(|[_, next]| keys.contains(next)), "{gaps:?}");
        let missing: i64 = gaps.iter().map(|[one, next]| next - one - 1).sum();
        assert_eq!(i64::from(trial.backlog.left_out()), missing);
        // Not more than the decoder cannot do.
        assert!((100..170).contains(&missing), "{missing}");
        // Each of these pictures comes before its sound again.
        for [_, next] in gaps {
            let place = trial.finished.iter().position(|pts| *pts == next * STEP);
            let late = trial.late[place.unwrap()];
            assert!(late <= LATE - BEFORE_SOUND, "{next}: {late}");
        }
    }

    #[test]
    fn a_short_gap_does_not_turn_the_time_back() {
        let mut shortest = i64::MAX;
        // The decoder becomes late at another place of a group each time.
        for first in 1..=60 {
            let keys = (0..10).map(|group| first + 60 * group);
            let mut trial = Trial::new(17_730, keys, 600);
            while trial.position < 9_000_000 {
                trial.look();
            }
            let gaps = trial.gaps();
            assert!(!gaps.is_empty(), "{first}");
            shortest = gaps
                .iter()
                .map(|[one, next]| next - one)
                .fold(shortest, i64::min);
        }
        assert!(shortest * STEP < BEFORE_SOUND, "{shortest}");
    }

    #[test]
    fn without_another_key_picture_nothing_is_left_out() {
        let mut trial = Trial::new(17_730, [0], 1200);
        while trial.finished.len() < 1200 {
            assert_eq!(trial.look(), None);
        }
        assert!(trial.gaps().is_empty() && trial.most_here > 0);
    }

    #[test]
    fn a_fast_decoder_that_was_held_up_catches_up_by_itself() {
        let mut trial = Trial::new(8_000, [0, 100, 160, 300], 600);
        for _ in 0..60 {
            trial.look();
        }
        // It did nothing for 0.4 seconds.
        trial.position += 400_000 + 20 * STEP;
        trial.time += 400_000 + 20 * STEP;
        while trial.finished.len() < 600 {
            assert_eq!(trial.look(), None);
        }
        assert!(trial.late.iter().any(|late| *late > 2 * LATE));
    }

    /// A jump to a place that is so many pictures behind the start of its group, with the next key
    /// picture so many behind the place. The answer is how long the first picture took that is not
    /// older, and how many others would have been seen before it.
    /// `per_look` pictures come from the receiver in each look.
    fn jump(each: i64, old: i64, until_key: i64, per_look: i64) -> (i64, i64) {
        jump_in(8, each, old, until_key, per_look)
    }

    /// The same in a movie whose ordinary pictures have so many bytes.
    fn jump_in(size: usize, each: i64, old: i64, until_key: i64, per_look: i64) -> (i64, i64) {
        let keys = [0, old + until_key];
        let mut trial = Trial::new(each, keys, 0);
        (trial.pulse, trial.position, trial.size) = (Pulse::Waits, old * STEP, size);
        let first = loop {
            trial.end += per_look;
            trial.look();
            if let Some(first) = trial.first_new() {
                break first / STEP;
            }
        };
        assert_eq!(i64::from(trial.backlog.left_out()), first - old);
        (trial.time / 1000, first - old)
    }

    #[test]
    fn a_jump_to_the_end_of_a_group_begins_with_the_next_one() {
        // Main's YouTube movie in 1440p, which took 5.3 seconds after an advertisement.
        // There, the receiver sends three seconds of a movie in one.
        let (time, still) = jump(17_000, 321, 39, 3);
        assert_eq!(still, 39);
        assert!(time < 2_500, "{time}");
        // If it has everything at once, the decoder has little to do before that picture.
        let (time, still) = jump(17_000, 321, 39, 100);
        assert_eq!(still, 39);
        assert!(time < 1_000, "{time}");
        // In 4K with 28 Mbit/s, all of them are still here when the key picture comes.
        let (time, still) = jump_in(60_000, 34_000, 321, 30, 100);
        assert_eq!(still, 30);
        assert!(time < 1_700, "{time}");
        // The key picture is as far away as the place is behind the start, or nobody knows it yet.
        for (old, until_key) in [(30, 30), (60, 50), (321, 70)] {
            assert_eq!(jump(17_000, old, until_key, 3).1, 0, "{old}, {until_key}");
        }
        // A fast decoder is there before anybody could notice.
        assert_eq!(jump(2_000, 321, 39, 3).1, 0);
    }

    #[test]
    fn after_a_jump_older_key_pictures_make_what_is_before_them_useless() {
        let mut trial = Trial::new(17_000, [0, 200, 900], 1000);
        (trial.pulse, trial.position) = (Pulse::Waits, 220 * STEP);
        while trial.first_new().is_none() {
            trial.look();
        }
        assert_eq!(trial.gaps().len(), 1);
        assert_eq!(trial.gaps()[0][1], 200);
        assert_eq!(trial.backlog.left_out(), 0);
    }

    #[test]
    fn after_a_pause_a_late_decoder_can_still_go_on_with_a_key_picture() {
        let mut trial = Trial::new(17_730, [0, 70], 400);
        trial.look();
        trial.position += 500_000;
        trial.time += 500_000;
        trial.look();
        let work = trial.queue.split_off(0);
        trial.pulse = Pulse::Stands;
        for _ in 0..40 {
            assert_eq!(trial.look(), None);
        }
        assert!(trial.queue.is_empty() && !trial.backlog.is_empty());
        (trial.pulse, trial.queue) = (Pulse::Runs, work);
        while trial.position < 2_000_000 {
            trial.look();
        }
        assert_eq!(trial.gaps().len(), 1);
        assert_eq!(trial.gaps()[0][1], 70);
    }

    /// Pictures in VP8: one that others need, one like that which nobody sees, and the first bytes of
    /// a key picture in 1080p.
    const LATER: [u8; 4] = [0x91, 0, 0, 8];
    const HIDDEN: [u8; 4] = [0x81, 0, 0, 8];
    const KEY: [u8; 10] = [0x10, 0, 0, 0x9d, 1, 0x2a, 0x80, 7, 0x38, 4];

    #[test]
    fn nobody_misses_a_hidden_picture() {
        let begun = Instant::now();
        let mut backlog = Backlog::default();
        for place in 0..40 {
            backlog.given(place * STEP, 1);
        }
        for (place, data) in [(40, LATER), (41, HIDDEN), (41, LATER), (42, LATER)] {
            backlog.push(Code::Vp8, place * STEP, data.to_vec());
        }
        backlog.push(Code::Vp8, 43 * STEP, KEY.to_vec());
        // The decoder needs 20 ms for each picture and is 150 ms late.
        assert_eq!(backlog.look([40, 1], 100_000, Pulse::Runs, begun), None);
        let later = begun + Duration::from_millis(400);
        let gap = backlog.look([40, 21], 500_000, Pulse::Runs, later);
        assert_eq!(gap.map(|gap| gap.count), Some(4));
        assert_eq!((backlog.left_out(), backlog.first()), (3, Some(43 * STEP)));
    }

    #[test]
    fn a_screen_on_which_nothing_moves_does_not_make_the_decoder_slow() {
        let mut backlog = Backlog::default();
        let begun = Instant::now();
        let mut written = 2;
        backlog.given(0, 1);
        backlog.given(STEP, 1);
        // It finishes the last picture in VP8 only when another one comes. These are late, and all of
        // them come at once.
        let still = (20..5000).step_by(20).map(|ms| (1, ms));
        for (finished, ms) in still.chain([(1, 5000), (2, 5020), (6, 5040)]) {
            if ms == 5000 {
                for place in 0..60 {
                    backlog.push(Code::Vp8, 4_000_000 + place * STEP, LATER.to_vec());
                }
                backlog.push(Code::Vp8, 5_000_100, KEY.to_vec());
            }
            let now = begun + Duration::from_millis(ms);
            let position = ms as i64 * MILLISECOND;
            let gap = backlog.look([written, finished], position, Pulse::Runs, now);
            assert_eq!(gap, None, "{ms}");
            while let Some((picture, _)) = backlog.take() {
                backlog.given(picture.pts, 1);
                written += 1;
            }
        }
        assert!(written > 20 && !backlog.is_empty());
    }

    #[test]
    fn a_decoder_whose_count_is_ahead_is_not_late() {
        // On the TV, its count of the pictures on the screen is so far ahead after a jump. This one was
        // right so far.
        const AHEAD: u32 = 2;
        let mut backlog = Backlog::default();
        let begun = Instant::now();
        for place in 0..100 {
            backlog.push(Code::Vp8, place * STEP, LATER.to_vec());
            backlog.push(Code::Vp8, place * STEP, KEY.to_vec());
            while let Some((picture, _)) = backlog.take() {
                backlog.given(picture.pts, 1);
            }
            let written = 2 * place as u32 + 2;
            let now = begun + Duration::from_micros((place * STEP) as u64);
            let counts = [written, written + AHEAD];
            assert_eq!(backlog.look(counts, place * STEP, Pulse::Runs, now), None);
            assert!(backlog.inside.is_empty(), "{place}");
        }
    }

    #[test]
    fn a_picture_that_is_partly_in_the_queue_is_not_left_out() {
        let begun = Instant::now();
        let later = begun + Duration::from_millis(400);
        for (has_begun, gap) in [(false, Some(4)), (true, None)] {
            let mut backlog = Backlog::default();
            for place in 0..40 {
                backlog.given(place * STEP, 1);
            }
            for place in 40..44 {
                backlog.push(Code::Vp9, place * STEP, vec![0x86; 8]);
            }
            backlog.push(Code::Vp9, 44 * STEP, key([2560, 1440]));
            let (first, _) = backlog.take().unwrap();
            backlog.put_back(first, has_begun);
            // The decoder needs 20 ms for each picture and is 150 ms late.
            assert_eq!(backlog.look([40, 1], 100_000, Pulse::Runs, begun), None);
            let found = backlog.look([40, 21], 500_000, Pulse::Runs, later);
            assert_eq!(found.map(|gap| gap.count), gap);
            if has_begun {
                // The rest of it comes next, and then the others can go.
                let (first, early) = backlog.take().unwrap();
                assert_eq!((first.pts, early), (40 * STEP, 0));
                backlog.given(first.pts, 1);
                let looks = [([41, 1], 100_000, begun), ([41, 21], 500_000, later)];
                let gaps = looks.map(|(counts, position, now)| {
                    let gap = backlog.look(counts, position, Pulse::Runs, now);
                    gap.map(|gap| gap.count)
                });
                assert_eq!(gaps, [None, Some(3)]);
            }
        }
    }

    #[test]
    fn a_movie_without_key_pictures_never_fills_the_memory() {
        let mut backlog = Backlog::default();
        let now = Instant::now();
        for i in 0..LEAST as i64 {
            backlog.given(i, 1);
        }
        backlog.most = Some(LEAST);
        for i in 0..26 {
            backlog.push(Code::Vp9, i, vec![0x86; 1024 * 1024]);
        }
        assert!(!backlog.has_room());
        // The decoder has no room for the first one either.
        let (first, _) = backlog.take().unwrap();
        backlog.put_back(first, false);
        assert_eq!((backlog.first(), backlog.has_room()), (Some(0), false));
        let gone: Vec<_> = std::iter::from_fn(|| backlog.take()).collect();
        assert_eq!((gone.len(), backlog.bytes), (2, ROOM));
        backlog.close();
        assert!(!backlog.is_over());
        // The movie is paused.
        assert_eq!(backlog.look([18, 0], 9, Pulse::Stands, now), None);
        while backlog.take().is_some() {}
        assert!(backlog.is_over() && backlog.bytes == 0);
    }
}
