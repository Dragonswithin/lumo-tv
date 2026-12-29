// SPDX-License-Identifier: GPL-2.0-or-later
//! For which picture of the panel each picture of a movement is.
//!
//! A movement looks even if the panel gets a new picture every time, each drawn for the
//! moment when people see it. Two frames of the layer take turns for that. The new picture
//! can only be written when the panel has stopped showing the old one, and it has to be ready before
//! the panel takes the next one. The driver could wait for the panel, but it answers up to
//! 10 ms late, and until then nobody else can use it. This leaves less than 7 ms that are
//! sure, too little for a menu that slides in.
//!
//! So `Pace` goes by the panel's clock, see `Refresh`. It draws the next picture while the
//! panel shows the last one, begins to write as soon as the other frame is free, and hands
//! it over without a wait. This way nearly all of the 16.7 ms are there for the work. Only
//! the last picture of a movement still waits for the driver, which checks the clock.
//!
//! If a second picture of the same movement comes too late, plan on two refreshes per
//! picture until one finishes within a single refresh. A late picture moves the time of all
//! others, so the movement still ends when it should.
//!
//! `Screen` asks with `begin` which time to draw and tells with `drawn` whether anything
//! still moves. `Layer` calls `free` before it writes, `turn` before an exchange and `taken`
//! after it. Nothing here knows what is on the screen, and only `free` and `turn` sleep.
use crate::clock::kernel;
use crate::refresh::{Exchange, Moment, PICTURE, Refresh, pictures};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// A frame is free so long after the panel has taken the next picture.
const AFTER: Duration = Duration::from_micros(300);
/// The panel has to get a picture so long before it takes it.
const BEFORE: Duration = Duration::from_micros(700);
/// How many pictures of one movement may come too late.
const LATE: u32 = 1;

/// The picture that is being drawn, or was drawn last.
#[derive(Clone, Copy, Debug)]
struct Drawn {
    begun: Instant,
    /// Time reserved for the panel to release the other buffer.
    waiting: Duration,
    time: Instant,
    /// How many pictures of the panel after the last one it should be seen. 0 is the first
    /// one of a movement, which comes as soon as it can.
    count: u32,
    is_last: bool,
}

/// A single operation spanning most of four 60 Hz refreshes.
pub(crate) const STALL: Duration = Duration::from_millis(60);

/// Costs of one kind of screen work. Durations are in microseconds.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cost {
    pub(crate) count: i64,
    pub(crate) total: i64,
    pub(crate) worst: i64,
    pub(crate) stalls: i64,
}

impl Cost {
    pub(crate) fn add(&mut self, duration: Duration) {
        let us = i64::try_from(duration.as_micros()).unwrap_or(i64::MAX);
        self.count = self.count.saturating_add(1);
        self.total = self.total.saturating_add(us);
        self.worst = self.worst.max(us);
        if duration >= STALL {
            self.stalls = self.stalls.saturating_add(1);
        }
    }
}

/// Time between consecutive CPU pictures in one movement. Keep
/// planned holds separate from missed deadlines. No frame history.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CanvasTimes {
    pub(crate) one: Work,
    pub(crate) held: Work,
    pub(crate) late: Work,
    pub(crate) long: Work,
}

/// Totals in microseconds. Separate a blocking last exchange from
/// an immediate one. Their budgets are quite different.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Work {
    pub(crate) count: i64,
    pub(crate) between: i64,
    pub(crate) paint: i64,
    pub(crate) free: i64,
    pub(crate) write: i64,
    pub(crate) slot: i64,
    pub(crate) post: i64,
    pub(crate) sync: i64,
    pub(crate) zero: i64,
    pub(crate) unknown: i64,
}

pub(crate) struct CanvasFrame {
    pub(crate) painted: Instant,
    /// End of the comparison and packing that ran before the wait.
    pub(crate) compared: Instant,
    pub(crate) writable: Instant,
    pub(crate) ready: Instant,
    /// Where the caller ran just after drawing, before it could sleep.
    pub(crate) core: i32,
}

