// SPDX-License-Identifier: GPL-2.0-or-later
//! The screen memory with the two frames of the layer, and what is in them.
//!
//! The screen memory has no cache, and there are two ways to write into it:
//!
//! - Single stores into this program's own mapping. The processor waits for each of them,
//!   so only the pixels that have changed are written, two at a time.
//! - Calls of the driver's `write`. In the driver's own mapping, stores can queue up, but
//!   every call takes a while. So each row is written in one piece, from the first block
//!   that has changed to the last.
//!
//! Which way is faster depends on the memory, so `Frames::new` tries both and keeps to the
//! better one. If the driver refuses a call later, the stores take over. For a large part
//! of the screen, one processor alone may still need longer than the TV shows a picture.
//! Then the `crew` shares the rows.
//!
//! The screen memory is never read. A copy of each frame in ordinary memory tells what is
//! in it, and `prepare` writes only where the canvas is different. The two frames take
//! turns, so each one also has to catch up on the picture that only the other one got.
//! After the last picture of a movement, that waits until nothing is new.
use crate::area::Rows;
use crate::canvas::Canvas;
use crate::crew::share;
use crate::note;
use crate::raster::{BLOCK, Raster};
use crate::{HEIGHT, WIDTH};
use std::cell::RefCell;
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::ops::Range;
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::ptr::{NonNull, null_mut};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The size of a frame in bytes.
pub const FRAME: usize = WIDTH * HEIGHT * 4;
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

/// This program's own mapping of both frames.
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
                2 * FRAME,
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

    /// The rows of the first frame, and then those of the second one.
    fn rows(&mut self) -> &mut [Pairs] {
        // SAFETY: `new` has mapped two frames, and only this value uses them.
        unsafe { std::slice::from_raw_parts_mut(self.0.as_ptr(), 2 * HEIGHT) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: `new` made this mapping, and nothing uses it after this.
        unsafe { libc::munmap(self.0.as_ptr().cast(), 2 * FRAME) };
    }
}

/// The frames, what is in them, and what each of them misses of the canvas.
pub struct Frames {
    driver: File,
    mapping: Mapping,
    by_call: bool,
    copies: [Raster; 2],
    /// The parts of the canvas that have changed since the last write to a frame.
    missing: [Rows; 2],
    /// The number of the frame on the screen. `Layer` changes it when it exchanges them.
    pub shown: usize,
}

impl Frames {
    /// Take the first two frames of the driver's memory, and clear them.
    pub fn new(driver: File) -> Result<Self> {
        let mut mapping = Mapping::new(&driver)?;
        let (stores, calls) = try_both(&driver, &mut mapping);
        let mut frames = Self {
            driver,
            mapping,
            // While something moves, about half of the pixels of a row stay the same. Only
            // the stores can leave them out.
            by_call: calls.as_ref().is_ok_and(|calls| 2 * calls < stores),
            copies: [(); 2].map(|()| Raster::new(WIDTH, HEIGHT)),
            missing: [Rows::all(), Rows::all()],
            shown: 0,
        };
        // Nobody knows what is in the frames. It is replaced before anything moves, because
        // this takes long.
        let mut empty = Canvas::new();
        frames.copies.iter_mut().for_each(Raster::forget);
        let start = Instant::now();
        for shown in [0, 1] {
            frames.shown = shown;
            frames.prepare(&mut empty);
        }
        // The first picture is a new one, even if it is empty.
        frames.missing = [Rows::all(), Rows::all()];
        // How much can move at once depends on this, and only the TV itself can tell it.
        let all = nanoseconds(start.elapsed(), 2 * HEIGHT);
        let calls = calls.map_or_else(|error| error.to_string(), |calls| format!("{calls} ns"));
        note!(
            "the screen layer takes {stores} ns for two pixels in a store, {calls} in a call, \
             and {all} ns with all processors"
        );
        Ok(frames)
    }

