// SPDX-License-Identifier: GPL-2.0-or-later
//! What the graphics chip's library needs of DirectFB, for one window over the whole screen.
//!
//! The maker's `libMali.so` was built for DirectFB 1.4. It asks for a window, for the places of its
//! three frames, and calls `Flip` for each picture that the chip has finished. This file answers
//! in the shape of the public `directfb.h`: an object holds two words of its own and then its
//! functions, in the order of the header. `GetPhysicalAddress` comes after those of version 1.4.2.
//!
//! The library also opens the screen device, only to learn where the screen memory is. The
//! receiver does not have that device. So `__open_2` and `ioctl` stand here as well, and tell the
//! library about the three frames and nothing else. That works because the receiver names this
//! library before the C library. Every other call goes on to the kernel.
//!
//! The thread of the graphics chip makes all calls. There is one window at a time with pictures. A
//! program that opens one of its own, for keys alone, gets the same window with `crate::WINDOW_MORE`.
//!
//! Over a movie that needs most of the TV, the page gets 30 pictures per second instead of 60, see
//! `Pace`.
use crate::cxx::This;
use crate::frames::{COUNT, FRAME, HEIGHT, MEMORY, OFFSET, ROW, SCREEN, SHOWN, WIDTH};
use crate::say;
use std::ffi::{CStr, c_char, c_int, c_ulong};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
use std::thread::sleep;
use std::time::{Duration, Instant};

const OK: i32 = 0;
const FAILURE: i32 = 1;
const UNSUPPORTED: i32 = 5;
/// `DSPF_ARGB`.
const ARGB: u32 = 0x0041_8c04;
/// `DSCAPS_TRIPLE`: the library takes as many frames as the surface says.
const TRIPLE: u32 = 0x200;

/// A function by the number of its arguments. Each argument is one word.
#[derive(Clone, Copy)]
pub union Call {
    pub one: unsafe extern "C" fn(This) -> i32,
    pub two: unsafe extern "C" fn(This, *mut u32) -> i32,
    pub three: unsafe extern "C" fn(This, *mut u32, *mut u32) -> i32,
    pub four: unsafe extern "C" fn(This, u32, *mut *mut u32, *mut u32) -> i32,
    pub give: unsafe extern "C" fn(This, u32, *mut This) -> i32,
    #[allow(
        dead_code,
        reason = "only a program with a window of its own waits for events"
    )]
    pub wait: unsafe extern "C" fn(This, u32, u32) -> i32,
    pub give_first: unsafe extern "C" fn(This, *mut This) -> i32,
}

#[repr(C)]
pub struct Thing<const CALLS: usize> {
    own: [usize; 2],
    calls: [Call; CALLS],
}

/// Lets a table be written with the places that the header gives a function, in bytes.
pub const fn thing<const CALLS: usize>(known: &[(usize, Call)]) -> Thing<CALLS> {
    let mut calls = [Call { one: fine }; CALLS];
    let mut i = 0;
    while i < CALLS {
        calls[i] = UNKNOWN[i];
        i += 1;
    }
    // Every object can be held and let go. All of them stay.
    calls[0] = Call { one: fine };
    calls[1] = Call { one: fine };
    let mut i = 0;
    while i < known.len() {
        calls[known[i].0 / 4 - 2] = known[i].1;
        i += 1;
    }
    Thing { own: [0; 2], calls }
}

/// The same table with some more places filled.
const fn with<const CALLS: usize>(mut thing: Thing<CALLS>, more: &[(usize, Call)]) -> Thing<CALLS> {
    let mut i = 0;
    while i < more.len() {
        thing.calls[more[i].0 / 4 - 2] = more[i].1;
        i += 1;
    }
    thing
}