impl CanvasTimes {
    fn add(&mut self, count: u32, last: Instant, drawn: Drawn, frame: CanvasFrame, end: &Exchange) {
        let work = match count {
            0 => return,
            1 => &mut self.one,
            2 if drawn.count >= 2 => &mut self.held,
            2 => &mut self.late,
            _ => &mut self.long,
        };
        let mut from = last;
        let mut until = |to: Instant| {
            let passed = to.saturating_duration_since(from).as_micros();
            from = from.max(to);
            i64::try_from(passed).unwrap_or(i64::MAX)
        };
        work.count += 1;
        work.between += until(drawn.begun);
        work.paint += until(frame.painted);
        work.write += until(frame.compared);
        work.free += until(frame.writable);
        work.write += until(frame.ready);
        work.slot += until(end.call);
        if end.sleeps.is_some() {
            work.sync += until(end.back);
        } else {
            work.post += until(end.back);
        }
        work.zero += i64::from(frame.core == 0);
        work.unknown += i64::from(frame.core < 0);
    }
}

/// A driver call that asks to wait for a refresh has a different
/// budget from a simple post. Neither includes waiting for new rows.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SlideTimes {
    /// Rows initialized in complete bands before the first use.
    pub(crate) cleared_rows: i64,
    pub(crate) preview: Cost,
    pub(crate) prepare: Cost,
    pub(crate) rows: Cost,
    pub(crate) post: Cost,
    pub(crate) sync: Cost,
}

impl SlideTimes {
    pub(crate) fn exchange(&mut self, waits: bool, elapsed: Duration) {
        if waits {
            self.sync.add(elapsed);
        } else {
            self.post.add(elapsed);
        }
    }
}

/// How even all movements have been since the start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Steps {
    /// Pictures that came one, two or more pictures of the panel after the one before.
    pub(crate) one: i64,
    pub(crate) two: i64,
    pub(crate) more: i64,
    /// Those that came after another time than the one before them in the same movement.
    pub(crate) uneven: i64,
    /// Those that came later than they should.
    pub(crate) late: i64,
}

/// What there is to report about the panel.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Panel {
    /// When it takes the last picture that it got, or has taken it, if that is known well.
    pub(crate) last: Option<Moment>,
    /// How many exchanges have contradicted that.
    pub(crate) doubts: i64,
    pub(crate) steps: Steps,
    pub(crate) slide: SlideTimes,
    pub(crate) canvas: CanvasTimes,
}

/// The movement on the screen, and the clock of the panel.
#[derive(Debug, Default)]
pub struct Pace {
    pub(crate) refresh: Refresh,
    /// When the frame that is not on the screen can be written, if the driver has not said
    /// that already.
    free: Option<Instant>,
    /// The time that the last picture of this movement was drawn for, if it came in time.
    shown: Option<Instant>,
    /// After how many pictures of the panel it came, if it was not the first one.
    last: Option<u32>,
    /// How many came too late.
    late: u32,
    drawn: Option<Drawn>,
    canvas_back: Option<Instant>,
    steps: Steps,
    pub(crate) slide: SlideTimes,
    pub(crate) canvas: CanvasTimes,
}

impl Pace {
    /// Begin a picture. Returns the time to draw it for, which is one picture of the panel
    /// before it is seen. It never goes back.
    pub fn begin(&mut self, now: Instant) -> Instant {
        if let Some(ahead) = kernel::ahead() {
            self.refresh.correct(ahead);
        }
        let before = self.drawn;
        if before.is_none_or(|before| before.is_last) {
            (self.shown, self.last, self.late) = (None, None, 0);
            self.canvas_back = None;
            self.refresh.rested(now);
        }
        let (time, count) = match self.shown {
            Some(shown) => {
                let each = if self.late > LATE { 2 } else { 1 };
                let count = self.refresh.next(now).max(each);
                (shown + pictures(count), count)
            }
            None => (before.map_or(now, |before| now.max(before.time)), 0),
        };
        self.drawn = Some(Drawn {
            begun: now,
            waiting: Duration::ZERO,
            time,
            count,
            is_last: true,
        });
        time
    }

    /// The time that `begin` has given to the picture that is being drawn.
    pub(crate) fn time(&self) -> Instant {
        self.drawn.map_or_else(Instant::now, |drawn| drawn.time)
    }

