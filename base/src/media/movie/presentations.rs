// SPDX-License-Identifier: GPL-2.0-or-later
//! Which pictures of a movie in H.264 never came to the display, and when. Only with the feature
//! `avc-timestamps`, for a measurement in the lab or on the TV. A release does not have it.
//!
//! The decoder notes the time of the last picture that it has handed to the display, and how many it
//! has shown and left out so far. `Presentations` looks at this record as often as `movie` follows the
//! movie, asks the chips for nothing more, and keeps everything in memory. `report` puts it into the
//! log when the stream is over, so that the log does not disturb what it is about.
//!
//! Several pictures can pass between two looks. So a step counts as a `Loss` if the decoder says that it
//! has left some out, or if the time goes on by more than the pictures shown in it need. The
//! latter also finds those that are in no count. The length of one picture is the shortest step so
//! far, so this is for movies with an even rate. After a change to a slower one, each step looks like a
//! loss, and only the first `MOST` are kept.
//!
//! A time in this record does not prove that anybody has seen the picture on the panel.
use super::super::video::Video;
use super::{EARLY, START};
use crate::note;
use std::time::{Duration, Instant};

/// So many losses are written down one by one.
const MOST: usize = 12;
/// The first part of a movie, in milliseconds. It has its own line, to compare the starts.
const OPENING: u64 = 4000;

/// What the record says at one time of the movie, in milliseconds.
#[derive(Clone, Copy, Default)]
struct Point {
    at: u64,
    shown: u32,
    omitted: u32,
}

/// The way from one look to the next one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Step {
    from: u64,
    span: u64,
    shown: u32,
    omitted: u32,
}

impl Step {
    fn between(before: Point, after: Point) -> Self {
        Self {
            from: before.at,
            span: after.at.saturating_sub(before.at),
            shown: after.shown.saturating_sub(before.shown),
            omitted: after.omitted.saturating_sub(before.omitted),
        }
    }

    /// How long each of its pictures has lasted.
    fn each(&self) -> u64 {
        self.span / u64::from(self.shown.max(1))
    }
}

/// A step in which pictures are missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Loss {
    step: Step,
    /// How many milliseconds before its time the picture after it came. Below zero it was late.
    early: i32,
    /// Time between distinct display samples, including checks of an unchanged picture.
    elapsed: Duration,
    /// Longest time between reads of the decoder record in this step.
    longest: Duration,
}

#[derive(Default)]
pub(super) struct Presentations {
    first: Option<(Instant, u64)>,
    next: Option<Duration>,
    last: Point,
    changed: Option<Instant>,
    checked: Option<Instant>,
    longest: Duration,
    samples: u32,
    backwards: u32,
    opening: Point,
    /// The longest step with the fewest pictures, before and after the opening.
    jumps: [Step; 2],
    /// The shortest time of a picture so far.
    shortest: Option<u64>,
    losses: Vec<Loss>,
    more: u32,
}

impl Presentations {
    pub fn look(&mut self, video: &Video, now: Instant) {
        let Ok(status) = video.status() else { return };
        self.checked_at(now);
        let shown = status.shown();
        if shown == self.last.shown || shown == 0 {
            return;
        }
        // Older pictures sent to reach a seek target carry time zero.
        let Some(time) = status.last().filter(|&time| time != 0) else {
            return;
        };
        let (omitted, early) = (status.left_out(), status.early());
        // The decoder writes the record at any time. This one has to belong together.
        if status.shown() == shown {
            self.observe(time, [shown, omitted], early, now);
        }
    }

    fn checked_at(&mut self, now: Instant) {
        if let Some(previous) = self.checked.replace(now) {
            self.longest = self.longest.max(now.saturating_duration_since(previous));
        }
    }

    fn observe(&mut self, time: u64, [shown, omitted]: [u32; 2], early: i32, now: Instant) {
        let at = time.saturating_sub(u64::from(START) + EARLY as u64 / 1000);
        let point = Point { at, shown, omitted };
        let changed = self.changed.replace(now);
        let longest = std::mem::take(&mut self.longest);
        if let Some((began, _)) = self.first {
            self.next
                .get_or_insert_with(|| now.saturating_duration_since(began));
            if at < self.last.at {
                self.backwards = self.backwards.saturating_add(1);
            }
            let elapsed =
                changed.map_or(Duration::ZERO, |time| now.saturating_duration_since(time));
            self.include(Step::between(self.last, point), early, elapsed, longest);
        } else {
            self.first = Some((now, at));
        }
        if at < OPENING {
            self.opening = point;
        }
        self.last = point;
        self.samples = self.samples.saturating_add(1);
    }

    fn include(&mut self, step: Step, early: i32, elapsed: Duration, longest: Duration) {
        // Prefer a long step between consecutive pictures to a long time with many of them.
        let jump = &mut self.jumps[usize::from(step.from >= OPENING)];
        if step.shown != 0 && step.each() > jump.each() {
            *jump = step;
        }
        if step.shown != 0 && step.each() != 0 && step.omitted == 0 {
            self.shortest = Some(
                self.shortest
                    .map_or(step.each(), |least| least.min(step.each())),
            );
        }
        // Half a picture too long. The times are whole milliseconds, so no step is exact.
        let needed = self.shortest.map(|one| {
            u64::from(step.shown)
                .saturating_mul(one)
                .saturating_add(one / 2)
        });
        if step.omitted == 0 && needed.is_none_or(|needed| step.span <= needed) {
            return;
        }
        if self.losses.len() < MOST {
            self.losses.push(Loss {
                step,
                early,
                elapsed,
                longest,
            });
        } else {
            self.more = self.more.saturating_add(1);
        }
    }