static MAIN: Thing<28> = thing(&[
    (0x34, Call { give: get_layer }),
    (0x6c, Call { one: fine }), // WaitIdle
]);
static LAYER: Thing<40> = thing(&[
    (
        0x20,
        Call {
            give_first: get_surface,
        },
    ),
    (0x28, Call { one: fine }), // SetCooperativeLevel
    (0x2c, Call { two: get_form }),
    // What a program asks of the whole layer. `screen` has its own answer to each: one size, all of
    // it seen, black behind it and no pointer.
    (0x34, Call { one: fine }), // SetConfiguration
    (0x44, Call { one: fine }), // SetOpacity
    (0x64, Call { one: fine }), // SetBackgroundMode
    (0x6c, Call { one: fine }), // SetBackgroundColor
    (0x78, Call { give: make_window }),
    (0x80, Call { one: fine }), // EnableCursor
]);
static WINDOW: Thing<55> = with(
    thing(&[
        (
            0x24,
            Call {
                give_first: get_surface,
            },
        ),
        (0x40, Call { one: fine }), // SetOptions
        (0x44, Call { two: get_zero }),
        (0x54, Call { one: fine }), // SetOpacity
        (0x70, Call { one: fine }), // SetBounds
    ]),
    crate::WINDOW_MORE,
);
static SURFACE: Thing<68> = thing(&[
    (0x10, Call { two: get_abilities }),
    (0x18, Call { three: get_size }),
    (0x20, Call { two: get_pixels }),
    (0x34, Call { four: lock }),
    (0x3c, Call { one: fine }), // Unlock
    (0x40, Call { one: flip }),
    (0x48, Call { one: fine }), // Clear: `screen` has done it.
    (0x114, Call { two: get_place }),
]);

pub fn object<const CALLS: usize>(thing: &'static Thing<CALLS>) -> This {
    (&raw const *thing).cast_mut().cast()
}

pub unsafe extern "C" fn fine(_: This) -> i32 {
    OK
}
/// Stands in every place that nobody has needed so far. Each of them knows its own.
unsafe extern "C" fn unknown<const PLACE: usize>(this: This) -> i32 {
    let object = match this {
        it if it == object(&MAIN) => "DirectFB",
        it if it == object(&LAYER) => "the layer",
        it if it == object(&WINDOW) => "the window",
        it if it == object(&SURFACE) => "the surface",
        _ => "another object",
    };
    say(&format!("nothing is at {PLACE:#x} of {object}"));
    UNSUPPORTED
}
macro_rules! unknown {
    ($($number:literal)*) => { [$(Call { one: unknown::<{ $number * 4 + 8 }> }),*] };
}
/// As many as the longest table has.
const UNKNOWN: [Call; 68] = unknown![
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67
];

#[unsafe(no_mangle)]
extern "C" fn DirectFBInit(_: This, _: This) -> i32 {
    OK
}
#[unsafe(no_mangle)]
unsafe extern "C" fn DirectFBCreate(out: *mut This) -> i32 {
    // SAFETY: here and below, the library gives a place for each answer.
    unsafe { *out = object(&MAIN) };
    OK
}
#[unsafe(no_mangle)]
unsafe extern "C" fn DirectFBErrorFatal(what: *const c_char, error: i32) -> ! {
    // SAFETY: the library passes a text of its own.
    let what = unsafe { CStr::from_ptr(what) }.to_string_lossy();
    say(&format!("no picture, error {error}: {what}"));
    std::process::abort()
}

unsafe extern "C" fn get_layer(_: This, _: u32, out: *mut This) -> i32 {
    unsafe { *out = object(&LAYER) };
    OK
}
/// `DFBDisplayLayerConfig`: which fields count, width, height, pixels and four more.
unsafe extern "C" fn get_form(_: This, out: *mut u32) -> i32 {
    unsafe {
        out.cast::<[u32; 8]>()
            .write([7, WIDTH, HEIGHT, ARGB, 0, 0, 0, 0])
    };
    OK
}