    /// Another picture follows this one, whatever the view has said, and both take no work.
    /// `Slide` moves the screen like this.
    pub(crate) fn go_on(&mut self) {
        self.late = 0;
        if let Some(drawn) = &mut self.drawn {
            drawn.is_last = false;
        }
    }

    /// The picture is drawn. `next` is when the view wants to draw again, counted like the
    /// time from `begin`. Returns the same moment on the clock of the system.
    pub fn drawn(&mut self, next: Option<Instant>) -> Option<Instant> {
        let Some(drawn) = &mut self.drawn else {
            return next;
        };
        drawn.is_last = next.is_none_or(|next| next > drawn.time + PICTURE);
        next.map(|next| drawn.begun + next.saturating_duration_since(drawn.time))
    }

    pub(crate) fn panel(&self) -> Panel {
        Panel {
            last: self.refresh.sure(),
            doubts: self.refresh.doubts,
            steps: self.steps,
            slide: self.slide,
            canvas: self.canvas,
        }
    }

    /// Is there time to prepare a write without touching the layer?
    pub(crate) fn busy(&self, now: Instant) -> bool {
        self.free.is_some_and(|free| now < free)
    }

    /// Sleep until nobody sees the other frame any more.
    pub(crate) fn free(&mut self) {
        let wait = self.until_free(Instant::now());
        if !wait.is_zero() {
            sleep(wait);
        }
    }

    /// Count work and scheduling delays against the single-refresh
    /// budget. Exclude only the wait we actually asked for.
    fn until_free(&mut self, now: Instant) -> Duration {
        let wait = self
            .free
            .take()
            .map_or(Duration::ZERO, |free| free.saturating_duration_since(now));
        if let Some(drawn) = &mut self.drawn {
            drawn.waiting += wait;
        }
        wait
    }

    /// Everything is ready for the exchange. Sleep until it is sure for which picture of
    /// the panel it comes. Returns whether the driver has to wait until that is taken.
    pub(crate) fn turn(&mut self) -> bool {
        let now = Instant::now();
        let (turn, waits) = self.plan(now);
        sleep(turn.saturating_duration_since(now));
        waits
    }

    /// The same for a picture that is ready `now`, with the time of the exchange.
    fn plan(&mut self, now: Instant) -> (Instant, bool) {
        let Some(last) = self.refresh.sure() else {
            return (now, true);
        };
        let planned = self.drawn.map_or(1, |drawn| drawn.count.max(1));
        // A picture drawn for two refreshes keeps its planned slot.
        // If the work fits in one and the earlier slot was available,
        // the next picture can try the normal rate again.
        let earliest = last.after(now + BEFORE);
        if self.late > LATE
            && earliest <= 1
            && self.drawn.is_some_and(|drawn| {
                drawn.count == 2
                    && now
                        .saturating_duration_since(drawn.begun)
                        .saturating_sub(drawn.waiting)
                        + BEFORE
                        + AFTER
                        < PICTURE
            })
        {
            self.late = 0;
        }
        let count = earliest.max(planned);
        let turn = last.later(count - 1).to + AFTER;
        (turn.max(now), self.drawn.is_none_or(|drawn| drawn.is_last))
    }

    /// Whether the driver has to wait if another frame gets the picture that is on the screen
    /// already. Nobody sees that, so only the clock counts.
    pub(crate) fn is_unsure(&self) -> bool {
        self.refresh.sure().is_none()
    }

    /// The panel has got that picture, see `taken`. Returns how many pictures after the last
    /// one it comes.
    pub(crate) fn repeated(&mut self, exchange: &Exchange) -> u32 {
        self.canvas_back = None;
        if exchange.sleeps.is_some() {
            self.free = None;
            self.refresh.seen(exchange)
        } else {
            let count = self.refresh.passed(exchange.back);
            self.free = self.refresh.taken_by().map(|taken| taken + AFTER);
            count
        }
    }

    /// Only ordinary canvas replacements have a paint and a write
    /// interval. Slides, shared graphics buffers and rest exchanges
    /// break the sequence. So does the end of a movement.
    pub(crate) fn canvas_taken(&mut self, frame: CanvasFrame, end: &Exchange) {
        let previous = self.canvas_back;
        let count = self.taken(end);
        if let (Some(last), Some(drawn)) = (previous, self.drawn)
            && drawn.count != 0
        {
            self.canvas.add(count, last, drawn, frame, end);
        }
        self.canvas_back = Some(end.back);
    }

