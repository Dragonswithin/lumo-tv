// SPDX-License-Identifier: GPL-2.0-or-later
//! The screen memory with the three frames of the layer, and what is in them.
//!
//! The screen memory has no cache, and there are two ways to write into it:
//!
//! - Single stores into this program's own mapping. The processor waits for each of them,
//!   so only the pixels that have changed are written, two at a time.
//! - Calls of the driver's `write`. In the driver's own mapping, stores can queue up, but
//!   every call takes a while. So blocks that have not changed are only left out where
//!   there are several of them side by side.
//!
//! Which way is faster depends on the memory, so `Frames::new` tries both and keeps to the
//! better one. If the driver refuses a call later, the stores take over. For a large part
//! of the screen, one processor alone may still need longer than the TV shows a picture.
//! Then the `crew` shares the rows.
//!
//! The screen memory is never read. A copy of each frame in ordinary memory tells what is
//! in it, and `prepare` writes only where the canvas is different. Two of the frames take
//! turns, so each one also has to catch up on the picture that only the other one got.
//! After the last picture of a movement, that waits until nothing is new.
//!
//! The frames lie one below the other. At rest, the middle one normally has room for a
//! slide at each side. Initially, an empty input can show the upper one and leave the
//! middle blank for Input and the lower one for Settings. A `Writer` fills the new
//! picture row by row while the first part of it is on the screen
//! already. What such a frame had before stays known, so a page that comes back costs only
//! what is different.
use crate::area::Rows;
use crate::canvas::Canvas;
use crate::crew::share;
use crate::note;
use crate::raster::{BLOCK, Raster, Row};
use crate::slide::Side;
use crate::{HEIGHT, WIDTH};
use std::cell::RefCell;
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::ops::Range;
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::ptr::{NonNull, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The size of a frame in bytes.
pub const FRAME: usize = WIDTH * HEIGHT * 4;
/// How many there are, and the one that has another one at both sides.
pub const COUNT: usize = 3;
pub const MIDDLE: usize = 1;
/// How many rows are written to find out which way is faster.
const TRIED: usize = 64;
/// How many pixels a call writes then: about as many as a row of the menu has.
const PIECE: usize = WIDTH / 3;

/// Two pixels in the mapping. They can only be written, and both at once, because 8 bytes
/// take no longer than 4.
#[repr(transparent)]
struct Pair(u64);

/// The pixels of a row, two and two.
type Pairs = [Pair; WIDTH / 2];

impl Pair {
    fn set(&mut self, [left, right]: [u32; 2]) {
        let pixels = u64::from(left) | u64::from(right) << 32;
        // SAFETY: The place is there, and nothing else uses it as long as there is `self`.
        unsafe { (&raw mut self.0).write_volatile(pixels) };
    }
}

/// This program's own mapping of all frames.
struct Mapping(NonNull<Pairs>);

// SAFETY: The mapping belongs to this value alone.
unsafe impl Send for Mapping {}

impl Mapping {
    fn new(driver: &File) -> Result<Self> {
        // SAFETY: A new mapping at a place that the kernel chooses touches no memory of
        // this program. Offset 0 of the driver is the beginning of the screen memory.
        let start = unsafe {
            libc::mmap(
                null_mut(),
                COUNT * FRAME,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                driver.as_raw_fd(),
                0,
            )
        };
        if start == libc::MAP_FAILED {
            return Err(Error::last_os_error());
        }
        let start = NonNull::new(start.cast()).ok_or(ErrorKind::AddrNotAvailable)?;
        Ok(Self(start))
    }

    /// The rows of the first frame, then those of the second one and so on.
    fn rows(&mut self) -> &mut [Pairs] {
        // SAFETY: `new` has mapped all frames, and only this value uses them.
        unsafe { std::slice::from_raw_parts_mut(self.0.as_ptr(), COUNT * HEIGHT) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: `new` made this mapping, and nothing uses it after this.
        unsafe { libc::munmap(self.0.as_ptr().cast(), COUNT * FRAME) };
    }
}

/// The frames, what is in them, and what each of them misses of the canvas.
pub struct Frames {
    driver: File,
    mapping: Mapping,
    by_call: bool,
    copies: [Raster; COUNT],
    /// Small changes prepared before the panel releases their destination.
    pending: Pending,
    /// The parts of the canvas that have changed since the last write to a frame.
    missing: [Rows; COUNT],
    /// How far the unused lower frame has been initialized. Its first
    /// actual picture retires this work, even halfway through.
    cleared: usize,
    /// During the first idle fill the lower copy is also our source.
    /// A prefix alone has reached the layer until the last band.
    staged: bool,
    /// The number of the frame on the screen. `Layer` changes it when it exchanges them.
    pub shown: usize,
}

impl Frames {
    /// Take the first frames of the driver's memory, and clear the two that take turns.
    pub fn new(driver: File) -> Result<Self> {
        let mut mapping = Mapping::new(&driver)?;
        let (stores, calls) = try_both(&driver, &mut mapping);
        let mut frames = Self {
            driver,
            mapping,
            // While something moves, about half of the pixels of a row stay the same. Only
            // the stores can leave all of them out.
            by_call: calls.as_ref().is_ok_and(|calls| 2 * calls < stores),
            copies: [(); COUNT].map(|()| Raster::new(WIDTH, HEIGHT)),
            pending: Pending::default(),
            missing: [(); COUNT].map(|()| Rows::all()),
            cleared: 0,
            staged: false,
            shown: 0,
        };
        // Nobody knows what is in the frames. It is replaced before anything moves, because
        // this takes long.
        let mut empty = Canvas::new();
        frames.copies.iter_mut().for_each(Raster::forget);
        let start = Instant::now();
        for shown in [0, MIDDLE] {
            frames.shown = shown;
            frames.prepare(&mut empty);
        }
        // The first picture is a new one, even if it is empty.
        frames.missing = [(); COUNT].map(|()| Rows::all());
        // How much can move at once depends on this, and only the TV itself can tell it.
        let all = nanoseconds(start.elapsed(), 2 * HEIGHT);
        let calls = calls.map_or_else(|error| error.to_string(), |calls| format!("{calls} ns"));
        note!(
            "the screen layer takes {stores} ns for two pixels in a store, {calls} in a call, \
             and {all} ns with all processors"
        );
        Ok(frames)
    }

    /// The two normal frames are ready before the screen opens. The
    /// lower slide frame starts unknown, including its transparent area.
    pub(crate) fn needs_clear(&self) -> bool {
        self.cleared < HEIGHT
    }

    /// Once, over an empty input, rest on the upper of the two identical
    /// frames. The chooser can use the middle without erasing the lower page.
    pub(crate) fn resting(&self, idle: bool) -> usize {
        if idle && (self.staged || self.needs_clear()) {
            0
        } else {
            MIDDLE
        }
    }

    /// A slide that ended on the upper blank can still have a label or
    /// chooser in the middle. Catch up before going to sleep.
    pub(crate) fn needs_another(&self, idle: bool) -> bool {
        let target = self.resting(idle);
        self.shown != target || (target == 0 && !self.missing[MIDDLE].is_empty())
    }

    /// A full page can enter from the lower frame even while the upper
    /// one is on screen. This is safe only if the intervening frame has
    /// exactly the same picture as the one on screen.
    pub(crate) fn can_skip_middle(&self) -> bool {
        self.shown == 0
            && self.staged
            && self.missing[0].is_empty()
            && self.missing[MIDDLE].is_empty()
    }

    /// Stage the first page in the lower frame's existing copy. It stays
    /// due for full comparison. This also covers a different first page,
    /// an input switch or a change to the clock or language.
    pub(crate) fn stage(&mut self, canvas: &mut Canvas, draw: impl FnOnce(&mut Canvas)) {
        if self.staged || self.cleared != 0 || self.shown != 0 {
            return;
        }
        let lower = &mut self.copies[MIDDLE + 1];
        *lower = std::mem::take(lower).renewed(WIDTH, HEIGHT);
        std::mem::swap(&mut canvas.raster, lower);
        let changes = canvas.take_changes();
        debug_assert!(changes.is_empty());
        draw(canvas);
        canvas.take_changes();
        std::mem::swap(&mut canvas.raster, lower);
        self.staged = true;
    }

    /// Initialize at most twelve rows per idle refresh. The number of
    /// pixels is the same as for a transparent fill. Never read the layer.
    pub(crate) fn clear_below(&mut self) -> usize {
        const BAND: usize = 12;
        if self.shown != 0 || !self.needs_clear() || !self.staged {
            return 0;
        }
        let frame = MIDDLE + 1;
        let to = Target {
            driver: &self.driver,
            by_call: self.by_call,
            first: frame * HEIGHT,
        };
        let mut unknown = Raster::new(WIDTH, 1);
        let end = (self.cleared + BAND).min(HEIGHT);
        for y in self.cleared..end {
            unknown.forget();
            let pairs = &mut self.mapping.rows()[to.first + y];
            if let Err(error) = to.write(y, 0..WIDTH, unknown.row(0), pairs, &self.copies[frame]) {
                self.refused(frame, &error);
                self.staged = false;
                self.cleared = HEIGHT;
                return 0;
            }
        }
        let written = end - self.cleared;
        self.cleared = end;
        written
    }

    /// Write what the hidden frame misses, and return its number. `None` means that the
    /// other one, on the screen, already shows the canvas.
    pub fn prepare(&mut self, canvas: &mut Canvas) -> Option<usize> {
        self.prepare_when(canvas, false, || {})
    }

    /// For a short driver write, compare and pack in ordinary memory
    /// while the panel still has the previous picture. No call or store
    /// may touch a frame before `wait` has returned. Larger writes still
    /// use the crew when the frame becomes available.
    pub(crate) fn prepare_when(
        &mut self,
        canvas: &mut Canvas,
        busy: bool,
        wait: impl FnOnce(),
    ) -> Option<usize> {
        self.take_changes(canvas);
        let hidden = self.hidden();
        let missing = &self.missing[hidden];
        if busy && self.by_call && !missing.is_empty() && missing.size() < crate::crew::LARGE {
            let missing = self.take_missing(hidden);
            self.pending
                .collect(&mut self.copies[hidden], &canvas.raster, &missing);
            wait();
            if let Err(error) = self.pending.write(&self.driver, hidden) {
                // The copy already holds the whole picture. The driver
                // may only have received a prefix.
                self.refused(hidden, &error);
                self.fill(hidden, &canvas.raster);
            }
        } else {
            wait();
            self.fill(hidden, &canvas.raster);
        }
        let is_new = !self.missing[self.shown].is_empty();
        is_new.then_some(hidden)
    }

    /// From the middle, use the frame that misses less. Keep the staged
    /// lower page until a slide actually calls for it.
    fn hidden(&self) -> usize {
        let missing = |frame: usize| self.missing[frame].size();
        match self.shown {
            MIDDLE if self.staged || missing(0) <= missing(COUNT - 1) => 0,
            MIDDLE => COUNT - 1,
            _ => MIDDLE,
        }
    }

    /// The frame at this side of the one on the screen, if there is one.
    pub fn beside(&self, side: Side) -> Option<usize> {
        let below = self.shown + 1;
        match side {
            Side::Above => self.shown.checked_sub(1),
            Side::Below => (below < COUNT).then_some(below),
        }
    }

    fn take_changes(&mut self, canvas: &mut Canvas) {
        let changes = canvas.take_changes();
        for missing in &mut self.missing {
            missing.join(&changes);
        }
    }

    /// Write what the middle frame misses of the picture on the screen, which is in another
    /// one. The canvas can be ahead of that picture already.
    pub fn copy_to_middle(&mut self) {
        let picture = std::mem::take(&mut self.copies[self.shown]);
        // What the screen misses of the canvas can be in the middle frame.
        let ahead = self.missing[self.shown].clone();
        self.missing[MIDDLE].join(&ahead);
        self.fill(MIDDLE, &picture);
        self.copies[self.shown] = picture;
        self.missing[MIDDLE] = ahead;
    }

    /// Write a frame while the screen shows it: only what it misses of the canvas.
    pub fn follow(&mut self, canvas: &mut Canvas) {
        self.take_changes(canvas);
        self.fill(self.shown, &canvas.raster);
    }

    /// Begin to write a canvas into a hidden frame, from the edge that is seen first. It is
    /// the frame on the screen from now on.
    pub fn begin<'a>(&'a mut self, frame: usize, side: Side, canvas: &'a mut Canvas) -> Writer<'a> {
        self.take_changes(canvas);
        self.shown = frame;
        let missing = self.take_missing(frame);
        let rows = self.copies[frame].rows();
        let rows = rows.zip(&mut self.mapping.rows()[frame * HEIGHT..]);
        let mut rows: Vec<_> = rows.enumerate().collect();
        // The last one is the next one.
        if side == Side::Below {
            rows.reverse();
        }
        Writer {
            to: Target {
                driver: &self.driver,
                by_call: self.by_call,
                first: frame * HEIGHT,
            },
            missing,
            picture: &canvas.raster,
            rows,
        }
    }

    /// A `Writer` for this frame has failed or is lost. Write all of it again.
    pub fn repeat(&mut self, canvas: &Canvas, error: &Error) {
        let frame = self.shown;
        self.refused(frame, error);
        self.fill(frame, &canvas.raster);
    }

    fn refused(&mut self, frame: usize, error: &Error) {
        note!("the screen layer takes no more calls: {error}");
        // Nobody can refuse a store, so there is no third time.
        self.by_call = false;
        self.copies[frame].forget();
        self.missing[frame] = Rows::all();
    }

    /// Write what a frame misses of a picture, however often that takes.
    fn fill(&mut self, frame: usize, picture: &Raster) {
        while let Err(error) = self.write(frame, picture) {
            self.refused(frame, &error);
        }
    }

    fn take_missing(&mut self, frame: usize) -> Rows {
        if frame == MIDDLE + 1 {
            if self.staged {
                self.copies[frame].forget_from(self.cleared);
                self.staged = false;
            }
            self.cleared = HEIGHT;
        }
        std::mem::replace(&mut self.missing[frame], Rows::none())
    }

    fn write(&mut self, frame: usize, picture: &Raster) -> Result<()> {
        let missing = self.take_missing(frame);
        let to = Target {
            driver: &self.driver,
            by_call: self.by_call,
            first: frame * HEIGHT,
        };
        let rows = self.copies[frame].rows();
        let rows = rows.zip(&mut self.mapping.rows()[to.first..]).enumerate();
        let rows = rows.filter(|(y, _)| !missing.columns(*y).is_empty());
        let failed = Mutex::new(None);
        share(missing.size(), rows, |(y, (copy, pairs))| {
            if let Err(error) = to.write(y, missing.columns(y), copy, pairs, picture) {
                *failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
            }
        });
        let failed = failed.into_inner().unwrap_or_else(PoisonError::into_inner);
        failed.map_or(Ok(()), Err)
    }
}

/// At most the area for one processor, plus the rounded ends of
/// each row. Keep this buffer for later movements. Only its used
/// prefix is given to the driver and all offsets stay within one row.
#[derive(Default)]
struct Pending {
    parts: Vec<(usize, Range<usize>)>,
    pixels: Vec<[u32; BLOCK]>,
}

impl Pending {
    fn collect(&mut self, copy: &mut Raster, picture: &Raster, missing: &Rows) {
        self.parts.clear();
        if self.pixels.is_empty() {
            let blocks = crate::crew::LARGE.div_ceil(BLOCK) + 2 * HEIGHT;
            self.pixels.resize(blocks, [0; BLOCK]);
        }
        let mut used = 0;
        for (y, columns) in missing.each() {
            let remember = |part: Range<usize>| {
                let end = used + part.len() / BLOCK;
                picture.copy(y, part.clone(), &mut self.pixels[used..end]);
                self.parts.push((y, part));
                used = end;
            };
            copy.row(y).follow(
                picture,
                y,
                columns,
                &mut [(); WIDTH / 2],
                |(), _| (),
                remember,
            );
        }
    }

    fn write(&self, driver: &File, frame: usize) -> Result<()> {
        let mut pixels = self.pixels.as_slice();
        for (y, part) in &self.parts {
            let (next, rest) = pixels.split_at(part.len() / BLOCK);
            driver.write_all_at(
                bytes(next.as_flattened()),
                place(part.start, frame * HEIGHT + y),
            )?;
            pixels = rest;
        }
        Ok(())
    }
}

/// Where the rows of a picture go, and how.
struct Target<'a> {
    driver: &'a File,
    by_call: bool,
    /// The first row of the frame, counted through all frames.
    first: usize,
}

impl Target<'_> {
    /// Write what the frame misses of a row. `copy` and `pairs` are what is known of it and
    /// its place in the mapping.
    fn write(
        &self,
        y: usize,
        columns: Range<usize>,
        mut copy: Row,
        pairs: &mut Pairs,
        picture: &Raster,
    ) -> Result<()> {
        if !self.by_call {
            copy.follow(picture, y, columns, pairs, Pair::set, drop);
            return Ok(());
        }
        let mut done = Ok(());
        let write = |part| {
            if done.is_ok() {
                done = call(self.driver, self.first + y, picture, y, part);
            }
        };
        copy.follow(picture, y, columns, &mut [(); WIDTH / 2], |(), _| (), write);
        done
    }
}

