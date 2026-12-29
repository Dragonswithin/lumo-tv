// SPDX-License-Identifier: GPL-2.0-or-later
//! The library through which Google's Cast receiver draws: `libcast_graphics_1.0.so`.
//!
//! The receiver asks for a `CastEglPlatform` of Chromium's `chromecast/public` and draws with
//! OpenGL ES into the window that it gets from there. The graphics chip belongs to its maker's
//! `libMali.so`, which has both EGL and OpenGL ES. How the pictures get from there to the screen is
//! in `directfb`.
//!
//! The receiver looks for each function in the library for EGL first and then in the one for OpenGL
//! ES. This file gives itself as the first. It has only the five functions below, so everything else
//! comes straight from the chip's library. That is how a finished page passes through here, and
//! `straight` gives it the colors that the layer expects.
//!
//! The receiver ends a page with a fence, sends its drawings off and then swaps. The correction has
//! to come before the fence. After it, the graphics chip would go over the whole screen again.
use crate::cxx::{Table, This, end, free, make};
use crate::frames::{HEIGHT, SCREEN, WIDTH};
use crate::say;
use crate::straight::{Gl, Straight};
use std::ffi::{CStr, c_void};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

const LIBRARY: &CStr = c"libMali.so";

/// Whether Lumo puts the page over a movie by software, which needs the receiver's own colors. The
/// media side says so. In every other case the page goes to the layer as it is. It can stand still
/// for a whole movie, so it cannot wait for one to get its colors.
pub static COMPOSED: AtomicBool = AtomicBool::new(false);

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
        egl: this_library,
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
/// This file as a library. If the loader does not find it, the receiver gets the chip's library for
/// EGL as well. Then only the correction is missing.
unsafe extern "C" fn this_library(this: This) -> *mut c_void {
    // SAFETY: the place is one of this library, and the loader keeps the name that it answers with.
    unsafe {
        let mut about: libc::Dl_info = std::mem::zeroed();
        if libc::dladdr((&raw const PLATFORM).cast(), &mut about) != 0 {
            let own = libc::dlopen(about.dli_fname, libc::RTLD_NOW | libc::RTLD_NOLOAD);
            if !own.is_null() {
                return own;
            }
        }
        say("the pages keep the receiver's colors");
        library(this)
    }
}
/// A function of the chip's library, or 0 if it has none of that name.
fn find(name: &CStr) -> *mut c_void {
    // SAFETY: the name ends with a 0.
    unsafe { libc::dlsym(library(null_mut()), name.as_ptr()) }
}
unsafe extern "C" fn finder(_: This) -> *mut c_void {
    find(c"eglGetProcAddress")
}

type Fence = unsafe extern "C" fn(This, u32, *const i32) -> This;

/// What stands behind the five functions, and what the correction needs.
struct Driver {
    display: unsafe extern "C" fn(This) -> This,
    terminate: unsafe extern "C" fn(This) -> u32,
    destroy: unsafe extern "C" fn(This, This) -> u32,
    context: unsafe extern "C" fn() -> This,
    surface: unsafe extern "C" fn(i32) -> This,
    swap: unsafe extern "C" fn(This, This) -> u32,
    /// Not every library has fences. The receiver only asks for one if this library offers them.
    fence: Option<Fence>,
    gl: Option<Gl>,
}
/// Which surface `eglGetCurrentSurface` is asked for: the one that is drawn to.
const DRAW: i32 = 0x3059;

impl Driver {
    /// # Safety
    /// `find` answers with the functions of EGL and OpenGL ES that have these names, or with 0.
    unsafe fn load(find: impl Fn(&CStr) -> *mut c_void) -> Option<Self> {
        let egl = |name| Some(find(name)).filter(|place| !place.is_null());
        // SAFETY: the types are those of `egl.h`, where every argument here is one word.
        unsafe {
            Some(Self {
                display: std::mem::transmute::<This, unsafe extern "C" fn(This) -> This>(egl(
                    c"eglGetDisplay",
                )?),
                terminate: std::mem::transmute::<This, unsafe extern "C" fn(This) -> u32>(egl(
                    c"eglTerminate",
                )?),
                destroy: std::mem::transmute::<This, unsafe extern "C" fn(This, This) -> u32>(egl(
                    c"eglDestroyContext",
                )?),
                context: std::mem::transmute::<This, unsafe extern "C" fn() -> This>(egl(
                    c"eglGetCurrentContext",
                )?),
                surface: std::mem::transmute::<This, unsafe extern "C" fn(i32) -> This>(egl(
                    c"eglGetCurrentSurface",
                )?),
                swap: std::mem::transmute::<This, unsafe extern "C" fn(This, This) -> u32>(egl(
                    c"eglSwapBuffers",
                )?),
                fence: egl(c"eglCreateSyncKHR").map(|it| std::mem::transmute::<This, Fence>(it)),
                gl: Gl::load(&find),
            })
        }
    }
}

