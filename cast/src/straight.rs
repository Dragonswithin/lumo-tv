// SPDX-License-Identifier: GPL-2.0-or-later
//! Gives a page the colors that the screen's layer expects.
//!
//! The receiver writes colors that are already multiplied by their opacity. The layer multiplies
//! them once more, so white at 30 % would look like 9 %. It shows wherever the page lets something
//! through: a movie on the chip's own plane below, or black without one. So one more drawing at the
//! end of each picture divides the colors by their opacity.
//!
//! The graphics chip works on small tiles, in memory of its own. The drawing takes the color from
//! there (`GL_ARM_shader_framebuffer_fetch`), so nothing is copied. On the TV this took 1 to 3 ms
//! for the whole screen, and a second pass over a texture 15 ms.
//!
//! `graphics` calls this on the receiver's graphics thread, in the receiver's own context, when a
//! page is complete but not yet sent off with its fence. Later, the chip would have to load the
//! whole picture into its tiles once more. The receiver remembers its settings and does not ask for
//! them again, so `convert` puts all of them back.
use crate::frames::{HEIGHT, WIDTH};
use std::ffi::{CStr, c_char, c_void};
use std::ptr::null;

macro_rules! functions {
    ($($name:ident($($argument:ty),*) $(-> $answer:ty)?;)*) => {
        /// The functions of OpenGL ES that this needs, under their own names.
        #[allow(non_snake_case)]
        pub struct Gl {
            $($name: unsafe extern "C" fn($($argument),*) $(-> $answer)?,)*
        }

        impl Gl {
            /// All of them, or nothing if one is missing.
            ///
            /// # Safety
            /// `find` answers with the function of that name in OpenGL ES 2, or with 0.
            pub unsafe fn load(find: impl Fn(&CStr) -> *mut c_void) -> Option<Self> {
                Some(Self {
                    $($name: {
                        let name = concat!(stringify!($name), "\0").as_bytes();
                        let place = find(CStr::from_bytes_with_nul(name).ok()?);
                        if place.is_null() {
                            return None;
                        }
                        // SAFETY: the caller answers for the function behind the name.
                        unsafe {
                            std::mem::transmute::<
                                *mut c_void,
                                unsafe extern "C" fn($($argument),*) $(-> $answer)?,
                            >(place)
                        }
                    },)*
                })
            }
        }
    };
}

functions! {
    glAttachShader(u32, u32);
    glBindAttribLocation(u32, u32, *const c_char);
    glBindBuffer(u32, u32);
    glBindFramebuffer(u32, u32);
    glBindVertexArrayOES(u32);
    glBufferData(u32, isize, *const c_void, u32);
    glColorMask(u8, u8, u8, u8);
    glCompileShader(u32);
    glCreateProgram() -> u32;
    glCreateShader(u32) -> u32;
    glDeleteProgram(u32);
    glDeleteShader(u32);
    glDisable(u32);
    glDrawArrays(u32, i32, i32);
    glEnable(u32);
    glEnableVertexAttribArray(u32);
    glGenBuffers(i32, *mut u32);
    glGenVertexArraysOES(i32, *mut u32);
    glGetIntegerv(u32, *mut i32);
    glGetProgramiv(u32, u32, *mut i32);
    glGetString(u32) -> *const c_char;
    glIsEnabled(u32) -> u8;
    glLinkProgram(u32);
    glShaderSource(u32, i32, *const *const c_char, *const i32);
    glUseProgram(u32);
    glVertexAttribPointer(u32, i32, u32, u8, i32, *const c_void);
    glViewport(i32, i32, i32, i32);
}

impl Gl {
    /// Whether drawings go to the current surface and not to a texture.
    ///
    /// # Safety
    /// A context of the same library is current on this thread.
    pub unsafe fn draws_to_surface(&self) -> bool {
        // SAFETY: the answer is one number.
        unsafe { get(self, FRAMEBUFFER_BINDING) == [0] }
    }
}

// The numbers are those of `gl2.h` and `gl2ext.h`.
const ARRAY_BUFFER: u32 = 0x8892;
const ARRAY_BUFFER_BINDING: u32 = 0x8894;
const COLOR_WRITEMASK: u32 = 0x0c23;
const CURRENT_PROGRAM: u32 = 0x8b8d;
const EXTENSIONS: u32 = 0x1f03;
const FLOAT: u32 = 0x1406;
const FRAGMENT_SHADER: u32 = 0x8b30;
const FRAMEBUFFER: u32 = 0x8d40;
const FRAMEBUFFER_BINDING: u32 = 0x8ca6;
const LINK_STATUS: u32 = 0x8b82;
const STATIC_DRAW: u32 = 0x88e4;
const TRIANGLES: u32 = 4;
const VERTEX_ARRAY_BINDING: u32 = 0x85b5;
const VERTEX_SHADER: u32 = 0x8b31;
const VIEWPORT: u32 = 0x0ba2;

/// What could keep the drawing from a pixel or mix its color: blending, scissors, depth, stencil,
/// culling and the two kinds of coverage.
const IN_THE_WAY: [u32; 7] = [0x0be2, 0x0c11, 0x0b71, 0x0b90, 0x0b44, 0x809e, 0x80a0];

