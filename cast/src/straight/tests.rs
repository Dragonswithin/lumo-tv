// SPDX-License-Identifier: GPL-2.0-or-later
//! Checks `straight`, and the fence and the swap in `graphics`, against a small stand-in for the
//! chip's library.
//!
//! `Chip` keeps the settings of one context and writes down each drawing with the settings that it
//! met. It draws nothing. Whether the colors are right is a question for the emulator and the TV.
//! Every test runs on a thread of its own, so each has its own chip.
use super::*;
use std::cell::RefCell;
use std::collections::BTreeSet;

/// What a program can change in a context, as far as `straight` touches it.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub target: u32,
    pub program: u32,
    pub array: u32,
    pub buffer: u32,
    pub view: [i32; 4],
    pub mask: [u8; 4],
    pub on: BTreeSet<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Draw(Settings, [i32; 2]),
    Swap,
    Destroyed(usize),
}

pub struct Chip {
    pub settings: Settings,
    pub offers: &'static CStr,
    pub links: bool,
    pub context: usize,
    /// The one that is drawn to. The tests swap number 12.
    pub surface: usize,
    pub events: Vec<Event>,
    pub programs: BTreeSet<u32>,
    names: u32,
}

/// The settings of a page that is being drawn: nothing is as `convert` needs it.
fn busy() -> Settings {
    Settings {
        target: 7,
        program: 5,
        array: 3,
        buffer: 9,
        view: [10, 20, 300, 40],
        mask: [1, 1, 1, 0],
        // Dithering is the last one. It is not in the way.
        on: [0x0be2, 0x0c11, 0x0b90, 0x0bd0].into(),
    }
}

thread_local! {
    pub static CHIP: RefCell<Chip> = RefCell::new(Chip {
        settings: busy(),
        offers: c"GL_OES_vertex_array_object GL_ARM_shader_framebuffer_fetch GL_KHR_debug",
        links: true,
        context: 1,
        surface: 12,
        events: Vec::new(),
        programs: BTreeSet::new(),
        names: 100,
    });
}

pub fn chip<T>(what: impl FnOnce(&mut Chip) -> T) -> T {
    CHIP.with_borrow_mut(what)
}
fn name() -> u32 {
    chip(|c| {
        c.names += 1;
        c.names
    })
}

unsafe extern "C" fn two(_: u32, _: u32) {}
unsafe extern "C" fn one(_: u32) {}
unsafe extern "C" fn attribute(_: u32, _: u32, _: *const c_char) {}
unsafe extern "C" fn bind_buffer(_: u32, to: u32) {
    chip(|c| c.settings.buffer = to);
}
unsafe extern "C" fn bind_target(_: u32, to: u32) {
    chip(|c| c.settings.target = to);
}
unsafe extern "C" fn bind_array(to: u32) {
    chip(|c| c.settings.array = to);
}
unsafe extern "C" fn data(_: u32, size: isize, from: *const c_void, _: u32) {
    // SAFETY: the caller has that many bytes there.
    let given = unsafe { std::slice::from_raw_parts(from.cast::<f32>(), size as usize / 4) };
    // Every pixel of the screen is inside: both sides next to the corner are twice its size.
    assert_eq!(given, [-1.0, -1.0, 3.0, -1.0, -1.0, 3.0]);
}
unsafe extern "C" fn mask(red: u8, green: u8, blue: u8, opacity: u8) {
    chip(|c| c.settings.mask = [red, green, blue, opacity]);
}
unsafe extern "C" fn program() -> u32 {
    let it = name();
    chip(|c| c.programs.insert(it));
    it
}
unsafe extern "C" fn shader(_: u32) -> u32 {
    name()
}
unsafe extern "C" fn end_program(it: u32) {
    assert!(chip(|c| c.programs.remove(&it)));
}
unsafe extern "C" fn off(what: u32) {
    chip(|c| c.settings.on.remove(&what));
}
unsafe extern "C" fn on(what: u32) {
    chip(|c| c.settings.on.insert(what));
}
unsafe extern "C" fn draw(kind: u32, first: i32, count: i32) {
    assert_eq!(kind, TRIANGLES);
    chip(|c| {
        c.events
            .push(Event::Draw(c.settings.clone(), [first, count]))
    });
}
unsafe extern "C" fn names(count: i32, to: *mut u32) {
    assert_eq!(count, 1);
    // SAFETY: the caller has room for one.
    unsafe { *to = name() };
}
unsafe extern "C" fn numbers(what: u32, to: *mut i32) {
    let values: Vec<i32> = chip(|c| {
        let s = &c.settings;
        match what {
            FRAMEBUFFER_BINDING => vec![s.target as i32],
            CURRENT_PROGRAM => vec![s.program as i32],
            VERTEX_ARRAY_BINDING => vec![s.array as i32],
            ARRAY_BUFFER_BINDING => vec![s.buffer as i32],
            VIEWPORT => s.view.to_vec(),
            COLOR_WRITEMASK => s.mask.map(i32::from).to_vec(),
            _ => panic!("a question for {what:#x}"),
        }
    });
    // SAFETY: the caller has room for as many values as the standard gives this name.
    unsafe { to.copy_from_nonoverlapping(values.as_ptr(), values.len()) };
}
unsafe extern "C" fn linked(_: u32, what: u32, to: *mut i32) {
    assert_eq!(what, LINK_STATUS);
    // SAFETY: the caller has room for one.
    unsafe { *to = i32::from(chip(|c| c.links)) };
}
unsafe extern "C" fn text(what: u32) -> *const c_char {
    assert_eq!(what, EXTENSIONS);
    chip(|c| c.offers.as_ptr())
}
unsafe extern "C" fn is_on(what: u32) -> u8 {
    chip(|c| c.settings.on.contains(&what)).into()
}
unsafe extern "C" fn source(_: u32, count: i32, from: *const *const c_char, sizes: *const i32) {
    assert!(count == 1 && sizes.is_null());
    // SAFETY: the caller has one text there that ends with a 0.
    let text = unsafe { CStr::from_ptr(*from) }.to_str().unwrap();
    assert!(text.contains("void main()"));
}
unsafe extern "C" fn use_program(it: u32) {
    chip(|c| c.settings.program = it);
}
unsafe extern "C" fn pointer(_: u32, size: i32, kind: u32, _: u8, step: i32, at: *const c_void) {
    assert!(size == 2 && kind == FLOAT && step == 0 && at.is_null());
    let own = chip(|c| c.settings.array > 100 && c.settings.buffer > 100);
    assert!(own, "the receiver's own corners would change");
}
unsafe extern "C" fn view(x: i32, y: i32, width: i32, height: i32) {
    chip(|c| c.settings.view = [x, y, width, height]);
}