    /// Write what the hidden frame misses, and return its number. `None` means that the
    /// other one, on the screen, already shows the canvas.
    pub fn prepare(&mut self, canvas: &mut Canvas) -> Option<usize> {
        let changes = canvas.take_changes();
        for missing in &mut self.missing {
            missing.join(&changes);
        }
        let hidden = 1 - self.shown;
        while let Err(error) = self.write(hidden, &canvas.raster) {
            note!("the screen layer takes no more calls: {error}");
            // Nobody can refuse a store, so there is no third time.
            self.by_call = false;
            self.copies[hidden].forget();
            self.missing[hidden] = Rows::all();
        }
        let is_new = !self.missing[self.shown].is_empty();
        is_new.then_some(hidden)
    }

    /// Write what a frame misses of a picture.
    fn write(&mut self, frame: usize, picture: &Raster) -> Result<()> {
        let missing = std::mem::replace(&mut self.missing[frame], Rows::none());
        let first = frame * HEIGHT;
        let rows = self.copies[frame].rows();
        let rows = rows.zip(&mut self.mapping.rows()[first..]).enumerate();
        let rows = rows.filter(|(y, _)| !missing.columns(*y).is_empty());
        let (driver, by_call, failed) = (&self.driver, self.by_call, Mutex::new(None));
        share(missing.size(), rows, |(y, (mut copy, pairs))| {
            let columns = missing.columns(y);
            if !by_call {
                copy.follow(picture, y, columns, pairs, Pair::set);
                return;
            }
            let changed = copy.follow(picture, y, columns, &mut [(); WIDTH / 2], |(), _| ());
            if let Err(error) = call(driver, first + y, picture, y, changed) {
                *failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
            }
        });
        let failed = failed.into_inner().unwrap_or_else(PoisonError::into_inner);
        failed.map_or(Ok(()), Err)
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

/// Where a pixel is in the driver's memory. The rows of the second frame come after those
/// of the first one.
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
mod tests {
    use super::*;
    use crate::area::Area;
    use crate::shape::circle;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    /// A file in the place of the screen memory, with old garbage in it.
    fn memory() -> File {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = (std::process::id(), COUNT.fetch_add(1, Relaxed));
        let path = std::env::temp_dir().join(format!("lumo-frames-{}-{}", number.0, number.1));
        let mut options = File::options();
        let file = options.read(true).write(true).create_new(true).open(&path);
        std::fs::remove_file(path).unwrap();
        let file = file.unwrap();
        file.write_all_at(&vec![0x9e; 2 * FRAME], 0).unwrap();
        file
    }

    /// The memory and the frames in it, for each of the two ways.
    fn frames() -> [(File, Frames); 2] {
        [false, true].map(|by_call| {
            let memory = memory();
            let mut frames = Frames::new(memory.try_clone().unwrap()).unwrap();
            frames.by_call = by_call;
            // So this way has to write one whole frame.
            frames.copies[0].forget();
            (memory, frames)
        })
    }

    fn pixels(memory: &File, frame: usize) -> Vec<u32> {
        let mut bytes = vec![0; FRAME];
        memory
            .read_exact_at(&mut bytes, place(0, frame * HEIGHT))
            .unwrap();
        let pixels = bytes.as_chunks().0.iter();
        pixels.map(|bytes| u32::from_ne_bytes(*bytes)).collect()
    }

    /// How many pixels are not 7 any more in both frames, after they were all 7.
    fn written(memory: &File, write: impl FnOnce()) -> usize {
        let marks = [7_u32.to_ne_bytes()].repeat(2 * WIDTH * HEIGHT);
        memory.write_all_at(marks.as_flattened(), 0).unwrap();
        write();
        let is_new = |pixel: &u32| *pixel != 7;
        let count = |frame| pixels(memory, frame).into_iter().filter(is_new).count();
        count(0) + count(1)
    }

    #[test]
    fn the_shown_frame_always_has_the_whole_picture() {
        for (memory, mut frames) in frames() {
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
    fn a_failed_exchange_is_made_up_for() {
        for (memory, mut frames) in frames() {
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
        let [_, (memory, mut frames)] = frames();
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
        for ((memory, mut frames), width) in frames().into_iter().zip([4, 16]) {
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
        for (memory, mut frames) in frames() {
            let mut canvas = Canvas::new();
            // Each of the two frames has to get everything once.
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
}