/// Fills a frame row by row. Another thread can do that while the screen comes closer to the
/// rows that are not there yet.
pub struct Writer<'a> {
    to: Target<'a>,
    missing: Rows,
    picture: &'a Raster,
    rows: Vec<(usize, (Row<'a>, &'a mut Pairs))>,
}

impl Writer<'_> {
    /// Write until this many rows are in the frame. `ready` tells others how many there are.
    pub fn write(&mut self, until: usize, ready: &AtomicUsize) -> Result<()> {
        while HEIGHT - self.rows.len() < until
            && let Some((y, (copy, pairs))) = self.rows.pop()
        {
            self.to
                .write(y, self.missing.columns(y), copy, pairs, self.picture)?;
            ready.store(HEIGHT - self.rows.len(), Ordering::Release);
        }
        Ok(())
    }
}

/// How many nanoseconds two pixels took on average, when so many rows took this time.
fn nanoseconds(time: Duration, rows: usize) -> u128 {
    time.as_nanos() * 2 / (WIDTH * rows) as u128
}

/// How many nanoseconds two pixels take in single stores and in calls. The fastest of
/// several rows counts, because nothing has disturbed it.
fn try_both(driver: &File, mapping: &mut Mapping) -> (u128, Result<u128>) {
    let clear = [0; PIECE * 4];
    let (mut stores, mut calls) = (u128::MAX, Ok(u128::MAX));
    for (y, row) in mapping.rows().iter_mut().enumerate().take(TRIED) {
        let start = Instant::now();
        row.iter_mut().for_each(|pair| pair.set([0; 2]));
        stores = stores.min(nanoseconds(start.elapsed(), 1));
        let start = Instant::now();
        let mut pieces = (0..WIDTH).step_by(PIECE);
        let done = pieces.try_for_each(|x| driver.write_all_at(&clear, place(x, y)));
        let time = nanoseconds(start.elapsed(), 1);
        calls = calls.and_then(|calls: u128| done.map(|()| calls.min(time)));
    }
    (stores, calls)
}