/// Which frame is next, and what the library knows of them.
///
/// It asks for three places when it begins, and flips to get from one to the next. In Chromium these
/// are 0, 1 and 2. Cobalt has flipped once itself by then, for its own window, and they are 1, 2 and 0.
/// So only all three places together say that `Flip` means a picture from now on.
struct Frames {
    /// The frame that the chip draws next. While the library asks, it is the one asked for.
    next: u32,
    /// One bit for each frame whose place the library knows.
    known: u32,
}
static FRAMES: Mutex<Frames> = Mutex::new(Frames::NEW);

impl Frames {
    const NEW: Self = Self { next: 0, known: 0 };

    fn place(&mut self) -> u32 {
        self.known |= 1 << self.next;
        MEMORY + OFFSET + self.next * FRAME
    }

    /// Go to the next frame. The one that is finished, if it has a picture.
    fn flip(&mut self) -> Option<u8> {
        let finished = self.next;
        self.next = (finished + 1) % COUNT;
        (self.known == (1 << COUNT) - 1).then_some(finished as u8)
    }
}

unsafe extern "C" fn make_window(_: This, _: u32, out: *mut This) -> i32 {
    *FRAMES.lock().unwrap() = Frames::NEW;
    unsafe { *out = object(&WINDOW) };
    OK
}
unsafe extern "C" fn get_surface(_: This, out: *mut This) -> i32 {
    unsafe { *out = object(&SURFACE) };
    OK
}
unsafe extern "C" fn get_zero(_: This, out: *mut u32) -> i32 {
    unsafe { *out = 0 };
    OK
}
unsafe extern "C" fn get_abilities(_: This, out: *mut u32) -> i32 {
    unsafe { *out = TRIPLE };
    OK
}
unsafe extern "C" fn get_size(_: This, width: *mut u32, height: *mut u32) -> i32 {
    unsafe { (*width, *height) = (WIDTH, HEIGHT) };
    OK
}
unsafe extern "C" fn get_pixels(_: This, out: *mut u32) -> i32 {
    unsafe { *out = ARGB };
    OK
}
/// The library only wants to know the length of a row. The processor has no way to the frames.
unsafe extern "C" fn lock(_: This, _: u32, pixels: *mut *mut u32, row: *mut u32) -> i32 {
    unsafe { (*pixels, *row) = (std::ptr::null_mut(), ROW) };
    OK
}
unsafe extern "C" fn get_place(_: This, out: *mut u32) -> i32 {
    unsafe { *out = FRAMES.lock().unwrap().place() };
    OK
}

/// The next frame is finished. Before the first picture, the library also calls this to get from
/// one frame to the next, and there is nothing to show yet.
unsafe extern "C" fn flip(_: This) -> i32 {
    let picture = FRAMES.lock().unwrap().flip();
    if picture.is_none_or(show) {
        OK
    } else {
        FAILURE
    }
}

/// Whether such a movie loads or plays. The media side says so.
pub static HEAVY: AtomicBool = AtomicBool::new(false);
static PACE: Mutex<Pace> = Mutex::new(Pace(None));

/// When the last frame came on the screen.
///
/// To draw a page 60 times per second takes more than one of the four processors and much of the
/// memory's time. A movie in 1440p or 4K at 60 pictures per second needs both, and in 4K with VP9 every
/// movie does. That is so above all in its first seconds, while the receiver fills its memory and the
/// title and the controls move on the screen. So a page over such a movie leaves out every second
/// picture of the screen. The receiver follows by itself, because it does not draw more than two
/// frames ahead.
struct Pace(Option<Instant>);

impl Pace {
    /// More than one picture of the screen at 48 per second or faster and less than two at 60. The
    /// screen helper waits for the beginning of the next one.
    const REST: Duration = Duration::from_millis(24);

    /// How long the next frame has to wait.
    fn rest(&self, now: Instant, is_heavy: bool) -> Duration {
        let end = self.0.filter(|_| is_heavy).map(|last| last + Self::REST);
        end.map_or(Duration::ZERO, |end| end.saturating_duration_since(now))
    }
}