const FETCH: &str = "GL_ARM_shader_framebuffer_fetch";
/// One triangle that reaches beyond the screen. Two would meet in the middle and share pixels.
const CORNERS: [f32; 6] = [-1.0, -1.0, 3.0, -1.0, -1.0, 3.0];
const PLACE: &CStr = c"attribute vec2 corner; void main(){gl_Position=vec4(corner,0.0,1.0);}";
/// The least opacity above 0 is 1/255. Where there is none, the color is 0 and stays 0.
const DIVIDE: &CStr = c"#extension GL_ARM_shader_framebuffer_fetch : require
precision mediump float;
void main(){vec4 c=gl_LastFragColorARM;gl_FragColor=vec4(c.rgb/max(c.a,1.0/255.0),c.a);}";

/// The drawing in one context of the receiver. Its parts end with that context.
pub struct Straight {
    program: u32,
    corners: u32,
}

impl Straight {
    /// Nothing if the chip's library cannot do it. Then the page stays as the receiver drew it.
    ///
    /// # Safety
    /// The receiver's context is current on this thread, and `gl` belongs to the same library.
    pub unsafe fn prepare(gl: &Gl) -> Option<Self> {
        // SAFETY: the texts end with a 0, and each place has room for the one number asked for.
        // The names come from the library and belong to nobody else.
        unsafe {
            let offers = (gl.glGetString)(EXTENSIONS);
            if offers.is_null()
                || !CStr::from_ptr(offers)
                    .to_string_lossy()
                    .split(' ')
                    .any(|name| name == FETCH)
            {
                return None;
            }
            let program = (gl.glCreateProgram)();
            for (kind, text) in [(VERTEX_SHADER, PLACE), (FRAGMENT_SHADER, DIVIDE)] {
                let shader = (gl.glCreateShader)(kind);
                (gl.glShaderSource)(shader, 1, &text.as_ptr(), null());
                (gl.glCompileShader)(shader);
                (gl.glAttachShader)(program, shader);
                // It stays for as long as the program needs it.
                (gl.glDeleteShader)(shader);
            }
            (gl.glBindAttribLocation)(program, 0, c"corner".as_ptr());
            (gl.glLinkProgram)(program);
            let mut linked = 0;
            (gl.glGetProgramiv)(program, LINK_STATUS, &mut linked);
            if linked == 0 {
                (gl.glDeleteProgram)(program);
                return None;
            }
            let [array] = get(gl, VERTEX_ARRAY_BINDING);
            let [buffer] = get(gl, ARRAY_BUFFER_BINDING);
            let (mut corners, mut numbers) = (0, 0);
            (gl.glGenVertexArraysOES)(1, &mut corners);
            (gl.glGenBuffers)(1, &mut numbers);
            (gl.glBindVertexArrayOES)(corners);
            (gl.glBindBuffer)(ARRAY_BUFFER, numbers);
            (gl.glBufferData)(
                ARRAY_BUFFER,
                size_of_val(&CORNERS) as isize,
                CORNERS.as_ptr().cast(),
                STATIC_DRAW,
            );
            (gl.glEnableVertexAttribArray)(0);
            (gl.glVertexAttribPointer)(0, 2, FLOAT, 0, 0, null());
            (gl.glBindVertexArrayOES)(array as u32);
            (gl.glBindBuffer)(ARRAY_BUFFER, buffer as u32);
            Some(Self { program, corners })
        }
    }

    /// Divide the colors of the finished window by their opacity.
    ///
    /// # Safety
    /// As for `prepare`, with the context that this was made in and the window as its surface.
    pub unsafe fn convert(&self, gl: &Gl) {
        // SAFETY: each place has room for the numbers asked for.
        unsafe {
            let [target] = get(gl, FRAMEBUFFER_BINDING);
            let [program] = get(gl, CURRENT_PROGRAM);
            let [array] = get(gl, VERTEX_ARRAY_BINDING);
            let [x, y, width, height] = get(gl, VIEWPORT);
            let mask: [i32; 4] = get(gl, COLOR_WRITEMASK);
            let was_on = IN_THE_WAY.map(|what| (gl.glIsEnabled)(what) != 0);

            (gl.glBindFramebuffer)(FRAMEBUFFER, 0);
            (gl.glViewport)(0, 0, WIDTH as i32, HEIGHT as i32);
            (gl.glColorMask)(1, 1, 1, 1);
            for (what, on) in IN_THE_WAY.into_iter().zip(was_on) {
                if on {
                    (gl.glDisable)(what);
                }
            }
            (gl.glUseProgram)(self.program);
            (gl.glBindVertexArrayOES)(self.corners);
            (gl.glDrawArrays)(TRIANGLES, 0, 3);

            (gl.glBindVertexArrayOES)(array as u32);
            (gl.glUseProgram)(program as u32);
            for (what, on) in IN_THE_WAY.into_iter().zip(was_on) {
                if on {
                    (gl.glEnable)(what);
                }
            }
            let [red, green, blue, opacity] = mask.map(|on| u8::from(on != 0));
            (gl.glColorMask)(red, green, blue, opacity);
            (gl.glViewport)(x, y, width, height);
            (gl.glBindFramebuffer)(FRAMEBUFFER, target as u32);
        }
    }
}

/// The answer to `glGetIntegerv`. `N` is the number of values that `what` has.
unsafe fn get<const N: usize>(gl: &Gl, what: u32) -> [i32; N] {
    let mut values = [0; N];
    // SAFETY: the caller chose `N` for `what`.
    unsafe { (gl.glGetIntegerv)(what, values.as_mut_ptr()) };
    values
}

#[cfg(test)]
pub mod tests;
