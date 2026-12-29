// SPDX-License-Identifier: GPL-2.0-or-later
//! The store of earlier pictures in the picture processor. See `Plan` for the order of the changes.
//!
//! The processor compares each picture with the ones before it, to calm the grain and to put
//! interlaced pictures together. So it writes every picture into the memory and reads it back, which
//! is up to 922 MB per second in 1440p and 1130 in 4K. The TV's own decoder waits for the same
//! memory. For VP9 in 1440p, an M60-D1 needed 14.6 ms per picture with the store and 12.8 without.
//! With 60 per second there are 16.7, and such a stream has hidden pictures on top of that, so it
//! fell behind with the store and caught up without it. In 4K it was 30.2 and 26.3 ms.
//!
//! Only hard progressive VP9 movies use the short path. A camera saw both halves move with
//! this path in 1440p60. Counters alone cannot verify the picture or its cadence.
//! The processor can turn its store back on silently after a signal change. Renew the
//! store command when the picture appears and once a second while the movie needs it.
//! Before giving another source the screen, restore the person's choices. A marker
//! survives a killed Base, but goes away with the processor state on the next boot.
use crate::chip::Call;
use crate::chips::Chips;
use crate::clients::FOLDER;
use crate::look::{Level, Look};
use crate::media::Work;
use crate::memory::Shared;
use crate::note;
use crate::signal::Signal;
use lumo_line::cast::video::Code;
use std::fmt::{Display, Formatter};
use std::fs;
use std::io::Result;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Takes the address of a word. Its first byte is always 1, and the second one turns the store off.
const COMMAND: Call = Call::picture("SetCommonCmd");
const ON: u32 = 0x001;
const OFF: u32 = 0x101;

/// The store is off, or was when a base ended. The marker goes when the TV starts again, like
/// everything that the processor knows.
const MARK: &str = "noise-store-off";

/// How soon the order comes again. With the store, a movie in 1440p falls back by some 5 pictures in
/// this time, and it catches up as fast without.
const AGAIN: Duration = Duration::from_secs(1);

/// So many dots per second are no trouble for the decoder with the store: 1080p with 60 pictures.
const EASY: u64 = 1920 * 1080 * 60;

/// A movie with the signal on the screen. That can still be the last picture of the movie before, so
/// only the player knows what the decoder has to do. For VP9, the processor also takes any rate
/// for 60.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Load {
    code: Code,
    size: [u16; 2],
    rate: u32,
    signal: Signal,
    visible: bool,
}

impl Load {
    pub fn new(work: &Work, signal: Signal, visible: bool) -> Self {
        Self {
            code: work.code,
            size: work.size.unwrap_or([signal.width, signal.height]),
            rate: work.rate,
            signal,
            visible,
        }
    }

    /// Whether the decoder needs all of the memory that it can get. An M60-D1 has shown that for VP9.
    fn is_hard(&self) -> bool {
        let [width, height] = self.size.map(u64::from);
        !self.signal.interlaced
            && self.code == Code::Vp9
            && width * height * u64::from(self.rate) > EASY
    }
}

impl Display for Load {
    fn fmt(&self, f: &mut Formatter) -> std::fmt::Result {
        let [width, height] = self.size;
        write!(f, "{:?}, {width} x {height}, {}", self.code, self.rate)
    }
}

/// The filter must stop before the store goes. With only the store switched off, the
/// display loses the picture although the processor counts every frame. The short
/// processor path is needed for both halves of the panel. This has no effect on the
/// converter's latency setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Filter(Level),
    Latency(bool),
    Mark(bool),
    Store(bool),
}

/// Where to resume if a call fails. A failed call may have reached the chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Normal,
    Off,
    RestoreCover,
    RestoreStore,
    ClearMark,
    RestoreLatency,
    RestoreFilter,
}

struct Plan {
    state: State,
    load: Option<Load>,
    next: Instant,
    filter: Level,
    quick: bool,
}

