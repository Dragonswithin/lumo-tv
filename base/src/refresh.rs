// SPDX-License-Identifier: GPL-2.0-or-later
//! When the panel takes its pictures of the menu layer.
//!
//! It takes one every 16.7 ms and never at another time, whatever the input sends. The
//! pixels of the layer and the clock of the system come from the same crystal: on the TV,
//! no difference between the two was found, to a part in a hundred million. So whoever
//! knows one of these moments knows them all for a day.
//!
//! Only the driver can tell one. An exchange of the frames can wait until the panel has
//! taken the new one, but the driver looks only at the ticks of the system, 10 ms apart, and
//! sleeps in between. So each of these exchanges tells between which two moments it was.
//! `Refresh` keeps what they have in common. The ticks and the panel do not go together, so
//! that becomes less and less: 3.5 ms after three exchanges in a row, and below 1 ms after
//! some movements.
//!
//! If an exchange contradicts that, the driver has to wait again until some others agree.
//! The layer may have been set up anew. `Pace` owns a `Refresh` and tells it of each
//! `Exchange`. Nothing here sleeps or talks to the driver.
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

/// From one picture of the panel to the next, in whole nanoseconds.
pub(crate) const PICTURE: Duration = Duration::from_nanos(16_681_481);
/// From one tick of the system to the next.
const TICK: Duration = Duration::from_millis(10);
/// How exactly the times of the ticks are known.
const SLACK: Duration = Duration::from_micros(200);
/// A moment that is known to this, by so many exchanges that agree, can do without the driver.
const SURE: Duration = Duration::from_millis(4);
const AGREE: u32 = 3;
/// Usually an exchange takes less than 30 ms. After more than this, the driver may have given
/// up, and nobody knows whether the panel has taken the picture.
const LONG: Duration = Duration::from_millis(45);
/// The two clocks differ by less than a part in this many. That is twice as much as two looks
/// at the TV leave open, ten minutes apart.
const DRIFT: u32 = 1 << 26;
/// `pictures` is this exact.
const ROUND: Duration = Duration::from_nanos(1);

/// The time of so many pictures of the panel. `PICTURE` alone would be wrong by 0.1 ms after
/// an hour: the layer has 1126 lines with 2200 pixels at 148.5 MHz.
pub(crate) fn pictures(count: u32) -> Duration {
    Duration::from_nanos(u64::from(count).saturating_mul(24_772_000_000) / 1_485)
}

/// A moment at which the panel takes a picture. It is somewhere between these two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Moment {
    pub(crate) from: Instant,
    pub(crate) to: Instant,
}

impl Moment {
    /// The one `count` pictures later.
    pub(crate) fn later(self, count: u32) -> Self {
        let passed = pictures(count);
        let open = passed / DRIFT + ROUND;
        Self {
            from: self.from + passed - open,
            to: self.to + passed + open,
        }
    }

    /// How many pictures later the first one is that surely comes after `time`.
    pub(crate) fn after(self, time: Instant) -> u32 {
        let mut count = whole(time.saturating_duration_since(self.from));
        while self.later(count).from < time {
            count += 1;
        }
        count
    }

    pub(crate) fn middle(self) -> Instant {
        self.from + self.width() / 2
    }

    pub(crate) fn width(self) -> Duration {
        self.to - self.from
    }

    fn common(self, other: Self) -> Option<Self> {
        let (from, to) = (self.from.max(other.from), self.to.min(other.to));
        (from <= to).then_some(Self { from, to })
    }
}

/// What an exchange of the frames can tell about the panel.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Exchange {
    /// When it began, and when it ended.
    pub(crate) call: Instant,
    pub(crate) back: Instant,
    /// How often the driver went to sleep until the panel had taken the new picture. `None`
    /// if it did not wait for that.
    pub(crate) sleeps: Option<u32>,
}