pub fn find(name: &CStr) -> *mut c_void {
    match name.to_str().unwrap() {
        "glAttachShader" => two as *mut c_void,
        "glBindAttribLocation" => attribute as *mut c_void,
        "glBindBuffer" => bind_buffer as *mut c_void,
        "glBindFramebuffer" => bind_target as *mut c_void,
        "glBindVertexArrayOES" => bind_array as *mut c_void,
        "glBufferData" => data as *mut c_void,
        "glColorMask" => mask as *mut c_void,
        "glCreateProgram" => program as *mut c_void,
        "glCreateShader" => shader as *mut c_void,
        "glDeleteProgram" => end_program as *mut c_void,
        "glCompileShader" | "glDeleteShader" | "glEnableVertexAttribArray" | "glLinkProgram" => {
            one as *mut c_void
        }
        "glDisable" => off as *mut c_void,
        "glDrawArrays" => draw as *mut c_void,
        "glEnable" => on as *mut c_void,
        "glGenBuffers" | "glGenVertexArraysOES" => names as *mut c_void,
        "glGetIntegerv" => numbers as *mut c_void,
        "glGetProgramiv" => linked as *mut c_void,
        "glGetString" => text as *mut c_void,
        "glIsEnabled" => is_on as *mut c_void,
        "glShaderSource" => source as *mut c_void,
        "glUseProgram" => use_program as *mut c_void,
        "glVertexAttribPointer" => pointer as *mut c_void,
        "glViewport" => view as *mut c_void,
        _ => std::ptr::null_mut(),
    }
}

/// What the drawing has to meet, whatever the receiver was doing.
pub fn assert_whole_window(event: &Event) {
    let Event::Draw(met, count) = event else {
        panic!("{event:?} is no drawing");
    };
    assert_eq!((met.target, met.view), (0, [0, 0, 1920, 1080]));
    assert_eq!((met.mask, *count), ([1; 4], [0, 3]));
    assert!(met.on.iter().all(|what| !IN_THE_WAY.contains(what)));
    // Its own program and corners, not those of the receiver.
    assert!(met.program > 100 && met.array > 100);
}

#[test]
fn the_whole_window_is_converted_and_every_setting_is_back_afterwards() {
    // SAFETY: the stand-in has the functions of these names.
    unsafe {
        let gl = Gl::load(find).unwrap();
        let straight = Straight::prepare(&gl).unwrap();
        assert_eq!(chip(|c| c.settings.clone()), busy());
        for round in 1..=2 {
            straight.convert(&gl);
            assert_eq!(chip(|c| c.settings.clone()), busy());
            assert_eq!(chip(|c| c.events.len()), round);
            chip(|c| assert_whole_window(&c.events[round - 1]));
        }
        // The other way round: what was off has to stay off.
        chip(|c| {
            c.settings.on = [0x0b71, 0x0b44, 0x809e, 0x80a0].into();
            c.settings.target = 0;
        });
        let before = chip(|c| c.settings.clone());
        straight.convert(&gl);
        assert_eq!(chip(|c| c.settings.clone()), before);
        chip(|c| assert_whole_window(&c.events[2]));
    }
}

#[test]
fn a_library_without_the_way_to_read_a_tile_is_left_alone() {
    // SAFETY: as above.
    unsafe {
        let gl = Gl::load(find).unwrap();
        // The longer name says something about depth only.
        chip(|c| c.offers = c"GL_ARM_shader_framebuffer_fetch_depth_stencil GL_KHR_debug");
        assert!(Straight::prepare(&gl).is_none());
        chip(|c| {
            c.offers = c"GL_KHR_debug GL_ARM_shader_framebuffer_fetch";
            c.links = false;
        });
        assert!(Straight::prepare(&gl).is_none());
        chip(|c| {
            assert_eq!(c.settings, busy());
            assert!(c.events.is_empty() && c.programs.is_empty());
        });
        assert!(Gl::load(|_| std::ptr::null_mut()).is_none());
    }
}