    pub fn report(&self) {
        let Some((_, first)) = self.first else { return };
        let next = self.next.map_or(-1, |t| t.as_millis() as i64);
        let point = |p: Point| (p.at, p.shown, p.omitted);
        let jump = |step: Step| (step.from, step.span, step.shown, step.omitted);
        note!(
            "media: timestamps {} sampled, {} backwards, first {first} next +{next} ms, opening {:?} end {:?}, gaps {:?} {:?}",
            self.samples,
            self.backwards,
            point(self.opening),
            point(self.last),
            jump(self.jumps[0]),
            jump(self.jumps[1])
        );
        for Loss {
            step,
            early,
            elapsed,
            longest,
        } in &self.losses
        {
            let Step {
                from,
                span,
                shown,
                omitted,
            } = step;
            note!(
                "media: gap after {from} ms, {shown} shown and {omitted} left out in {span} ms, last {early} ms early, {elapsed:?} between pictures, {longest:?} longest check interval"
            );
        }
        if self.more != 0 {
            note!("media: {} further gaps", self.more);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks at a movie, each with its time in milliseconds, what is shown and what is left out.
    fn looks(at: &[(u64, u32, u32)]) -> Presentations {
        let (mut frames, mut now) = (Presentations::default(), Instant::now());
        for &(time, shown, omitted) in at {
            frames.checked_at(now);
            frames.observe(time + 1032, [shown, omitted], 30, now);
            now += Duration::from_millis(37);
        }
        frames
    }

    /// The begin, the length, and the pictures shown and left out of each loss.
    fn losses(frames: &Presentations) -> Vec<(u64, u64, u32, u32)> {
        let step = |loss: &Loss| {
            (
                loss.step.from,
                loss.step.span,
                loss.step.shown,
                loss.step.omitted,
            )
        };
        frames.losses.iter().map(step).collect()
    }

    #[test]
    fn the_opening_and_the_end_are_apart() {
        let frames = looks(&[
            (0, 1, 0),
            (41, 2, 0),
            (2958, 72, 0),
            (3150, 73, 8),
            (3983, 123, 8),
            (4000, 124, 8),
            (5983, 243, 8),
            (6333, 244, 14),
            (8958, 307, 15),
        ]);
        assert_eq!(frames.opening.at, 3983);
        assert_eq!(frames.last.at, 8958);
        assert_eq!(frames.samples, 9);
        assert_eq!(frames.next, Some(Duration::from_millis(37)));
        assert_eq!(frames.backwards, 0);
        assert_eq!(
            frames.jumps.map(|jump| (jump.from, jump.span)),
            [(2958, 192), (5983, 350)]
        );
    }

    #[test]
    fn a_time_that_goes_back_is_counted() {
        let frames = looks(&[(3990, 72, 0), (4182, 73, 8), (4165, 74, 8)]);
        assert_eq!(frames.backwards, 1);
        assert_eq!(losses(&frames), [(3990, 192, 1, 8)]);
        assert_eq!(frames.jumps[1], Step::default());
        assert_eq!(Presentations::default().first, None);
    }

    #[test]
    fn a_missing_picture_is_found_with_and_without_a_word_from_the_decoder() {
        // 24 per second in whole milliseconds, and once three between two looks.
        let mut all = vec![(0, 1, 0), (42, 2, 0), (83, 3, 0), (125, 4, 0), (250, 7, 0)];
        assert_eq!(losses(&looks(&all)), []);
        // One is in no count. Later the decoder says that it was too late with six.
        all.extend([(333, 8, 0), (375, 9, 0), (667, 10, 6), (708, 11, 6)]);
        let frames = looks(&all);
        assert_eq!(losses(&frames), [(250, 83, 1, 0), (375, 292, 1, 6)]);
        assert_eq!(frames.losses[0].early, 30);
        assert_eq!(frames.losses[0].longest, Duration::from_millis(37));
    }

    #[test]
    fn repeated_checks_of_one_picture_are_distinct_from_a_long_pause_in_checks() {
        let mut frames = Presentations::default();
        let now = Instant::now();
        let ms = |n| now + Duration::from_millis(n);
        frames.checked_at(ms(0));
        frames.observe(1032, [1, 0], 10, ms(0));
        for t in (10..=250).step_by(10) {
            frames.checked_at(ms(t));
        }
        frames.observe(1282, [2, 5], -4, ms(250));
        frames.checked_at(ms(480));
        frames.checked_at(ms(500));
        frames.observe(1532, [3, 10], 4, ms(500));
        assert_eq!(frames.losses.len(), 2);
        assert_eq!(frames.losses[0].elapsed, frames.losses[1].elapsed);
        assert_eq!(frames.losses[0].longest, Duration::from_millis(10));
        assert_eq!(frames.losses[1].longest, Duration::from_millis(230));
        frames.checked_at(ms(525));
        frames.observe(1574, [4, 11], 1, ms(525));
        assert_eq!(frames.losses[2].longest, Duration::from_millis(25));
    }

    #[test]
    fn only_the_first_losses_are_kept() {
        let steps = (1..=20).map(|i| (100 * u64::from(i), i, i));
        let frames = looks(&steps.collect::<Vec<_>>());
        assert_eq!((frames.losses.len(), frames.more), (MOST, 7));
    }
}