/// How many whole pictures of the panel there are in this time.
fn whole(time: Duration) -> u32 {
    let count = time.as_nanos() * 1_485 / 24_772_000_000;
    u32::try_from(count).unwrap_or(u32::MAX / 2)
}

/// What is known about the panel's clock.
#[derive(Debug, Default)]
pub(crate) struct Refresh {
    /// One of the ticks of the system.
    tick: Option<Instant>,
    /// When the panel takes the last picture that it got, or has taken it.
    last: Option<Moment>,
    /// How many exchanges in a row agree about that. 0 means that the last one contradicts all
    /// before it.
    agree: u32,
    /// How many have done so since the start.
    pub(crate) doubts: i64,
    /// See `correct`.
    ahead: Option<i64>,
}

impl Refresh {
    /// Learn at which times the system ticks.
    pub(crate) fn ticks(&mut self, tick: Instant) {
        self.tick = Some(tick);
    }

    /// When the panel takes the last picture that it got, or has taken it. `None` as long as
    /// that is not known well enough to do without the driver.
    pub(crate) fn sure(&self) -> Option<Moment> {
        self.last
            .filter(|last| self.agree >= AGREE && last.width() <= SURE)
    }

    /// The latest moment at which the panel takes the last picture that it got. This is right
    /// even if nobody is `sure` of more.
    pub(crate) fn taken_by(&self) -> Option<Instant> {
        self.last.map(|last| last.to)
    }

    /// Nothing has moved until `now`, so the panel has taken the last picture again and again.
    /// The longer that was, the less exactly its clock is known.
    pub(crate) fn rested(&mut self, now: Instant) {
        self.last = self.last.map(|last| {
            let count = whole(now.saturating_duration_since(last.to));
            last.later(count)
        });
    }

    /// How many pictures after the last one the panel takes one that is ready at `time`, as
    /// far as anybody knows.
    pub(crate) fn next(&self, time: Instant) -> u32 {
        self.last.map_or(1, |last| {
            let middle = last.middle();
            whole(time.saturating_duration_since(middle)) + u32::from(time >= middle)
        })
    }

    /// The system evens out the time of day by a clock that runs a little faster or slower,
    /// and `Instant` follows it. The panel does not. `ahead` is by how many nanoseconds the
    /// steady clock of the chip is ahead of `Instant` now, as exactly as that is known. What
    /// was right before and still can be right does not change.
    pub(crate) fn correct(&mut self, ahead: RangeInclusive<i64>) {
        let (least, most) = ahead.into_inner();
        let before = self.ahead.unwrap_or(least.midpoint(most));
        let ahead = before.clamp(least, most);
        self.ahead = Some(ahead);
        let moved = |time: Instant| {
            let by = Duration::from_nanos(before.abs_diff(ahead));
            if ahead < before { time + by } else { time - by }
        };
        self.last = self.last.map(|last| Moment {
            from: moved(last.from),
            to: moved(last.to),
        });
    }

    /// The panel has got a new picture, and nobody has waited until it took it. `back` is the
    /// end of the exchange. Returns how many pictures after the last one it comes.
    pub(crate) fn passed(&mut self, back: Instant) -> u32 {
        let Some(last) = self.last else {
            return 1;
        };
        let count = last.after(back);
        self.last = Some(last.later(count));
        count
    }

    /// The same for an exchange that has waited. This is what tells the time of the panel.
    pub(crate) fn seen(&mut self, exchange: &Exchange) -> u32 {
        let seen = self.alone(exchange);
        // Without any sleep there was nothing to wait for. Either the panel has taken the picture
        // that quickly, or it does not show the layer.
        let is_sure = exchange.sleeps != Some(0) && exchange.back - exchange.call <= LONG;
        let Some(last) = self.last else {
            if is_sure {
                (self.last, self.agree) = (Some(seen), 1);
            }
            return 1;
        };
        // The panel takes the first picture after the call. Which one this is may be open.
        let near = whole(exchange.call.saturating_duration_since(last.to));
        let fits = |count| Some((count, last.later(count).common(seen)?));
        let fitting = (near.saturating_sub(1)..near + 3)
            .rev()
            .filter_map(fits)
            .max_by_key(|(_, moment)| moment.width());
        if let Some((count, moment)) = fitting {
            self.last = Some(moment);
            self.agree = self.agree.saturating_add(is_sure.into());
            return count;
        }
        if !is_sure {
            return self.passed(exchange.back);
        }
        let passed = seen.middle().saturating_duration_since(last.middle());
        let count = whole(passed + PICTURE / 2).max(1);
        self.doubts += 1;
        // Once can be an accident. The next one shows who is right.
        (self.last, self.agree) = if self.agree == 0 {
            (Some(seen), 1)
        } else {
            (Some(last.later(count)), 0)
        };
        count
    }

