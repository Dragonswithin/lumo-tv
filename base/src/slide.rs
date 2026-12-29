// SPDX-License-Identifier: GPL-2.0-or-later
//! A whole picture that pushes another one off the screen.
//!
//! The frames of the screen layer lie one below the other in the screen memory, and the
//! layer can begin at any of their rows. So if the new picture is in the frame beside the
//! old one, the screen only has to move from the one to the other. No pixel is written for
//! that, which makes it the only movement of the whole screen that comes with every picture
//! of the panel.
//!
//! If one of the two pictures is empty and the other has something only in its lowest rows,
//! the screen moves just by so many `rows`. The rest of the way would show nothing.
//!
//! `Slide` says at which row the screen is at a time. `turn` begins one: a thread writes the
//! new picture, from the edge that comes first, and the screen follows it. On the TV, the
//! thread needs about 60 ms and the whole slide 280 ms, so nobody has to wait for it. `go_on`
//! shows each further picture, and what changes on the canvas until the end is written where
//! it is seen. A slide can turn back or go on to a third picture on its way.
//!
//! `Layer` owns the slide and is the `Panel` for it. `Frames` knows what has to be written.
use crate::HEIGHT;
use crate::canvas::Canvas;
use crate::crew::go_first;
use crate::frames::{Frames, MIDDLE};
use crate::motion::Glide;
use std::io::{ErrorKind, Result};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{Builder, scope, sleep};
use std::time::{Duration, Instant};

/// A little longer than a page of the menu takes, because the way is longer.
const LENGTH: Duration = Duration::from_millis(280);

/// The same if only some rows move, because their way is shorter.
const FEW: Duration = Duration::from_millis(200);

/// How long the screen sleeps before it looks again whether enough rows are ready.
const SHORT: Duration = Duration::from_micros(500);

/// The edge of the screen where a new picture comes in. The old one leaves at the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Above,
    Below,
}

/// The way of the screen from one frame to the one beside it.
#[derive(Clone, Copy, Debug)]
pub struct Slide {
    side: Side,
    /// The first row on the screen, counted through all frames: at the beginning, now and at
    /// the end.
    from: usize,
    row: usize,
    to: usize,
    /// Where the movement ends. From there, nobody sees the step to `to`.
    last: usize,
    way: Glide,
}

impl Slide {
    /// Begin at the row `from`, where the screen is, on the way to the frame that begins at
    /// the row `to`. The first picture of the movement is the one that is drawn for `now`.
    ///
    /// With less than `HEIGHT` `rows`, one of the two pictures has to be empty. The other one,
    /// which comes from below or goes there, has something only in so many of its lowest rows.
    pub fn new(from: usize, to: usize, rows: usize, now: Instant) -> Self {
        let length = if rows < HEIGHT { FEW } else { LENGTH };
        let mut way = Glide::new(0.0, length);
        way.toward(1.0, now);
        let (side, last) = if to > from {
            (Side::Below, to)
        } else {
            (Side::Above, to + HEIGHT - rows)
        };
        Self {
            side,
            from,
            row: from,
            to,
            last,
            way,
        }
    }

    /// How many rows of the new picture have to be ready for the picture of this time.
    pub fn needs(&mut self, now: Instant) -> usize {
        let row = self.wanted(now);
        HEIGHT.saturating_sub(row.abs_diff(self.to))
    }

    /// Go on to this time, as far as rows of the new picture are `ready`. They count from the
    /// edge that comes first. Returns the first row on the screen.
    pub fn follow(&mut self, now: Instant, ready: usize) -> usize {
        let (wanted, hidden) = (self.wanted(now), HEIGHT.saturating_sub(ready));
        // It never turns back, not even if there are fewer rows than on the screen already.
        self.row = match self.side {
            Side::Below => wanted.min(self.to - hidden.min(self.to)).max(self.row),
            Side::Above => wanted.max(self.to + hidden).min(self.row),
        };
        if self.row == self.last && hidden == 0 {
            self.row = self.to;
        }
        self.row
    }