/// Have a frame shown, and wait until it is on the screen.
fn show(frame: u8) -> bool {
    let mut pace = PACE.lock().unwrap();
    sleep(pace.rest(Instant::now(), HEAVY.load(Relaxed)));
    let shown = exchange(frame);
    pace.0 = Some(Instant::now());
    shown
}

fn exchange(frame: u8) -> bool {
    let mut answer = !SHOWN;
    // SAFETY: the kernel reads and writes one byte. If `screen` is gone, both calls end at once.
    let got = unsafe {
        libc::send(SCREEN, (&raw const frame).cast(), 1, libc::MSG_NOSIGNAL);
        libc::recv(SCREEN, (&raw mut answer).cast(), 1, 0)
    };
    got == 1 && answer == SHOWN
}

const DEVICE: &CStr = c"/dev/hidtv2dge";
/// `FBIOGET_FSCREENINFO`: 68 bytes about the screen memory.
const ABOUT: c_ulong = 0x4602;
static STAND_IN: AtomicI32 = AtomicI32::new(-1);

/// `open`, as programs call it that were built with checks.
#[unsafe(no_mangle)]
unsafe extern "C" fn __open_2(path: *const c_char, flags: c_int) -> c_int {
    // SAFETY: the caller passes a path that ends with a 0.
    unsafe {
        if CStr::from_ptr(path) != DEVICE {
            return libc::open(path, flags);
        }
        // The library maps the memory but does not touch it. This gives it empty memory instead.
        let file = libc::open(c"/dev/zero".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
        STAND_IN.store(file, Relaxed);
        file
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ioctl(file: c_int, request: c_ulong, argument: *mut u32) -> c_int {
    if request == ABOUT && file == STAND_IN.load(Relaxed) {
        let mut about = [0; 17];
        // After a name of 16 bytes: where the memory begins and its length. Then the length of a row.
        (about[4], about[5], about[11]) = (MEMORY + OFFSET, COUNT * FRAME, ROW);
        // SAFETY: the caller has room for the answer to this question.
        unsafe { argument.cast::<[u32; 17]>().write(about) };
        return 0;
    }
    // SAFETY: the caller answers for its own question to the kernel.
    unsafe { libc::syscall(libc::SYS_ioctl, file, request, argument) as c_int }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_begin_when_all_places_are_known_in_whatever_order() {
        // Chromium: a place, and a flip to the next.
        let mut frames = Frames::NEW;
        for place in 0..COUNT {
            assert_eq!(frames.place(), MEMORY + OFFSET + place * FRAME);
            if place + 1 < COUNT {
                assert_eq!(frames.flip(), None);
            }
        }
        assert_eq!([(); 4].map(|()| frames.flip()), [2, 0, 1, 2].map(Some));
        // Cobalt: a flip first, and so frame 0 is the last one asked for.
        let mut frames = Frames::NEW;
        for place in [1, 2, 0] {
            assert_eq!(frames.flip(), None);
            assert_eq!(frames.place(), MEMORY + OFFSET + place * FRAME);
        }
        assert_eq!([(); 4].map(|()| frames.flip()), [0, 1, 2, 0].map(Some));
    }

    #[test]
    fn only_a_page_over_a_heavy_movie_leaves_out_every_second_picture() {
        let begin = Instant::now();
        let mut pace = Pace(None);
        assert_eq!(pace.rest(begin, true), Duration::ZERO, "the first frame");
        pace.0 = Some(begin);
        for rate in [48.0, 50.0, 60.0] {
            let picture = Duration::from_secs_f64(1.0 / rate);
            let next = begin + picture / 4;
            assert_eq!(pace.rest(next, false), Duration::ZERO);
            let end = next + pace.rest(next, true) - begin;
            assert!(end > picture && end < picture * 2, "{rate}: {end:?}");
        }
        assert_eq!(pace.rest(begin + Pace::REST * 2, true), Duration::ZERO);
    }
}