impl Plan {
    fn new(marked: bool, now: Instant) -> Self {
        Self {
            state: if marked { State::Off } else { State::Normal },
            load: None,
            next: now,
            filter: Level::Off,
            quick: false,
        }
    }

    /// A seek removes the work briefly. Do not give the store back until the
    /// player has also dropped its expectation, or the next format is known.
    fn during(&self, work: Option<Load>, expected: bool) -> Option<Load> {
        if expected { work.or(self.load) } else { None }
    }

    /// A signal change can switch the store back on. Only repeat the cheap store
    /// order. Changing the latency again would hide the picture during a jump.
    fn follow(&mut self, load: Option<Load>, now: Instant, mut send: impl FnMut(Change) -> bool) {
        let load = load.filter(Load::is_hard);
        let changed = std::mem::replace(&mut self.load, load) != load;
        if !changed && now < self.next {
            return;
        }
        self.next = now + AGAIN;
        if load.is_none() || !matches!(self.state, State::Off | State::Normal) {
            self.restore(&mut send);
            return;
        }
        if self.state == State::Normal {
            self.state = State::RestoreFilter;
            if !send(Change::Filter(Level::Off)) {
                self.restore(&mut send);
                return;
            }
            self.state = State::RestoreLatency;
            if !send(Change::Latency(true)) || !send(Change::Mark(true)) {
                self.restore(&mut send);
                return;
            }
            self.state = State::Off;
        }
        if !send(Change::Store(false)) {
            self.restore(&mut send);
        }
    }

    /// The long path covers the panel while the store returns. Enabling the
    /// store clears a bit needed by the short path, so restore that choice last.
    fn restore(&mut self, mut send: impl FnMut(Change) -> bool) {
        if self.state == State::Off {
            self.state = if self.quick {
                State::RestoreStore
            } else {
                State::RestoreCover
            };
        }
        while self.state != State::Normal {
            use State::*;
            let (change, next) = match self.state {
                Normal | Off => return,
                RestoreCover => (Change::Latency(false), RestoreStore),
                RestoreStore => (Change::Store(true), ClearMark),
                ClearMark => (
                    Change::Mark(false),
                    if self.quick {
                        RestoreLatency
                    } else {
                        RestoreFilter
                    },
                ),
                RestoreLatency => (Change::Latency(self.quick), RestoreFilter),
                RestoreFilter => (Change::Filter(self.filter), Normal),
            };
            if !send(change) {
                return;
            }
            self.state = next;
        }
    }
}

pub(super) struct NoiseStore {
    word: Shared,
    plan: Plan,
}

fn file() -> PathBuf {
    [FOLDER, MARK].iter().collect()
}

fn order(chips: &Chips, word: &Shared) -> impl FnMut(Change) -> bool {
    move |change| match change {
        Change::Filter(strength) => chips.run(&Look::noise_filter(strength)),
        Change::Latency(on) => chips.run(&[Look::processor_latency(on)]),
        Change::Mark(on) => {
            let result = if on {
                fs::File::create_new(file()).map(drop)
            } else {
                fs::remove_file(file())
            };
            match result {
                Ok(()) => true,
                Err(error) if !on && error.kind() == std::io::ErrorKind::NotFound => true,
                Err(error) => {
                    note!("noise store marker: {error}");
                    false
                }
            }
        }
        Change::Store(on) => {
            word.set(0, if on { ON } else { OFF });
            chips.call(COMMAND, &[word.address()])
        }
    }
}

impl NoiseStore {
    pub fn new(chips: &Chips) -> Result<Self> {
        Ok(Self {
            word: chips.chip.shared(1)?,
            plan: Plan::new(fs::exists(file())?, Instant::now()),
        })
    }

    pub fn is_off(&self) -> bool {
        self.plan.state != State::Normal
    }

    /// Only the steps sent to the processor may change. Settings, including
    /// changes made during the movie, remain the person's own.
    pub fn for_display(&self, mut look: Look) -> Look {
        if self.is_off() {
            look.signal_noise = Level::Off;
        }
        look
    }