    fn wanted(&mut self, now: Instant) -> usize {
        let way = self.way.toward(1.0, now) * self.from.abs_diff(self.last) as f32;
        let way = way.round() as usize;
        match self.side {
            Side::Below => self.from + way,
            Side::Above => self.from - way,
        }
    }

    /// Whether the new picture has taken the whole screen.
    pub fn is_over(&self) -> bool {
        self.row == self.to
    }

    /// Whether more of the new picture is on the screen than of the old one, so that a key
    /// is meant for the new one.
    pub fn is_mostly_there(&self) -> bool {
        self.row.abs_diff(self.to) < HEIGHT / 2
    }
}

/// The way from the frames to the eyes.
pub(crate) trait Panel {
    /// Sleep until the panel shows what it got last, so that nobody sees the other frames.
    fn free(&mut self);

    /// Begin the next picture of a movement. Returns the time to draw it for.
    fn next(&mut self) -> Instant;

    /// Preparation up to the first picture, and any later wait for
    /// the writer. A picture whose rows are ready needs no sample.
    fn prepared(&mut self, _elapsed: Duration) {}
    fn waited(&mut self, _elapsed: Duration) {}

    /// Let the screen begin at this row of all frames from the next picture on. `goes_on` is
    /// whether another one follows at once.
    fn show(&mut self, row: usize, goes_on: bool) -> Result<()>;
}

/// Begin to bring in the canvas from one side. This ends when all of it is in its frame.
/// `slide` is the last one, if it is still on its way, and becomes the new one, also if the
/// panel fails. For `rows` see `Slide::new`.
pub(crate) fn turn(
    slide: &mut Option<Slide>,
    (side, rows): (Side, usize),
    canvas: &mut Canvas,
    frames: &mut Frames,
    panel: &mut impl Panel,
) -> Result<()> {
    panel.free();
    let mut row = slide
        .take()
        .map_or(frames.shown * HEIGHT, |slide| slide.row);
    let frame = loop {
        // Leave the blank middle frame to a short chooser. For a whole
        // page start from its identical copy, without an extra exchange.
        if side == Side::Below && rows == HEIGHT && row == 0 && frames.can_skip_middle() {
            break MIDDLE + 1;
        }
        // From a slide on its way, this is the frame that it comes from, or a third one.
        if let Some(frame) = frames.beside(side) {
            break frame;
        }
        // There is none at this side of the last frame. The middle one has to show the same
        // picture first.
        if row != frames.shown * HEIGHT {
            panel.show(frames.shown * HEIGHT, true)?;
            panel.free();
        }
        frames.copy_to_middle();
        row = MIDDLE * HEIGHT;
        panel.show(row, true)?;
        panel.free();
        frames.shown = MIDDLE;
    };
    let to = frame * HEIGHT;
    if side == Side::Below && row == frames.shown * HEIGHT {
        // Nobody sees this step, because there is nothing in the rows that it leaves out.
        row = to - rows;
    }
    let mut time = panel.next();
    let mut way = Slide::new(row, to, rows, time);
    let ready = AtomicUsize::new(0);
    let began = Instant::now();
    let mut writer = frames.begin(frame, side, canvas);
    // Beginning a frame consumes its list of missing rows. Even if
    // the exchange fails, finish the writer and repair any lost rows
    // before letting the next refresh use this frame.
    let mut shown = Ok(());
    let written: Result<_> = match writer.write(way.needs(time), &ready) {
        Ok(()) => scope(|scope| {
            let write = || {
                let _ = go_first();
                writer.write(HEIGHT, &ready)
            };
            let thread = Builder::new().name("slide".into());
            let thread = thread.spawn_scoped(scope, write)?;
            panel.prepared(began.elapsed());
            loop {
                let needs = way.needs(time);
                if ready.load(Ordering::Acquire) < needs && !thread.is_finished() {
                    let start = Instant::now();
                    while ready.load(Ordering::Acquire) < needs && !thread.is_finished() {
                        sleep(SHORT);
                    }
                    panel.waited(start.elapsed());
                }
                let is_written = thread.is_finished();
                way.follow(time, ready.load(Ordering::Acquire));
                shown = panel.show(way.row, !way.is_over());
                if is_written || shown.is_err() {
                    let gone = |_| Err(ErrorKind::BrokenPipe.into());
                    return Ok(thread.join().unwrap_or_else(gone));
                }
                time = panel.next();
            }
        }),
        failed => Ok(failed),
    };
    let written = written.unwrap_or_else(|error| {
        // The worker could not start. Complete its part here and
        // leave the slide ready to try the exchange on the next draw.
        shown = Err(error);
        writer.write(HEIGHT, &ready)
    });
    *slide = Some(way);
    if let Err(error) = written {
        frames.repeat(canvas, &error);
    }
    shown?;
    slide.take_if(|way| way.is_over());
    Ok(())
}