    /// All that one exchange tells by itself.
    fn alone(&self, exchange: &Exchange) -> Moment {
        let Exchange { call, back, sleeps } = *exchange;
        let looked = self.tick.and_then(|tick| {
            let ticks = |time: Instant| {
                let passed = time.saturating_duration_since(tick);
                (passed.as_nanos() / TICK.as_nanos()) as u32
            };
            let last = ticks(back + SLACK);
            // A busy system wakes the driver late, and often at a tick, too. But if it has
            // slept once for each tick, it has looked at all of them. So at the one before the
            // last, the panel still had the old picture.
            let has_looked = sleeps == Some(last - ticks(call));
            has_looked.then(|| tick + TICK * last.saturating_sub(1) - SLACK)
        });
        Moment {
            from: looked.map_or(call, |looked| looked.max(call)),
            to: back,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A panel with its driver, in a time of their own, so that no test has to wait.
    pub(crate) struct Panel {
        pub(crate) start: Instant,
        /// When the panel takes its first picture, and when the system ticks first.
        pub(crate) first: Duration,
        pub(crate) tick: Duration,
        /// How many parts in a billion the panel is slower than it should be.
        pub(crate) slower: u32,
    }

    impl Panel {
        pub(crate) fn new(first: u32, tick: u32) -> Self {
            Self {
                start: Instant::now() + Duration::from_secs(1),
                first: Duration::from_micros(first.into()),
                tick: Duration::from_micros((tick % 10_000).into()),
                slower: 0,
            }
        }

        pub(crate) fn picture(&self, number: u32) -> Instant {
            let time = pictures(number);
            let slower = time.as_nanos() as u64 / 1_000_000 * u64::from(self.slower) / 1_000;
            self.start + self.first + time + Duration::from_nanos(slower)
        }

        /// An exchange at `call`, and the number of the picture that it is for.
        pub(crate) fn exchange(&self, call: Instant, waits: bool) -> (u32, Exchange) {
            self.held_up(call, waits, Duration::ZERO)
        }

        /// The same if the driver wakes up so much later than it wants to.
        fn held_up(&self, call: Instant, waits: bool, late: Duration) -> (u32, Exchange) {
            let near = whole(call.saturating_duration_since(self.start));
            let near = near.saturating_sub(3);
            let number = (near..).find(|number| self.picture(*number) > call);
            let number = number.unwrap();
            let mut exchange = Exchange {
                call,
                back: call + Duration::from_micros(40),
                sleeps: None,
            };
            if waits {
                // It looks, and sleeps until the next tick as long as the picture is not taken.
                let first = self.start + self.tick - TICK;
                let mut sleeps = 0;
                while exchange.back < self.picture(number) {
                    let passed = exchange.back.saturating_duration_since(first);
                    let ticks = (passed.as_nanos() / TICK.as_nanos()) as u32;
                    exchange.back = first + TICK * (ticks + 1) + Duration::from_micros(70) + late;
                    sleeps += 1;
                }
                exchange.sleeps = Some(sleeps);
            }
            (number, exchange)
        }

        pub(crate) fn known(&self) -> Refresh {
            let mut refresh = Refresh::default();
            refresh.ticks(self.start + self.tick - TICK);
            refresh
        }
    }

    fn ms(time: f32) -> Duration {
        Duration::from_secs_f32(time / 1e3)
    }

    /// Where the panel starts and where the ticks do.
    fn panels() -> impl Iterator<Item = Panel> {
        (0..40).map(|shift| Panel::new(417 * shift, 1_251 * shift))
    }

    /// Exchange the frames at some times and check that the panel's moments are known.
    fn follow(panel: &Panel, refresh: &mut Refresh, times: impl Iterator<Item = Instant>) {
        let mut before = None;
        for call in times {
            let (number, exchange) = panel.exchange(call, true);
            let count = refresh.seen(&exchange);
            assert!(before.is_none_or(|before| before + count == number));
            let last = refresh.last.unwrap();
            let taken = panel.picture(number);
            assert!(last.from <= taken && taken <= last.to, "{last:?} {taken:?}");
            before = Some(number);
        }
    }

    #[test]
    fn a_few_pictures_in_a_row_are_enough() {
        for panel in panels() {
            let mut refresh = panel.known();
            let mut now = panel.start;
            let mut waited = 0;
            while refresh.sure().is_none() {
                follow(&panel, &mut refresh, [now].into_iter());
                now = panel.exchange(now, true).1.back;
                waited += 1;
            }
            // It takes one more if a tick came just before the driver looked first.
            assert!((3..=4).contains(&waited), "{waited}");
        }
    }

    #[test]
    fn it_gets_better_with_every_movement() {
        for panel in panels() {
            let mut refresh = panel.known();
            // Somebody presses a key now and then.
            let times = (0..60).map(|n| panel.start + Duration::from_micros(1_370_137) * n);
            follow(&panel, &mut refresh, times);
            let last = refresh.sure().unwrap();
            assert!(last.width() < ms(1.0), "{:?}", last.width());
            assert_eq!(refresh.doubts, 0);
        }
    }

    #[test]
    fn it_is_still_known_after_a_night() {
        for mut panel in panels() {
            // More than the measurement on the TV leaves open.
            panel.slower = 10;
            let mut refresh = panel.known();
            let times = (0..60).map(|n| panel.start + Duration::from_micros(1_370_137) * n);
            follow(&panel, &mut refresh, times);
            let last = refresh.sure().unwrap();
            let now = panel.start + Duration::from_secs(16 * 3_600);
            let next = last.later(last.after(now));
            let (number, _) = panel.exchange(now, false);
            assert!(next.width() < SURE);
            let taken = panel.picture(number);
            // Near the call it can be the one after that.
            let taken = [taken, panel.picture(number + 1)];
            assert!(
                taken
                    .iter()
                    .any(|time| next.from <= *time && *time <= next.to)
            );
        }
    }

    /// Also if that takes until the next tick, as it does when others keep the system busy.
    #[test]
    fn an_exchange_that_was_held_up_tells_only_what_is_sure() {
        for late in [0.4, 3.0, 9.8, 9.93, 10.0, 12.0, 20.0, 27.0] {
            for panel in panels() {
                for call in [0.0, 2.7, 9.9, 14.2].map(|time| panel.start + ms(time)) {
                    let mut refresh = panel.known();
                    let (number, exchange) = panel.held_up(call, true, ms(late));
                    refresh.seen(&exchange);
                    let last = refresh.last.unwrap();
                    let taken = panel.picture(number);
                    assert!(
                        last.from <= taken && taken <= last.to,
                        "{late} {exchange:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn one_accident_changes_nothing_and_two_change_everything() {
        for mut panel in panels() {
            let mut refresh = panel.known();
            let times = (0..60).map(|n| panel.start + Duration::from_micros(1_370_137) * n);
            follow(&panel, &mut refresh, times);
            let mut now = panel.start + Duration::from_secs(100);
            let known = refresh.sure().unwrap();
            // Between two pictures of the panel, nobody can say that it has taken one.
            let next = known.later(known.after(now));
            refresh.seen(&Exchange {
                call: next.from - ms(12.0),
                back: next.from - ms(2.0),
                sleeps: Some(1),
            });
            assert_eq!((refresh.sure(), refresh.doubts), (None, 1));
            now = next.to + ms(1.0);
            for _ in 0..AGREE {
                assert_eq!(refresh.sure(), None);
                follow(&panel, &mut refresh, [now].into_iter());
                now += Duration::from_micros(1_370_137);
            }
            assert!(refresh.sure().is_some_and(|last| last.width() < ms(1.1)));
            // Now the layer is set up again.
            panel.first += ms(8.0);
            let mut waited = 0;
            while waited < 2 || refresh.sure().is_none() {
                let (number, exchange) = panel.exchange(now, true);
                refresh.seen(&exchange);
                waited += 1;
                assert!(waited < 12);
                if let Some(last) = refresh.sure().filter(|_| waited > 2) {
                    let taken = panel.picture(number);
                    assert!(last.from <= taken && taken <= last.to);
                }
                now = exchange.back;
            }
        }
    }

    #[test]
    fn a_hidden_layer_and_a_driver_that_gives_up_tell_nothing() {
        for panel in panels() {
            let mut refresh = panel.known();
            let tells = |refresh: &mut Refresh, time: f32, sleeps| {
                refresh.seen(&Exchange {
                    call: panel.start,
                    back: panel.start + ms(time),
                    sleeps: Some(sleeps),
                })
            };
            assert_eq!(tells(&mut refresh, 0.1, 0), 1);
            assert_eq!(tells(&mut refresh, 60.1, 6), 1);
            assert_eq!(refresh.last, None);
            let times = (0..9).map(|n| panel.start + Duration::from_micros(370_137) * n);
            follow(&panel, &mut refresh, times);
            let known = refresh.sure().unwrap();
            // It goes on to count from what it knows.
            let count = tells(&mut refresh, 3_100.1, 6);
            assert_eq!(refresh.sure(), Some(known.later(count)));
            let call = known.later(count + 9).to + ms(3.0);
            let count = refresh.seen(&Exchange {
                call,
                back: call + ms(0.1),
                sleeps: Some(0),
            });
            assert_eq!((count, refresh.doubts), (10, 0));
        }
    }

    #[test]
    fn the_time_of_day_does_not_move_the_panel() {
        let panel = Panel::new(3_000, 0);
        let mut refresh = panel.known();
        refresh.correct(4_999_000..=5_001_000);
        follow(&panel, &mut refresh, [panel.start].into_iter());
        let before = refresh.last.unwrap();
        // Something came between two looks at the clocks. That moves nothing.
        for ahead in [4_990_000..=5_000_100, 4_999_900..=5_080_000] {
            refresh.correct(ahead);
            assert_eq!(refresh.last, Some(before));
        }
        // The clock of the system went back by 2 ms, so everything comes earlier on it.
        refresh.correct(7_000_000..=7_002_000);
        assert_eq!(refresh.last.unwrap().from, before.from - ms(2.0));
        refresh.correct(4_998_000..=5_000_000);
        assert_eq!(refresh.last, Some(before));
    }

    #[test]
    fn without_a_wait_the_next_sure_picture_counts() {
        let panel = Panel::new(9_000, 2_000);
        let mut refresh = panel.known();
        let times = (0..60).map(|n| panel.start + Duration::from_micros(1_370_137) * n);
        follow(&panel, &mut refresh, times);
        let last = refresh.sure().unwrap();
        for (back, count) in [
            (last.to, 1),
            (last.later(1).from, 1),
            (last.later(1).from + Duration::from_nanos(1), 2),
            (last.later(7).to, 8),
        ] {
            let mut refresh = Refresh {
                last: Some(last),
                ..Refresh::default()
            };
            assert_eq!(refresh.passed(back), count);
            assert_eq!(refresh.last, Some(last.later(count)));
        }
    }
}
