// SPDX-License-Identifier: GPL-2.0-or-later
//! What the browser asks about the screen and the sound: its `AvSettings`.
//!
//! It only needs the size of the screen and the steps of the volume. Every other question gets
//! zero, which is "no" or "unknown". The volume and the input belong to the base. Nothing here
//! changes anything.
use crate::cxx::{Object, Table, This, end};
use crate::frames::{HEIGHT, WIDTH};
use crate::keep;
use std::ffi::c_void;

/// One step of 100 for a volume that runs from 0 to 1.
const STEP: f32 = 0.01;

type Unused = unsafe extern "C" fn(This) -> usize;

#[repr(C)]
struct Settings {
    end: unsafe extern "C" fn(This) -> This,
    free: unsafe extern "C" fn(This),
    before: [Unused; 7],
    volume_step: unsafe extern "C" fn(This, *mut f32) -> bool,
    between: [Unused; 6],
    screen_size: unsafe extern "C" fn(This, *mut i32, *mut i32) -> bool,
    after: [Unused; 24],
}

unsafe extern "C" fn nothing(_: This) -> usize {
    0
}
unsafe extern "C" fn volume_step(_: This, step: *mut f32) -> bool {
    // SAFETY: the browser gives a place for the answer.
    unsafe { *step = STEP };
    true
}
unsafe extern "C" fn screen_size(_: This, width: *mut i32, height: *mut i32) -> bool {
    // SAFETY: as above.
    unsafe { (*width, *height) = (WIDTH as i32, HEIGHT as i32) };
    true
}

static SETTINGS: Table<Settings> = Table {
    offset: 0,
    kind: 0,
    calls: Settings {
        end,
        free: keep,
        before: [nothing; 7],
        volume_step,
        between: [nothing; 6],
        screen_size,
        after: [nothing; 24],
    },
};
static THE_SETTINGS: Object<Settings, ()> = Object {
    calls: &SETTINGS.calls,
    data: (),
};

#[unsafe(export_name = "_ZN10chromecast15AvSettingsShlib6CreateERKNSt3__16vectorINS1_12basic_stringIcNS1_11char_traitsIcEENS1_9allocatorIcEEEENS6_IS8_EEEE")]
extern "C" fn create(_: This) -> *const c_void {
    (&raw const THE_SETTINGS).cast()
}