    /// The panel has got a new picture, or gets it soon if this exchange has not waited.
    pub(crate) fn taken(&mut self, exchange: &Exchange) -> u32 {
        let was_sure = self.refresh.sure().is_some();
        let count = self.repeated(exchange);
        let Some(drawn) = self.drawn else {
            return 0;
        };
        let Some(shown) = self.shown else {
            self.shown = Some(drawn.time);
            return 0;
        };
        self.shown = Some(shown + pictures(count));
        let steps = &mut self.steps;
        match count {
            // The other path of the graphics can replace a picture that nobody has seen.
            0 => return 0,
            1 => steps.one += 1,
            2 => steps.two += 1,
            _ => steps.more += 1,
        }
        steps.uneven += i64::from(self.last.is_some_and(|last| last != count));
        self.last = Some(count);
        if count > drawn.count {
            steps.late += 1;
            // As long as the driver has to wait, one of them says little.
            self.late += u32::from(was_sure);
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refresh::tests::Panel;

    /// Draws a movement of `length`. `work` is how long each picture takes to draw and to
    /// write. Returns the numbers of the panel's pictures and the time that each of them was
    /// drawn for.
    fn movement(
        pace: &mut Pace,
        panel: &Panel,
        mut now: Instant,
        length: Duration,
        work: impl Fn(usize) -> [f32; 2],
    ) -> Vec<(u32, Instant)> {
        let mut pictures: Vec<(u32, Instant)> = Vec::new();
        let begin = now;
        loop {
            let time = pace.begin(now);
            let [draw, write] = work(pictures.len()).map(ms);
            now += draw;
            let moves = time < begin + length;
            let next = pace.drawn(moves.then_some(time));
            now += pace.until_free(now);
            if let Some((number, _)) = pictures.last() {
                assert!(now > panel.picture(*number), "the panel still shows it");
            }
            now += write;
            let (call, waits) = pace.plan(now);
            let (number, exchange) = panel.exchange(call, waits);
            pace.taken(&exchange);
            pictures.push((number, time));
            now = exchange.back;
            if next.is_none() {
                return pictures;
            }
        }
    }

    fn gaps(pictures: &[(u32, Instant)]) -> Vec<u32> {
        pictures.windows(2).map(|two| two[1].0 - two[0].0).collect()
    }

    const LENGTH: Duration = Duration::from_millis(240);

    fn ms(time: f32) -> Duration {
        Duration::from_secs_f32(time / 1e3)
    }

    /// Panels whose clock is known from some earlier pictures, and the time after them.
    fn known() -> impl Iterator<Item = (Panel, Pace, Instant)> {
        (0..40).map(|shift| {
            let panel = Panel::new(417 * shift, 1_251 * shift);
            let mut pace = Pace {
                refresh: panel.known(),
                ..Pace::default()
            };
            let mut now = panel.start;
            for _ in 0..40 {
                movement(&mut pace, &panel, now, Duration::ZERO, |_| [1.0, 1.0]);
                now += Duration::from_micros(1_370_137);
            }
            assert!(pace.refresh.sure().is_some());
            pace.steps = Steps::default();
            (panel, pace, now)
        })
    }

    #[test]
    fn a_menu_comes_with_every_picture_of_the_panel() {
        // Most of the time is for the work, however it is divided.
        for work in [[0.3, 0.8], [5.0, 9.5], [9.0, 6.0], [3.0, 11.5], [1.0, 13.0]] {
            for (panel, mut pace, now) in known() {
                let pictures = movement(&mut pace, &panel, now, LENGTH, |_| work);
                assert!(gaps(&pictures).iter().all(|gap| *gap == 1), "{pictures:?}");
                assert_eq!((pace.steps.uneven, pace.steps.late), (0, 0));
                assert!(pictures.len() >= 14);
                // The time goes on with the panel, not with the work.
                for two in pictures.windows(2) {
                    assert!((two[1].1 - two[0].1).abs_diff(PICTURE) < ms(0.001));
                }
            }
        }
    }

    #[test]
    fn it_does_so_after_a_night_and_after_a_slow_first_picture() {
        for (panel, mut pace, now) in known() {
            let now = now + Duration::from_secs(16 * 3_600);
            let work = |number| [if number == 0 { 40.0 } else { 4.0 }, 9.0];
            let pictures = movement(&mut pace, &panel, now, LENGTH, work);
            assert!(gaps(&pictures).iter().all(|gap| *gap == 1), "{pictures:?}");
            assert_eq!(pictures[0].1, now);
        }
    }

    /// The clock is less sure then, so the driver may have to wait again.
    #[test]
    fn nobody_sees_a_half_written_picture_however_long_nothing_has_moved() {
        for minutes in (0..3_000).step_by(37) {
            for (panel, mut pace, now) in known() {
                let now = now + Duration::from_secs(minutes * 60);
                // `movement` checks that the panel has left a frame before it is written.
                let pictures = movement(&mut pace, &panel, now, LENGTH, |_| [2.0, 4.0]);
                let gaps = gaps(&pictures);
                assert!(gaps[4..].iter().all(|gap| *gap == 1), "{minutes} {gaps:?}");
                assert_eq!(pace.refresh.doubts, 0);
            }
        }
    }

    #[test]
    fn too_much_work_comes_with_every_second_one() {
        for work in [[8.0, 10.5], [14.0, 9.0], [2.0, 17.0]] {
            for (panel, mut pace, now) in known() {
                let pictures = movement(&mut pace, &panel, now, LENGTH, |_| work);
                let gaps = gaps(&pictures);
                // It takes a few to find out. They are drawn ahead, so at first the time
                // that is missing adds up.
                let even = gaps.iter().rev().take_while(|gap| **gap == 2).count();
                assert!(even >= 3 && pace.steps.late <= 2, "{work:?} {gaps:?}");
                let (first, last) = (pictures[0], pictures[pictures.len() - 1]);
                let passed = super::pictures(last.0 - first.0);
                assert!((last.1 - first.1).abs_diff(passed) <= PICTURE);
            }
        }
    }

    #[test]
    fn canvas_work_separates_late_frames_from_planned_holds() {
        let last = Instant::now();
        let at = |us| last + Duration::from_micros(us);
        let mut times = CanvasTimes::default();
        let mut take = |count, intended, core, sleeps: Option<u32>| {
            let drawn = Drawn {
                begun: at(9),
                time: at(10),
                waiting: Duration::ZERO,
                count: intended,
                is_last: sleeps.is_some(),
            };
            let frame = CanvasFrame {
                painted: at(20),
                compared: at(26),
                writable: at(36),
                ready: at(44),
                core,
            };
            let end = Exchange {
                call: at(46),
                back: at(52),
                sleeps,
            };
            times.add(count, last, drawn, frame, &end);
        };
        take(0, 1, -1, None);
        take(1, 1, 0, None);
        take(2, 1, 3, Some(1));
        take(2, 2, -1, None);
        take(3, 2, 2, None);
        let immediate = Work {
            count: 1,
            between: 9,
            paint: 11,
            free: 10,
            write: 14,
            slot: 2,
            post: 6,
            ..Work::default()
        };
        assert_eq!(
            times.one,
            Work {
                zero: 1,
                ..immediate
            }
        );
        assert_eq!(
            times.held,
            Work {
                unknown: 1,
                ..immediate
            }
        );
        assert_eq!(
            times.late,
            Work {
                sync: 6,
                post: 0,
                ..immediate
            }
        );
        assert_eq!(times.long, immediate);
    }

    #[test]
    fn a_short_burst_of_work_does_not_slow_the_rest_of_a_movement() {
        for (panel, mut pace, now) in known() {
            let work = |number| match number {
                1 | 2 => [28.0, 6.0],
                _ => [3.0, 3.0],
            };
            let pictures = movement(&mut pace, &panel, now, LENGTH, work);
            let gaps = gaps(&pictures);
            assert!(gaps.iter().filter(|gap| **gap > 1).count() >= 2, "{gaps:?}");
            let single = gaps.iter().rev().take_while(|gap| **gap == 1).count();
            assert!(single >= 4, "{gaps:?}");
            let (first, last) = (pictures[0], pictures[pictures.len() - 1]);
            let passed = super::pictures(last.0 - first.0);
            assert!((last.1 - first.1).abs_diff(passed) <= PICTURE);
        }
    }

    #[test]
    fn one_late_picture_is_made_up_for() {
        for (panel, mut pace, now) in known() {
            // The sixth one is held up, for example by another program.
            let work = |number| [if number == 5 { 38.0 } else { 3.0 }, 3.0];
            let pictures = movement(&mut pace, &panel, now, LENGTH, work);
            assert_eq!(pace.steps.late, 1);
            let gaps = gaps(&pictures);
            let others = gaps.iter().filter(|gap| **gap != 1).count();
            assert_eq!(others, 1, "{gaps:?}");
            let (first, last) = (pictures[0], pictures[pictures.len() - 1]);
            let passed = super::pictures(last.0 - first.0);
            assert!((last.1 - first.1).abs_diff(passed) < ms(0.001));
        }
    }

    /// Somebody who moves the screen itself has no work, so nothing has to go slower, and the
    /// same picture from another frame is no step of a movement.
    #[test]
    fn a_slide_comes_with_every_picture_even_after_late_ones() {
        for (panel, mut pace, mut now) in known() {
            let mut numbers = Vec::new();
            for picture in 0..18 {
                let time = pace.begin(now);
                // The first ones are held up by the new page.
                now += ms(if (1..4).contains(&picture) { 25.0 } else { 0.2 });
                assert_eq!(pace.drawn(None), None);
                assert_eq!(pace.time(), time);
                if picture < 17 {
                    pace.go_on();
                }
                let (call, waits) = pace.plan(now);
                assert_eq!(waits, picture == 17, "only the last one waits");
                let (number, exchange) = panel.exchange(call, waits);
                pace.taken(&exchange);
                numbers.push(number);
                now = exchange.back;
            }
            let gaps: Vec<_> = numbers.windows(2).map(|two| two[1] - two[0]).collect();
            assert!(gaps[4..].iter().all(|gap| *gap == 1), "{gaps:?}");

            let steps = pace.steps;
            assert!(!pace.is_unsure());
            let (_, exchange) = panel.exchange(now, false);
            assert_eq!(pace.repeated(&exchange), 1);
            assert_eq!(pace.steps, steps);
            // Its frame is free when the panel has taken the other one.
            let taken = panel.picture(numbers[17] + 1);
            assert!(
                pace.free
                    .is_some_and(|free| free > taken && free < taken + ms(5.0))
            );
        }
    }

    /// The first pictures of all find the clock of the panel out.
    #[test]
    fn an_unknown_clock_is_known_after_a_few_pictures() {
        for shift in 0..40 {
            let panel = Panel::new(417 * shift, 1_251 * shift);
            let mut pace = Pace {
                refresh: panel.known(),
                ..Pace::default()
            };
            let work = |_| [2.0, 4.0];
            let pictures = movement(&mut pace, &panel, panel.start, LENGTH, work);
            let gaps = gaps(&pictures);
            assert!(gaps[3..].iter().all(|gap| *gap == 1), "{gaps:?}");
            assert_eq!(pace.refresh.doubts, 0);
        }
    }

    #[test]
    fn the_view_gets_its_time_and_the_loop_the_one_of_the_system() {
        let (panel, mut pace, now) = known().next().unwrap();
        let first = pace.begin(now);
        assert_eq!(first, now);
        assert_eq!(pace.drawn(Some(first)), Some(now));
        let (call, waits) = pace.plan(now + ms(3.0));
        assert!(!waits);
        let (_, exchange) = panel.exchange(call, waits);
        pace.taken(&exchange);
        let back = exchange.back;
        // The panel has not even taken the first one, and the next one is already drawn.
        let time = pace.begin(back);
        assert_eq!(time, first + pictures(1));
        assert_eq!(pace.drawn(Some(time + ms(5.0))), Some(back + ms(5.0)));
        // Nothing moves any more, so the driver tells when it is taken.
        pace.begin(back + ms(5.0));
        assert_eq!(pace.drawn(None), None);
        assert!(pace.plan(back + ms(7.0)).1);
        // The time of the next movement does not go back.
        let late = pace.begin(back);
        assert!(late >= time && late < time + ms(40.0));
    }
}