/// Show the next picture of a slide, drawn for this time.
pub(crate) fn go_on(
    slide: &mut Option<Slide>,
    time: Instant,
    canvas: &mut Canvas,
    frames: &mut Frames,
    panel: &mut impl Panel,
) -> Result<()> {
    if let Some(way) = slide {
        frames.follow(canvas);
        way.follow(time, HEIGHT);
        panel.show(way.row, !way.is_over())?;
    }
    slide.take_if(|way| way.is_over());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WIDTH;
    use crate::area::Area;
    use crate::frames::COUNT;
    use crate::frames::tests::{frames, paint, pixels, refuse, rows_from};
    use crate::refresh::PICTURE;
    use std::fs::File;
    use std::sync::LazyLock;

    /// A slide of the whole screen.
    fn whole(from: usize, to: usize, now: Instant) -> Slide {
        Slide::new(from, to, HEIGHT, now)
    }

    fn turn(
        slide: &mut Option<Slide>,
        side: Side,
        canvas: &mut Canvas,
        frames: &mut Frames,
        eyes: &mut Eyes,
    ) -> Result<()> {
        super::turn(slide, (side, HEIGHT), canvas, frames, eyes)
    }

    /// The rows of all pictures until the end, with so many more rows ready in each.
    fn rows(mut slide: Slide, start: Instant, ready: impl Fn(usize) -> usize) -> Vec<usize> {
        let mut rows = Vec::new();
        for picture in 0.. {
            let now = start + PICTURE * picture as u32;
            rows.push(slide.follow(now, ready(picture).min(HEIGHT)));
            if slide.is_over() {
                return rows;
            }
            assert!(picture < 60, "{rows:?}");
        }
        unreachable!()
    }

    #[test]
    fn it_starts_fast_and_arrives_slowly_on_both_ways() {
        let now = Instant::now();
        let down = rows(whole(HEIGHT, 2 * HEIGHT, now), now, |_| HEIGHT);
        let up = rows(whole(HEIGHT, 0, now), now, |_| HEIGHT);
        // The same way in the other direction.
        let mirrored: Vec<_> = up.iter().map(|row| 2 * HEIGHT - row).collect();
        assert_eq!(down, mirrored);
        let steps: Vec<_> = down.windows(2).map(|two| two[1] - two[0]).collect();
        assert!(steps.iter().rev().is_sorted(), "{steps:?}");
        assert!(down[0] > HEIGHT && *down.last().unwrap() == 2 * HEIGHT);
        // The last pixel is there a little before the end of the way.
        let length = PICTURE * down.len() as u32;
        assert!(length > LENGTH - 2 * PICTURE && length < LENGTH + PICTURE);
    }

    #[test]
    fn no_row_is_seen_before_it_is_ready() {
        let now = Instant::now();
        for (from, to) in [(HEIGHT, 2 * HEIGHT), (HEIGHT, 0), (2 * HEIGHT, HEIGHT)] {
            for speed in [40, 150, 540] {
                let ready = |picture| picture * speed;
                let all = rows(whole(from, to, now), now, ready);
                for (picture, row) in all.iter().enumerate() {
                    let seen = HEIGHT - row.abs_diff(to);
                    assert!(seen <= ready(picture), "{picture}: {seen}");
                }
                let ways: Vec<_> = all.iter().map(|row| row.abs_diff(from)).collect();
                assert!(ways.is_sorted(), "{ways:?}");
            }
        }
    }

    #[test]
    fn it_needs_as_many_rows_as_the_next_picture_shows() {
        let now = Instant::now();
        let mut slide = whole(HEIGHT, 2 * HEIGHT, now);
        for picture in 0..5 {
            let now = now + PICTURE * picture;
            let needs = slide.needs(now);
            assert_eq!(slide.follow(now, needs) - HEIGHT, needs);
            assert_eq!(slide.follow(now, needs), slide.follow(now, HEIGHT));
        }
    }

    #[test]
    fn it_can_turn_back_from_everywhere() {
        let now = Instant::now();
        for picture in 1..12 {
            let mut slide = whole(HEIGHT, 2 * HEIGHT, now);
            let later = now + PICTURE * picture;
            let row = slide.follow(later, HEIGHT);
            let mut back = whole(row, HEIGHT, later);
            assert_eq!(back.side, Side::Above);
            // Nothing is ready yet, so it stays, although most of the old picture is there.
            assert_eq!(back.follow(later, 0), row);
            let all = rows(back, later, |_| HEIGHT);
            assert!(all[0] < row && all.iter().rev().is_sorted());
            assert_eq!(*all.last().unwrap(), HEIGHT);
        }
    }

    #[test]
    fn a_key_counts_for_the_picture_that_takes_more_of_the_screen() {
        let now = Instant::now();
        let mut slide = whole(HEIGHT, 0, now);
        assert!(!slide.is_mostly_there());
        while slide.row > HEIGHT / 2 {
            assert!(!slide.is_mostly_there());
            slide.follow(now + LENGTH, HEIGHT - slide.row + 100);
        }
        assert!(slide.is_mostly_there());
    }

    static PICTURES: LazyLock<Vec<Vec<u32>>> = LazyLock::new(|| {
        let mut canvas = Canvas::new();
        let mut picture = |number| {
            paint(&mut canvas, number);
            canvas.pixels()
        };
        (0..4).map(&mut picture).collect()
    });

    /// Eyes that look at every row of every picture. The pictures come from `paint`, so each
    /// row tells where it belongs.
    struct Eyes<'a> {
        memory: &'a File,
        now: Instant,
        is_free: bool,
        /// For each picture, how many rows of which one there were, from above.
        seen: Vec<Vec<(u32, usize)>>,
        goes_on: bool,
        /// The panel refuses this picture, counted from now.
        refused: Option<usize>,
    }

    impl Panel for Eyes<'_> {
        fn free(&mut self) {
            self.is_free = true;
        }

        fn next(&mut self) -> Instant {
            self.now += PICTURE;
            self.now
        }

        fn show(&mut self, row: usize, goes_on: bool) -> Result<()> {
            assert!(
                self.is_free,
                "somebody has written what the panel still shows"
            );
            if let Some(left) = &mut self.refused {
                if *left == 0 {
                    self.refused = None;
                    return Err(ErrorKind::Other.into());
                }
                *left -= 1;
            }
            // The writer may be behind by a few rows only. So this has to be quick.
            let screen = rows_from(self.memory, row);
            let mut parts: Vec<(u32, usize)> = Vec::new();
            let mut expected = 0;
            for row in screen.chunks(WIDTH) {
                let (picture, y) = (row[0] >> 16 & 0xff, (row[0] & 0xffff) as usize);
                let whole = PICTURES[picture as usize].chunks(WIDTH).nth(y).unwrap();
                let half = ..WIDTH / 2;
                assert!(row[half] == whole[half], "row {y} is not ready: {parts:?}");
                // A picture only ends at its edge.
                match parts.last_mut() {
                    Some((last, count)) if *last == picture && y == expected => *count += 1,
                    before => {
                        assert!(
                            before.is_none() || (expected, y) == (HEIGHT, 0),
                            "{parts:?}"
                        );
                        parts.push((picture, 1));
                    }
                }
                expected = y + 1;
            }
            self.seen.push(parts);
            (self.goes_on, self.now) = (goes_on, self.now + PICTURE);
            Ok(())
        }
    }

    /// Frames at rest with picture 1 in one of them, and eyes that look at it.
    fn begin<'a>(memory: &'a File, frames: &mut Frames, shown: usize) -> (Canvas, Eyes<'a>) {
        let mut canvas = Canvas::new();
        paint(&mut canvas, 1);
        // Every frame gets it.
        for frame in 0..COUNT {
            frames.shown = frame;
            frames.follow(&mut canvas);
        }
        frames.shown = shown;
        let eyes = Eyes {
            memory,
            now: Instant::now(),
            is_free: false,
            seen: Vec::new(),
            goes_on: false,
            refused: None,
        };
        (canvas, eyes)
    }

    /// Show so many pictures of a slide, or all until its end.
    fn go(
        slide: &mut Option<Slide>,
        canvas: &mut Canvas,
        frames: &mut Frames,
        eyes: &mut Eyes,
        count: usize,
    ) {
        for _ in 0..count {
            if slide.is_none() {
                return;
            }
            let time = eyes.next();
            go_on(slide, time, canvas, frames, eyes).unwrap();
        }
    }

    /// How many rows of a picture were on the screen in each picture of the panel.
    fn rows_of(eyes: &Eyes, picture: u32) -> Vec<usize> {
        let count = |parts: &Vec<(u32, usize)>| {
            let of_it = parts.iter().filter(|(number, _)| *number == picture);
            of_it.map(|(_, count)| count).sum()
        };
        eyes.seen.iter().map(count).collect()
    }

    #[test]
    fn a_picture_pushes_the_old_one_away_from_every_frame() {
        for by_call in [false, true] {
            for shown in 0..COUNT {
                for side in [Side::Above, Side::Below] {
                    let (memory, mut frames) = frames(by_call);
                    let (mut canvas, mut eyes) = begin(&memory, &mut frames, shown);
                    let mut slide = None;
                    paint(&mut canvas, 2);
                    turn(&mut slide, side, &mut canvas, &mut frames, &mut eyes).unwrap();
                    // On a busy computer the writer may need the whole way.
                    assert_eq!(slide.is_some(), eyes.goes_on);
                    go(&mut slide, &mut canvas, &mut frames, &mut eyes, 40);
                    assert!(slide.is_none() && !eyes.goes_on);
                    // From an edge, the middle one shows the old picture first.
                    let all = rows_of(&eyes, 2);
                    let first = all.iter().position(|rows| *rows > 0).unwrap();
                    let is_at_edge = shown == if side == Side::Above { 0 } else { 2 };
                    assert_eq!(first, usize::from(is_at_edge));
                    assert!(all.is_sorted() && *all.last().unwrap() == HEIGHT, "{all:?}");
                    // The very first one has moved by a whole step already.
                    let mut way = whole(0, HEIGHT, eyes.now);
                    assert_eq!(all[first], way.needs(eyes.now));
                    let above = eyes.seen[first + 1][0].0;
                    assert_eq!(above, if side == Side::Above { 2 } else { 1 });
                    assert!(pixels(&memory, frames.shown) == canvas.pixels());
                }
            }
        }
    }

    #[test]
    fn it_turns_back_or_goes_on_to_a_third_picture_without_a_jump() {
        for pictures in [0, 1, 3, 6] {
            for (shown, sides) in [
                (MIDDLE, [Side::Below, Side::Above]),
                (MIDDLE, [Side::Above, Side::Below]),
                (0, [Side::Below, Side::Below]),
                (2, [Side::Above, Side::Above]),
            ] {
                let (memory, mut frames) = frames(true);
                let (mut canvas, mut eyes) = begin(&memory, &mut frames, shown);
                let mut slide = None;
                paint(&mut canvas, 2);
                turn(&mut slide, sides[0], &mut canvas, &mut frames, &mut eyes).unwrap();
                go(&mut slide, &mut canvas, &mut frames, &mut eyes, pictures);
                let before = rows_of(&eyes, 1);
                let goes_back = sides[0] != sides[1];
                paint(&mut canvas, if goes_back { 1 } else { 3 });
                turn(&mut slide, sides[1], &mut canvas, &mut frames, &mut eyes).unwrap();
                go(&mut slide, &mut canvas, &mut frames, &mut eyes, 40);
                assert!(slide.is_none() && pixels(&memory, frames.shown) == canvas.pixels());
                let after = &rows_of(&eyes, 1)[before.len() - 1..];
                assert!(before.iter().rev().is_sorted());
                if goes_back {
                    assert!(
                        after.is_sorted() && *after.last().unwrap() == HEIGHT,
                        "{after:?}"
                    );
                } else {
                    assert!(after.iter().rev().is_sorted() && *after.last().unwrap() == 0);
                    assert_eq!(eyes.seen.last().unwrap()[..], [(3, HEIGHT)]);
                }
            }
        }
    }

    #[test]
    fn what_changes_on_the_way_is_there_with_the_next_picture() {
        let (memory, mut frames) = frames(true);
        let (mut canvas, mut eyes) = begin(&memory, &mut frames, MIDDLE);
        paint(&mut canvas, 2);
        // All of the new picture is ready, so the rest of the way is left.
        eyes.free();
        let (frame, ready) = (frames.beside(Side::Below).unwrap(), AtomicUsize::new(0));
        let mut writer = frames.begin(frame, Side::Below, &mut canvas);
        writer.write(HEIGHT, &ready).unwrap();
        let mut slide = Some(whole(MIDDLE * HEIGHT, frame * HEIGHT, eyes.now));
        for step in 0..3 {
            canvas.paint(Area::new(1200, 200 * step, 50, 90), |_, _| 0xffff_ffff);
            go(&mut slide, &mut canvas, &mut frames, &mut eyes, 1);
            assert!(slide.is_some() && pixels(&memory, frames.shown) == canvas.pixels());
        }
    }

    #[test]
    fn a_failed_exchange_does_not_hide_a_late_write_failure() {
        for side in [Side::Below, Side::Above] {
            let (memory, mut frames) = frames(true);
            let (mut canvas, mut eyes) = begin(&memory, &mut frames, MIDDLE);
            let mut slide = None;
            // A change in the middle leaves the leading rows identical.
            // Only the background writer will have to make a driver call.
            canvas.paint(Area::new(120, 530, 250, 24), |_, _| 0xffff_ffff);
            eyes.refused = Some(0);
            refuse(&mut frames);
            let result = turn(&mut slide, side, &mut canvas, &mut frames, &mut eyes);
            assert_eq!(result.unwrap_err().kind(), ErrorKind::Other);
            assert!(slide.is_some());
            assert!(pixels(&memory, frames.shown) == canvas.pixels());
        }
    }

    #[test]
    fn it_goes_on_after_a_failure() {
        for by_call in [false, true] {
            for refused in 0..3 {
                let (memory, mut frames) = frames(by_call);
                let (mut canvas, mut eyes) = begin(&memory, &mut frames, MIDDLE);
                let mut slide = None;
                paint(&mut canvas, 2);
                // The panel refuses a picture, and the driver every call.
                eyes.refused = Some(refused);
                refuse(&mut frames);
                let begun = turn(&mut slide, Side::Above, &mut canvas, &mut frames, &mut eyes);
                assert!(slide.is_some());
                for _ in 0..40 {
                    let time = eyes.next();
                    _ = go_on(&mut slide, time, &mut canvas, &mut frames, &mut eyes);
                }
                assert!(eyes.refused.is_none(), "{begun:?}");
                assert!(slide.is_none() && pixels(&memory, frames.shown) == canvas.pixels());
                assert_eq!(eyes.seen.last().unwrap()[..], [(2, HEIGHT)]);
            }
        }
    }

    /// Only the lowest rows of a picture have something.
    const LOW: usize = 330;

    /// Eyes that see how many rows a picture like that is below its place. It is always whole,
    /// and there is nothing above it.
    struct Low<'a> {
        memory: &'a File,
        picture: Vec<u32>,
        now: Instant,
        seen: Vec<usize>,
    }

    impl Panel for Low<'_> {
        fn free(&mut self) {}

        fn next(&mut self) -> Instant {
            self.now += PICTURE;
            self.now
        }

        fn show(&mut self, row: usize, _: bool) -> Result<()> {
            let screen = rows_from(self.memory, row);
            let first = screen.iter().position(|pixel| *pixel != 0);
            let gone = first.map_or(LOW, |first| first / WIDTH - (HEIGHT - LOW));
            let (above, rest) = screen.split_at(gone * WIDTH);
            assert!(above.iter().all(|pixel| *pixel == 0) && *rest == self.picture[..rest.len()]);
            self.seen.push(gone);
            Ok(())
        }
    }

    #[test]
    fn a_low_picture_comes_and_goes_with_only_its_rows() {
        for shown in 0..COUNT {
            for turns_after in [40, 0, 2, 5] {
                let (memory, mut frames) = frames(true);
                let mut canvas = Canvas::new();
                for frame in 0..COUNT {
                    frames.shown = frame;
                    frames.follow(&mut canvas);
                }
                frames.shown = shown;
                let place = Area::new(0, (HEIGHT - LOW) as i32, WIDTH as i32, LOW as i32);
                let paint =
                    |canvas: &mut Canvas| canvas.paint(place, |x, y| (x + y * 7 + 1) as u32);
                paint(&mut canvas);
                let mut eyes = Low {
                    memory: &memory,
                    picture: canvas.pixels(),
                    now: Instant::now(),
                    seen: Vec::new(),
                };
                let mut slide = None;
                let mut go = |side, pictures, canvas: &mut Canvas, eyes: &mut Low| {
                    super::turn(&mut slide, (side, LOW), canvas, &mut frames, eyes).unwrap();
                    for _ in 0..pictures {
                        let time = eyes.next();
                        go_on(&mut slide, time, canvas, &mut frames, eyes).unwrap();
                    }
                    (slide.is_none(), std::mem::take(&mut eyes.seen))
                };
                let (is_over, came) = go(Side::Below, turns_after, &mut canvas, &mut eyes);
                assert!(came.iter().rev().is_sorted(), "{came:?}");
                assert_eq!(is_over, came.last() == Some(&0));
                canvas.clear(place);
                let (is_over, went) = go(Side::Above, 40, &mut canvas, &mut eyes);
                assert!(is_over && went.last() == Some(&LOW), "{went:?}");
                // It goes on from where it is, though from an edge the middle frame first shows
                // the same picture.
                let all: Vec<_> = came.iter().chain(&went).copied().collect();
                let steps = all.windows(2).map(|two| two[0].abs_diff(two[1]));
                assert!(steps.max() < Some(LOW / 3), "{all:?}");
                assert!(all.len() < 3 * 13, "{all:?}");
                paint(&mut canvas);
                let (is_over, came) = go(Side::Below, 40, &mut canvas, &mut eyes);
                assert!(
                    is_over && came.last() == Some(&0) && came[0] > LOW / 2,
                    "{came:?}"
                );
            }
        }
    }
}
