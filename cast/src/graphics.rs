// SPDX-License-Identifier: GPL-2.0-or-later
//! The library through which Google's Cast receiver draws: `libcast_graphics_1.0.so`.
//!
//! The receiver asks for a `CastEglPlatform` of Chromium's `chromecast/public` and draws with
//! OpenGL ES into the window that it gets from there. The graphics chip belongs to its maker's
//! `libMali.so`, which has both EGL and OpenGL ES. How the pictures get from there to the screen is
//! in `directfb`.
use crate::cxx::{Table, This, end, free, make};
use crate::frames::{HEIGHT, SCREEN, WIDTH};
use crate::say;
use std::ffi::{CStr, c_void};
use std::ptr::null_mut;

const LIBRARY: &CStr = c"libMali.so";

#[repr(C)]
struct Platform {
    end: unsafe extern "C" fn(This) -> This,
    free: unsafe extern "C" fn(This),
    choose: unsafe extern "C" fn(This, *const i32) -> *const i32,
    initialize: unsafe extern "C" fn(This) -> bool,
    egl: unsafe extern "C" fn(This) -> *mut c_void,
    gles: unsafe extern "C" fn(This) -> *mut c_void,
    finder: unsafe extern "C" fn(This) -> *mut c_void,
    display: unsafe extern "C" fn(This, *const [i32; 2]) -> *mut c_void,
    window: unsafe extern "C" fn(This, *mut c_void, *const [i32; 2]) -> *mut c_void,
}

/// What `libMali.so` takes as a window: this one says "make one of this size".
#[repr(C)]
struct Window {
    kind: u32,
    width: u16,
    height: u16,
    window: *mut c_void,
    surface: *mut c_void,
}
const HAS_SIZE: u32 = 3;

static PLATFORM: Table<Platform> = Table {
    offset: 0,
    kind: 0,
    calls: Platform {
        end,
        free: free::<Platform, ()>,
        choose,
        initialize,
        egl: library,
        gles: library,
        finder,
        display,
        window,
    },
};

/// The receiver's own wishes for the pixels are fine.
unsafe extern "C" fn choose(_: This, wishes: *const i32) -> *const i32 {
    wishes
}
unsafe extern "C" fn initialize(_: This) -> bool {
    // The programs that the receiver starts for its pages must not get the connection.
    // SAFETY: the call changes one flag of a file, or fails if there is no such file.
    unsafe { libc::fcntl(SCREEN, libc::F_SETFD, libc::FD_CLOEXEC) };
    true
}
unsafe extern "C" fn library(_: This) -> *mut c_void {
    // SAFETY: opening it again gives the same library. The receiver keeps it.
    unsafe {
        let library = libc::dlopen(LIBRARY.as_ptr(), libc::RTLD_NOW);
        let why = if library.is_null() {
            libc::dlerror()
        } else {
            null_mut()
        };
        if !why.is_null() {
            say(&CStr::from_ptr(why).to_string_lossy());
        }
        library
    }
}
unsafe extern "C" fn finder(this: This) -> *mut c_void {
    // SAFETY: the name ends with a 0. An answer of 0 means that there is no such function.
    unsafe { libc::dlsym(library(this), c"eglGetProcAddress".as_ptr()) }
}
/// There is only one screen, which EGL calls the default.
unsafe extern "C" fn display(_: This, _: *const [i32; 2]) -> *mut c_void {
    null_mut()
}
/// The receiver never gives a window back, and it makes one for each start.
unsafe extern "C" fn window(_: This, _: *mut c_void, size: *const [i32; 2]) -> *mut c_void {
    // SAFETY: the receiver passes a Size.
    say(&format!("a window of {:?}", unsafe { *size }));
    Box::into_raw(Box::new(Window {
        kind: HAS_SIZE,
        width: WIDTH as u16,
        height: HEIGHT as u16,
        window: null_mut(),
        surface: null_mut(),
    }))
    .cast()
}

#[unsafe(export_name = "_ZN10chromecast20CastEglPlatformShlib6CreateERKNSt3__16vectorINS1_12basic_stringIcNS1_11char_traitsIcEENS1_9allocatorIcEEEENS6_IS8_EEEE")]
extern "C" fn create(_: This) -> This {
    make(&PLATFORM.calls, ())
}

/// The layer and the frames have 1080 rows.
#[unsafe(export_name = "_ZN10chromecast23GraphicsPropertiesShlib11IsSupportedENS0_10ResolutionERKNSt3__16vectorINS2_12basic_stringIcNS2_11char_traitsIcEENS2_9allocatorIcEEEENS7_IS9_EEEE")]
extern "C" fn is_supported(resolution: i32, _: This) -> bool {
    const FULL_HD: i32 = 0;
    resolution == FULL_HD
}