fn driver() -> Option<&'static Driver> {
    static DRIVER: OnceLock<Option<Driver>> = OnceLock::new();
    // SAFETY: the chip's library has the functions of the two standards.
    DRIVER
        .get_or_init(|| unsafe { Driver::load(find) })
        .as_ref()
}

/// The correction, and how far the present page is.
#[derive(Default)]
struct Correction {
    /// The drawing and the context that it was made in, by its address. One that the chip's library
    /// cannot make is not tried again for each picture.
    made: Option<(usize, Option<Straight>)>,
    /// The receiver's window, by its address. It is the only surface that is ever swapped.
    window: usize,
    /// Whether the page that is in the window now has its colors already.
    done: bool,
}
static CORRECTION: Mutex<Correction> = Mutex::new(Correction {
    made: None,
    window: 0,
    done: false,
});

impl Correction {
    /// Correct the page in the window, unless that has been done.
    ///
    /// # Safety
    /// The page is complete, and its context and its window are current.
    unsafe fn correct(&mut self, driver: &Driver) {
        let (false, Some(gl)) = (self.done, &driver.gl) else {
            return;
        };
        self.done = true;
        // SAFETY: the parts of a correction are only used in their own context.
        unsafe {
            let context = (driver.context)().addr();
            if self.made.as_ref().is_none_or(|(of, _)| *of != context) {
                let made = Straight::prepare(gl);
                say(match made {
                    Some(_) => "the pages get the colors for the layer",
                    None => "the graphics library cannot correct the colors of the pages",
                });
                self.made = Some((context, made));
            }
            if let Some((_, Some(straight))) = &self.made {
                straight.convert(gl);
            }
        }
    }

    /// Correct the page that ends with the fence which comes next.
    ///
    /// # Safety
    /// This is the receiver's graphics thread. A fence in the window comes after a whole page.
    unsafe fn fence(&mut self, driver: &Driver) {
        // SAFETY: both questions change nothing.
        let ends = unsafe {
            (driver.surface)(DRAW).addr() == self.window
                && driver.gl.as_ref().is_some_and(|gl| gl.draws_to_surface())
        };
        if ends {
            // SAFETY: the context that draws to the window is the current one.
            unsafe { self.correct(driver) };
        }
    }

    /// Have the driver show the page. One without a fence is corrected here, and so is the first.
    ///
    /// # Safety
    /// The caller is about to swap this surface, in the context that is current.
    unsafe fn swap(
        &mut self,
        driver: &Driver,
        composed: bool,
        display: This,
        surface: This,
    ) -> u32 {
        // SAFETY: as the caller says.
        unsafe {
            if !composed {
                self.correct(driver);
            }
            self.window = surface.addr();
            self.done = false;
            (driver.swap)(display, surface)
        }
    }

    /// A later context can get the same address, but none of the names.
    fn forget(&mut self, context: This) {
        self.made.take_if(|(of, _)| *of == context.addr());
    }
}

/// The receiver has drawn a page and wants to hear when the graphics chip is done with it.
#[unsafe(no_mangle)]
unsafe extern "C" fn eglCreateSyncKHR(display: This, kind: u32, wishes: *const i32) -> This {
    let fence = driver().and_then(|driver| Some((driver, driver.fence?)));
    // SAFETY: the receiver calls this as the function of EGL.
    fence.map_or(null_mut(), |(driver, fence)| unsafe {
        if !COMPOSED.load(Relaxed) {
            CORRECTION.lock().unwrap().fence(driver);
        }
        fence(display, kind, wishes)
    })
}
#[unsafe(no_mangle)]
unsafe extern "C" fn eglSwapBuffers(display: This, surface: This) -> u32 {
    // SAFETY: as above.
    driver().map_or(0, |driver| unsafe {
        let composed = COMPOSED.load(Relaxed);
        CORRECTION
            .lock()
            .unwrap()
            .swap(driver, composed, display, surface)
    })
}
#[unsafe(no_mangle)]
unsafe extern "C" fn eglDestroyContext(display: This, context: This) -> u32 {
    CORRECTION.lock().unwrap().forget(context);
    // SAFETY: as above.
    driver().map_or(0, |driver| unsafe { (driver.destroy)(display, context) })
}
/// At its end, the receiver asks the library for EGL alone for this one and the next.
#[unsafe(no_mangle)]
unsafe extern "C" fn eglGetDisplay(native: This) -> This {
    // SAFETY: as above.
    driver().map_or(null_mut(), |driver| unsafe { (driver.display)(native) })
}
#[unsafe(no_mangle)]
unsafe extern "C" fn eglTerminate(display: This) -> u32 {
    // SAFETY: as above.
    driver().map_or(0, |driver| unsafe { (driver.terminate)(display) })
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

#[cfg(test)]
mod tests;