    pub fn follow(
        &mut self,
        chips: &Chips,
        load: Option<Load>,
        expected: bool,
        filter: Level,
        quick: bool,
    ) {
        self.plan.filter = filter;
        if !self.is_off() {
            self.plan.quick = quick;
        }
        let load = self.plan.during(load, expected);
        let before = self.is_off();
        let begin = Instant::now();
        self.plan.follow(load, begin, order(chips, &self.word));
        if self.is_off() != before {
            let time = begin.elapsed();
            match self.plan.load {
                Some(load) if self.plan.state == State::Off => {
                    note!("the noise store is off for {load}, {time:?}")
                }
                _ if !self.is_off() => note!("the noise store is on again, {time:?}"),
                _ => {}
            }
        }
    }

    pub fn give_back(&mut self, chips: &Chips) {
        self.plan.load = None;
        self.plan.restore(order(chips, &self.word));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture::OWN;

    const HD: [u16; 2] = [1920, 1080];
    const QHD: [u16; 2] = [2560, 1440];
    const UHD: [u16; 2] = [3840, 2160];
    const HARD: Load = load(Code::Vp9, QHD, 60);
    const EASY: Load = load(Code::Vp9, HD, 60);

    const fn load(code: Code, size: [u16; 2], rate: u32) -> Load {
        let signal = seen(size);
        Load {
            code,
            size,
            rate,
            signal,
            visible: false,
        }
    }

    const fn seen([width, height]: [u16; 2]) -> Signal {
        Signal {
            width,
            height,
            ..OWN
        }
    }

    #[test]
    fn only_vp9_beyond_1080p60_is_hard() {
        for (size, rate) in [
            (QHD, 50),
            (QHD, 60),
            ([2560, 1072], 60),
            (UHD, 24),
            (UHD, 25),
            (UHD, 30),
            ([3840, 1600], 24),
        ] {
            assert!(load(Code::Vp9, size, rate).is_hard(), "{size:?} {rate}");
            for code in [Code::H264, Code::Hevc, Code::Vp8] {
                assert!(!load(code, size, rate).is_hard(), "{code:?} {size:?}");
            }
        }
        for (size, rate) in [(HD, 60), (QHD, 30), ([1280, 720], 60)] {
            assert!(!load(Code::Vp9, size, rate).is_hard(), "{size:?} {rate}");
        }
    }

    #[test]
    fn the_last_picture_of_another_movie_says_nothing_about_this_one() {
        let mut work = Work {
            code: Code::Vp9,
            size: Some(HD),
            rate: 60,
        };
        assert!(!Load::new(&work, seen(QHD), false).is_hard());
        work.size = Some(QHD);
        assert!(Load::new(&work, seen(HD), false).is_hard());
        // Not every sender says it.
        work.size = None;
        assert!(Load::new(&work, seen(QHD), false).is_hard());
        assert!(!Load::new(&work, seen(HD), false).is_hard());
    }

    use Change::*;

    fn follow(plan: &mut Plan, load: Option<Load>, at: Instant) -> Vec<Change> {
        let mut calls = Vec::new();
        plan.follow(load, at, |change| {
            calls.push(change);
            true
        });
        calls
    }

    fn take() -> [Change; 4] {
        [Filter(Level::Off), Latency(true), Mark(true), Store(false)]
    }

    #[test]
    fn take_once_and_repeat_only_the_store_order_after_a_signal_or_seek() {
        let now = Instant::now();
        let mut plan = Plan::new(false, now);
        assert!(follow(&mut plan, None, now).is_empty());
        assert!(follow(&mut plan, Some(EASY), now).is_empty());
        assert_eq!(follow(&mut plan, Some(HARD), now), take());
        let visible = Load {
            visible: true,
            ..HARD
        };
        let changed = Load {
            signal: seen(UHD),
            ..visible
        };
        for load in [visible, changed] {
            assert_eq!(follow(&mut plan, Some(load), now), [Store(false)]);
            assert!(follow(&mut plan, Some(load), now + AGAIN / 2).is_empty());
        }
        assert_eq!(
            follow(&mut plan, Some(changed), now + AGAIN),
            [Store(false)]
        );
    }

    #[test]
    fn keep_the_path_over_a_seek_but_release_it_on_a_source_change_or_standby() {
        let now = Instant::now();
        let mut plan = Plan::new(false, now);
        assert_eq!(follow(&mut plan, Some(HARD), now), take());
        assert_eq!(plan.during(None, true), Some(HARD));
        assert_eq!(plan.during(Some(EASY), true), Some(EASY));
        for work in [Some(HARD), None] {
            assert_eq!(plan.during(work, false), None);
        }
        let mut calls = Vec::new();
        plan.restore(|change| {
            calls.push(change);
            true
        });
        assert_eq!(
            calls,
            [Latency(false), Store(true), Mark(false), Filter(Level::Off)]
        );
        plan.restore(|_| panic!("the store is already back"));
    }

    #[test]
    fn the_person_gets_their_latency_and_current_filter_back_in_the_right_order() {
        for next in [None, Some(EASY), Some(load(Code::Hevc, UHD, 60))] {
            for quick in [false, true] {
                let now = Instant::now();
                let mut plan = Plan::new(false, now);
                plan.quick = quick;
                assert_eq!(follow(&mut plan, Some(HARD), now), take());
                plan.filter = Level::High;
                let expected = if quick {
                    [Store(true), Mark(false), Latency(true), Filter(Level::High)]
                } else {
                    [
                        Latency(false),
                        Store(true),
                        Mark(false),
                        Filter(Level::High),
                    ]
                };
                assert_eq!(follow(&mut plan, next, now), expected);
                assert!(follow(&mut plan, next, now + AGAIN).is_empty());
                assert_eq!(plan.state, State::Normal);
            }
        }
    }

    #[test]
    fn never_switch_off_if_the_filter_latency_or_marker_failed() {
        for failed in take() {
            let now = Instant::now();
            let mut plan = Plan::new(false, now);
            plan.filter = Level::Low;
            let mut calls = Vec::new();
            plan.follow(Some(HARD), now, |change| {
                calls.push(change);
                failed != change
            });
            assert_eq!(plan.state, State::Normal, "{failed:?}");
            assert_eq!(calls.contains(&Store(false)), failed == Store(false));
            assert_eq!(calls.contains(&Store(true)), failed == Store(false));
            assert_eq!(calls.last(), Some(&Filter(Level::Low)));
            assert!(follow(&mut plan, Some(HARD), now).is_empty());
            assert_eq!(follow(&mut plan, Some(HARD), now + AGAIN), take());
        }
    }

    #[test]
    fn an_interrupted_return_starts_with_the_unfinished_order() {
        for quick in [true, false] {
            let expected = if quick {
                [
                    Store(true),
                    Mark(false),
                    Latency(true),
                    Filter(Level::Medium),
                ]
            } else {
                [
                    Latency(false),
                    Store(true),
                    Mark(false),
                    Filter(Level::Medium),
                ]
            };
            for (i, failed) in expected.iter().enumerate() {
                let now = Instant::now();
                let mut plan = Plan::new(true, now);
                plan.quick = quick;
                plan.filter = Level::Medium;
                let mut calls = Vec::new();
                plan.follow(None, now, |change| {
                    calls.push(change);
                    *failed != change
                });
                assert_eq!(calls, expected[..=i]);
                assert!(follow(&mut plan, None, now + AGAIN / 2).is_empty());
                assert_eq!(follow(&mut plan, None, now + AGAIN), expected[i..]);
                assert_eq!(plan.state, State::Normal);
            }
        }
    }

    #[test]
    fn no_order_for_an_unmarked_start_or_an_interlaced_picture() {
        let now = Instant::now();
        let mut plan = Plan::new(false, now);
        let signal = Signal {
            interlaced: true,
            ..HARD.signal
        };
        let load = Load { signal, ..HARD };
        plan.restore(|_| panic!("no store after a cold start"));
        assert!(follow(&mut plan, Some(load), now).is_empty());
    }
}