/// Where a pixel is in the driver's memory. The rows of each frame come after those of the
/// one before it.
fn place(x: usize, y: usize) -> u64 {
    ((y * WIDTH + x) * size_of::<u32>()) as u64
}

thread_local! {
    /// The pixels of a call. They are here because each thread writes other rows.
    static PIXELS: RefCell<[[u32; BLOCK]; WIDTH / BLOCK]> =
        const { RefCell::new([[0; BLOCK]; WIDTH / BLOCK]) };
}

/// Let the driver write a part of a row of `picture` into the row `to` of its memory. The
/// part consists of whole blocks.
fn call(driver: &File, to: usize, picture: &Raster, y: usize, part: Range<usize>) -> Result<()> {
    PIXELS.with_borrow_mut(|pixels| {
        let pixels = &mut pixels[..part.len() / BLOCK];
        let start = place(part.start, to);
        picture.copy(y, part, pixels);
        driver.write_all_at(bytes(pixels.as_flattened()), start)
    })
}

/// Pixels as they are in the memory.
fn bytes(pixels: &[u32]) -> &[u8] {
    // SAFETY: This is the same memory for the same time, and it is made of bytes.
    unsafe { std::slice::from_raw_parts(pixels.as_ptr().cast(), size_of_val(pixels)) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::area::Area;
    use crate::shape::circle;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    /// A file in the place of the screen memory, with old garbage in it.
    fn memory() -> File {
        static FILES: AtomicU32 = AtomicU32::new(0);
        let number = (std::process::id(), FILES.fetch_add(1, Relaxed));
        let path = std::env::temp_dir().join(format!("lumo-frames-{}-{}", number.0, number.1));
        let mut options = File::options();
        let file = options.read(true).write(true).create_new(true).open(&path);
        std::fs::remove_file(path).unwrap();
        let file = file.unwrap();
        file.write_all_at(&vec![0x9e; COUNT * FRAME], 0).unwrap();
        file
    }

    /// The memory and the frames in it, for one of the two ways to write.
    pub(crate) fn frames(by_call: bool) -> (File, Frames) {
        let memory = memory();
        let mut frames = Frames::new(memory.try_clone().unwrap()).unwrap();
        frames.by_call = by_call;
        // So this way has to write one whole frame.
        frames.copies[0].forget();
        (memory, frames)
    }

    fn both() -> [(File, Frames); 2] {
        [false, true].map(frames)
    }

    /// From now on, the driver refuses every call.
    pub(crate) fn refuse(frames: &mut Frames) {
        frames.driver = File::open("/dev/zero").unwrap();
    }

    pub(crate) fn pixels(memory: &File, frame: usize) -> Vec<u32> {
        rows_from(memory, frame * HEIGHT)
    }

    /// A screen full of rows from this one on, counted through all frames.
    pub(crate) fn rows_from(memory: &File, row: usize) -> Vec<u32> {
        let mut bytes = vec![0; FRAME];
        memory.read_exact_at(&mut bytes, place(0, row)).unwrap();
        let pixels = bytes.as_chunks().0.iter();
        pixels.map(|bytes| u32::from_ne_bytes(*bytes)).collect()
    }

    /// How many pixels are not 7 any more in all frames, after they were all 7.
    pub(crate) fn written(memory: &File, write: impl FnOnce()) -> usize {
        let marks = [7_u32.to_ne_bytes()].repeat(COUNT * WIDTH * HEIGHT);
        memory.write_all_at(marks.as_flattened(), 0).unwrap();
        write();
        let is_new = |pixel: &u32| *pixel != 7;
        let count = |frame| pixels(memory, frame).into_iter().filter(is_new).count();
        (0..COUNT).map(count).sum()
    }

    #[test]
    fn the_shown_frame_always_has_the_whole_picture() {
        for (memory, mut frames) in both() {
            let shows = |frame, canvas: &Canvas| pixels(&memory, frame) == canvas.pixels();
            let mut canvas = Canvas::new();
            let mut before = Area::default();
            for step in 0..12 {
                // A dot that jumps, with odd columns at its sides.
                let place = Area::new(300 * (step % 5) + step, 90 * step, 31, 31);
                canvas.clear(before);
                let middle = [place.x, place.y].map(|v| v as f32 + 15.5);
                canvas.draw(place, 0xffff_ffff, circle(middle[0], middle[1], 15.0));
                before = place;
                let hidden = frames.prepare(&mut canvas).unwrap();
                assert_eq!(hidden, 1 - frames.shown);
                assert!(shows(hidden, &canvas), "{step}");
                frames.shown = hidden;
            }
            // The other frame is one picture behind, until nothing is new.
            assert!(!shows(1 - frames.shown, &canvas));
            assert_eq!(frames.prepare(&mut canvas), None);
            assert!(shows(1 - frames.shown, &canvas));
        }
    }

    #[test]
    fn the_selection_can_reverse_without_touching_the_visible_frame() {
        for (memory, mut frames) in both() {
            let mut canvas = Canvas::new();
            frames.shown = frames.prepare(&mut canvas).unwrap();
            assert_eq!(frames.prepare(&mut canvas), None);
            // A partial update with the moving bar and two rows of labels.
            // Neither edge is aligned to a pair of pixels.
            let mut old = Area::default();
            for y in [190, 231, 190] {
                let before = pixels(&memory, frames.shown);
                canvas.clear(old);
                old = Area::new(97, y, 638, 179);
                canvas.rounded(old, 9, 0xff12_3456);
                let hidden = frames.prepare(&mut canvas).unwrap();
                assert_ne!(hidden, frames.shown);
                assert!(pixels(&memory, frames.shown) == before);
                assert!(pixels(&memory, hidden) == canvas.pixels());
                frames.shown = hidden;
            }
        }
    }

    #[test]
    fn a_prepared_selection_waits_before_touching_either_frame() {
        for (memory, mut frames) in both() {
            let mut canvas = Canvas::new();
            frames.shown = frames.prepare(&mut canvas).unwrap();
            frames.prepare(&mut canvas);
            let mut old = Area::default();
            let mut waits = 0;
            for y in [112, 137, 112] {
                let shown = frames.shown;
                let other = 1 - shown;
                let visible = pixels(&memory, shown);
                let held = pixels(&memory, other);
                canvas.clear(old);
                old = Area::new(99, y, 635, 81);
                canvas.rounded(old, 13, 0xff12_3456);
                // Separate parts of the same row and a block at the right edge.
                canvas.paint(Area::new(1861, y, 59, 11), |x, y| {
                    0xff00_0000 | (x + y) as u32
                });
                let next = frames.prepare_when(&mut canvas, true, || {
                    waits += 1;
                    assert!(pixels(&memory, shown) == visible);
                    assert!(pixels(&memory, other) == held);
                });
                assert_eq!(next, Some(other));
                assert!(pixels(&memory, shown) == visible);
                assert!(pixels(&memory, other) == canvas.pixels());
                assert_eq!(frames.pending.pixels.is_empty(), !frames.by_call);
                frames.shown = other;
            }
            // The hidden copy needs catching up, even without a new exchange.
            let old = 1 - frames.shown;
            let before = pixels(&memory, old);
            assert_eq!(
                frames.prepare_when(&mut canvas, true, || {
                    waits += 1;
                    assert!(pixels(&memory, old) == before);
                }),
                None
            );
            assert!(pixels(&memory, old) == canvas.pixels());
            assert_eq!(waits, 4);
        }
    }

    #[test]
    fn a_refused_prepared_call_repairs_the_entire_copy() {
        let (memory, mut frames) = frames(true);
        let mut canvas = Canvas::new();
        frames.shown = frames.prepare(&mut canvas).unwrap();
        frames.prepare(&mut canvas);
        let other = 1 - frames.shown;
        refuse(&mut frames);
        canvas.rounded(Area::new(113, 301, 617, 97), 17, 0xffaa_bbcc);
        let before = pixels(&memory, other);
        let hidden = frames.prepare_when(&mut canvas, true, || {
            assert!(pixels(&memory, other) == before);
        });
        assert_eq!(hidden, Some(other));
        assert!(!frames.by_call && !frames.pending.parts.is_empty());
        assert!(pixels(&memory, other) == canvas.pixels());
        // A failed exchange leaves this same frame next in line.
        assert_eq!(frames.prepare(&mut canvas), Some(other));
    }

    #[test]
    fn the_prepared_parts_fit_even_with_two_partial_blocks_per_row() {
        let (memory, mut frames) = frames(true);
        let mut canvas = Canvas::new();
        frames.shown = frames.prepare(&mut canvas).unwrap();
        frames.prepare(&mut canvas);
        for (width, early) in [(191, true), (192, false)] {
            let area = Area::new(15, 0, width, HEIGHT as i32);
            // The first size is just below the crew threshold.
            canvas.paint(area, |_, y| 0xff00_0000 | ((width + y) as u32));
            frames.pending.parts.clear();
            let next = frames.prepare_when(&mut canvas, true, || {}).unwrap();
            assert_eq!(!frames.pending.parts.is_empty(), early);
            assert!(pixels(&memory, next) == canvas.pixels());
            frames.shown = next;
        }
    }

    #[test]
    fn a_failed_exchange_is_made_up_for() {
        for (memory, mut frames) in both() {
            let mut canvas = Canvas::new();
            // `shown` stays as it is, as after an error of the driver.
            assert_eq!(frames.prepare(&mut canvas), Some(0));
            assert_eq!(frames.prepare(&mut canvas), Some(0));
            frames.shown = 0;
            assert_eq!(pixels(&memory, 0), canvas.pixels());
            assert_eq!(frames.prepare(&mut canvas), None);
        }
    }

    #[test]
    fn the_stores_take_over_when_the_driver_refuses_a_call() {
        let [_, (memory, mut frames)] = both();
        let refuses = || File::open("/dev/zero").unwrap();
        frames.driver = refuses();
        let mut canvas = Canvas::new();
        canvas.rounded(Area::new(100, 100, 800, 600), 30, 0xff12_3456);
        assert_eq!(frames.prepare(&mut canvas), Some(0));
        assert_eq!(pixels(&memory, 0), canvas.pixels());
        assert!(!frames.by_call);
        assert!(try_both(&refuses(), &mut frames.mapping).1.is_err());
    }

    #[test]
    fn only_what_has_changed_is_written() {
        // In the columns 101 to 103 are 2 pairs, and 1 block.
        for ((memory, mut frames), width) in both().into_iter().zip([4, 16]) {
            let mut canvas = Canvas::new();
            frames.shown = frames.prepare(&mut canvas).unwrap();
            assert_eq!(frames.prepare(&mut canvas), None);
            let count = written(&memory, || {
                canvas.paint(Area::new(101, 50, 3, 2), |_, _| 0xff00_0001);
                assert!(frames.prepare(&mut canvas).is_some());
            });
            assert_eq!(count, 2 * width);
        }
    }

    #[test]
    fn a_pixel_that_stays_the_same_is_not_written() {
        let panel = Area::new(96, 50, 640, 400);
        let dot = Area::new(304, 200, 16, 10);
        for (memory, mut frames) in both() {
            let mut canvas = Canvas::new();
            // Each of the two frames that take turns has to get everything once.
            for (color, expected) in (0xff00_0001..).zip([Area::SCREEN, panel, dot, dot]) {
                // Everything is drawn anew, but only the dot has another color.
                canvas.clear(panel);
                canvas.paint(panel, |_, _| 0xe000_0000);
                canvas.paint(dot, |_, _| color);
                let count = written(&memory, || {
                    frames.shown = frames.prepare(&mut canvas).unwrap();
                });
                assert_eq!(count, (expected.width * expected.height) as usize);
            }
        }
    }

    /// Fill the canvas with a picture that is different in every row.
    pub(crate) fn paint(canvas: &mut Canvas, picture: u32) {
        canvas.paint(Area::SCREEN, |x, y| pixel(picture, x as usize, y as u32));
    }

    /// A pixel of such a picture. The first one of each row tells the picture and the row.
    pub(crate) fn pixel(picture: u32, x: usize, y: u32) -> u32 {
        0xff00_0000 | picture << 16 | (x as u32 / 40 + y)
    }

    #[test]
    fn a_failed_idle_clear_leaves_the_whole_frame_for_the_first_page() {
        let (memory, mut frames) = frames(true);
        let mut canvas = Canvas::new();
        frames.shown = 0;
        frames.stage(&mut canvas, |canvas| paint(canvas, 1));
        frames.clear_below();
        refuse(&mut frames);
        frames.clear_below();
        assert!(!frames.needs_clear());
        assert!(!frames.by_call);
        canvas.paint(Area::new(10, 100, 20, 15), |_, _| 0xff00_ff00);
        let frame = MIDDLE + 1;
        frames
            .begin(frame, Side::Below, &mut canvas)
            .write(HEIGHT, &AtomicUsize::new(0))
            .unwrap();
        assert!(pixels(&memory, frame) == canvas.pixels());
    }

    #[test]
    fn a_picture_comes_in_from_the_edge_that_is_seen_first() {
        for (memory, mut frames) in both() {
            let mut canvas = Canvas::new();
            frames.shown = frames.prepare(&mut canvas).unwrap();
            frames.prepare(&mut canvas);
            for (from, side, frame) in [(MIDDLE, Side::Below, 2), (MIDDLE, Side::Above, 0)] {
                frames.shown = from;
                assert_eq!(frames.beside(side), Some(frame));
                paint(&mut canvas, frame as u32 + 1);
                let (ready, all) = (AtomicUsize::new(0), canvas.pixels());
                let mut writer = frames.begin(frame, side, &mut canvas);
                writer.write(300, &ready).unwrap();
                assert_eq!(ready.load(Ordering::Relaxed), 300);
                let done = |pixels: &[u32]| {
                    let rows = pixels.chunks(WIDTH).zip(all.chunks(WIDTH));
                    let mut rows: Vec<_> = rows.map(|(is, should)| is == should).collect();
                    if side == Side::Above {
                        rows.reverse();
                    }
                    rows.iter().position(|is_done| !is_done).unwrap_or(HEIGHT)
                };
                assert_eq!(done(&pixels(&memory, frame)), 300);
                // The rest can come from another thread.
                std::thread::scope(|scope| {
                    let rest = scope.spawn(|| writer.write(HEIGHT, &ready));
                    rest.join().unwrap().unwrap();
                });
                assert_eq!(ready.load(Ordering::Relaxed), HEIGHT);
                assert_eq!(done(&pixels(&memory, frame)), HEIGHT);
                assert_eq!(frames.shown, frame);
                assert_eq!(frames.beside(side), None);
                // It goes on in the middle.
                assert_eq!(frames.prepare(&mut canvas), None);
                assert!(pixels(&memory, MIDDLE) == all);
            }
        }
    }

    #[test]
    fn a_page_that_comes_back_costs_only_what_is_different() {
        for (memory, mut frames) in both() {
            let mut canvas = Canvas::new();
            frames.shown = frames.prepare(&mut canvas).unwrap();
            frames.prepare(&mut canvas);
            frames.shown = MIDDLE;
            let ready = AtomicUsize::new(0);
            let mut go = |frame, side, canvas: &mut Canvas| {
                let count = written(&memory, || {
                    let mut writer = frames.begin(frame, side, canvas);
                    writer.write(HEIGHT, &ready).unwrap();
                });
                // At rest, the middle frame has it, too.
                frames.prepare(canvas);
                frames.shown = MIDDLE;
                count
            };
            paint(&mut canvas, 1);
            assert_eq!(go(2, Side::Below, &mut canvas), WIDTH * HEIGHT);
            canvas.clear(Area::SCREEN);
            assert_eq!(go(0, Side::Above, &mut canvas), 0);
            paint(&mut canvas, 1);
            canvas.paint(Area::new(160, 70, 16, 5), |_, _| 0xffff_ffff);
            assert_eq!(go(2, Side::Below, &mut canvas), 16 * 5);
        }
    }

    #[test]
    fn the_middle_frame_gets_the_picture_on_the_screen_before_a_newer_one() {
        for (memory, mut frames) in both() {
            let mut canvas = Canvas::new();
            frames.shown = frames.prepare(&mut canvas).unwrap();
            frames.prepare(&mut canvas);
            frames.shown = MIDDLE;
            paint(&mut canvas, 1);
            let ready = AtomicUsize::new(0);
            let mut writer = frames.begin(2, Side::Below, &mut canvas);
            writer.write(HEIGHT, &ready).unwrap();
            let old = canvas.pixels();
            // Before anything rests, the canvas has the next page already.
            paint(&mut canvas, 2);
            frames.copy_to_middle();
            assert!(pixels(&memory, MIDDLE) == old);
            frames.shown = MIDDLE;
            let mut writer = frames.begin(2, Side::Below, &mut canvas);
            writer.write(HEIGHT, &ready).unwrap();
            assert!(pixels(&memory, 2) == canvas.pixels());
            assert_eq!(frames.prepare(&mut canvas), None);
            assert!(pixels(&memory, MIDDLE) == canvas.pixels());
        }
    }

    #[test]
    fn a_writer_that_is_refused_is_made_up_for() {
        let [_, (memory, mut frames)] = both();
        let mut canvas = Canvas::new();
        frames.shown = MIDDLE;
        paint(&mut canvas, 1);
        refuse(&mut frames);
        let mut writer = frames.begin(2, Side::Below, &mut canvas);
        let error = writer.write(HEIGHT, &AtomicUsize::new(0)).unwrap_err();
        frames.repeat(&canvas, &error);
        assert!(!frames.by_call);
        assert!(pixels(&memory, 2) == canvas.pixels());
    }
}
