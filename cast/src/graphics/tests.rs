// SPDX-License-Identifier: GPL-2.0-or-later
//! Checks when `graphics` corrects a page: before its fence, once, and not for our own software.
//!
//! The stand-in for EGL here goes with the one for OpenGL ES in `straight::tests`, which keeps the
//! list of what happened. It has one display, number 11, and one window, number 12.
use super::*;
use crate::straight::tests::{Event, assert_whole_window, chip, find as find_gl};

unsafe extern "C" fn same(it: This) -> This {
    it
}
unsafe extern "C" fn fine(_: This) -> u32 {
    1
}
unsafe extern "C" fn context() -> This {
    std::ptr::without_provenance_mut(chip(|c| c.context))
}
unsafe extern "C" fn destroy(_: This, context: This) -> u32 {
    chip(|c| c.events.push(Event::Destroyed(context.addr())));
    1
}
unsafe extern "C" fn surface(which: i32) -> This {
    assert_eq!(which, DRAW);
    std::ptr::without_provenance_mut(chip(|c| c.surface))
}
unsafe extern "C" fn swap(display: This, surface: This) -> u32 {
    assert_eq!((display.addr(), surface.addr()), (11, 12));
    chip(|c| c.events.push(Event::Swap));
    1
}
unsafe extern "C" fn no_fence(_: This, _: u32, _: *const i32) -> This {
    unreachable!("only the exported function calls it")
}
fn find(name: &CStr) -> *mut c_void {
    match name.to_str().unwrap() {
        "eglGetDisplay" => same as *mut c_void,
        "eglTerminate" => fine as *mut c_void,
        "eglDestroyContext" => destroy as *mut c_void,
        "eglGetCurrentContext" => context as *mut c_void,
        "eglGetCurrentSurface" => surface as *mut c_void,
        "eglSwapBuffers" => swap as *mut c_void,
        "eglCreateSyncKHR" => no_fence as *mut c_void,
        _ => find_gl(name),
    }
}
fn show(driver: &Driver, correction: &mut Correction, composed: bool) -> Vec<Event> {
    let word = std::ptr::without_provenance_mut;
    // SAFETY: the stand-in takes any two words.
    assert_eq!(
        unsafe { correction.swap(driver, composed, word(11), word(12)) },
        1
    );
    chip(|c| std::mem::take(&mut c.events))
}
/// How often the page is corrected at its fence, and what happens at the swap.
fn page(driver: &Driver, correction: &mut Correction, fences: usize) -> (usize, Vec<Event>) {
    for _ in 0..fences {
        // SAFETY: the stand-in has no threads.
        unsafe { correction.fence(driver) };
    }
    let drawn = chip(|c| std::mem::take(&mut c.events));
    drawn.iter().for_each(assert_whole_window);
    (drawn.len(), show(driver, correction, false))
}

#[test]
fn a_page_is_corrected_before_its_fence_and_not_again_at_the_swap() {
    // SAFETY: the stand-in has the functions of these names.
    let driver = unsafe { Driver::load(find) }.unwrap();
    assert!(driver.fence.is_some());
    let mut correction = Correction::default();
    chip(|c| c.settings.target = 0);
    // Which surface is the window shows only at the first swap.
    let (early, first) = page(&driver, &mut correction, 1);
    assert_eq!((early, first.len()), (0, 2));
    for fences in [1, 1, 2] {
        assert_eq!(
            page(&driver, &mut correction, fences),
            (1, vec![Event::Swap])
        );
    }
    // One without a fence is not forgotten.
    let (early, last) = page(&driver, &mut correction, 0);
    assert_eq!((early, last.len(), &last[1]), (0, 2, &Event::Swap));
}

#[test]
fn a_fence_for_something_else_leaves_the_page_to_the_swap() {
    // SAFETY: as above.
    let driver = unsafe { Driver::load(find) }.unwrap();
    let mut correction = Correction::default();
    chip(|c| c.settings.target = 0);
    page(&driver, &mut correction, 1);
    // Half a page is in the window while the receiver draws a texture for it.
    chip(|c| c.settings.target = 7);
    let (early, rest) = page(&driver, &mut correction, 1);
    assert_eq!((early, rest.len()), (0, 2));
    chip(|c| (c.settings.target, c.surface) = (0, 13));
    let (early, rest) = page(&driver, &mut correction, 1);
    assert_eq!((early, rest.len()), (0, 2));
    chip(|c| c.surface = 12);
    assert_eq!(page(&driver, &mut correction, 1), (1, vec![Event::Swap]));
}

#[test]
fn software_that_begins_or_ends_within_a_page_leaves_no_wrong_page_behind() {
    // SAFETY: as above.
    let driver = unsafe { Driver::load(find) }.unwrap();
    let mut correction = Correction::default();
    chip(|c| c.settings.target = 0);
    // While software puts a movie under the pages, nobody calls `fence`. It ends before this swap.
    assert_eq!(show(&driver, &mut correction, true), [Event::Swap]);
    assert_eq!(show(&driver, &mut correction, false).len(), 2);
    // It begins again after a fence. The page is done then, and the next one stays as it is.
    // SAFETY: as above.
    unsafe { correction.fence(&driver) };
    assert_eq!(show(&driver, &mut correction, true).len(), 2);
    assert_eq!(show(&driver, &mut correction, true), [Event::Swap]);
    assert_eq!(page(&driver, &mut correction, 1), (1, vec![Event::Swap]));
}

#[test]
fn a_page_without_a_fence_is_corrected_once_and_not_for_our_own_software() {
    // SAFETY: the stand-in has the functions of these names.
    let driver = unsafe { Driver::load(find) }.unwrap();
    let mut correction = Correction::default();
    assert_eq!(show(&driver, &mut correction, true), [Event::Swap]);
    assert!(chip(|c| c.programs.is_empty()), "nothing is made too early");
    for _ in 0..3 {
        let events = show(&driver, &mut correction, false);
        assert_eq!((events.len(), &events[1]), (2, &Event::Swap));
        assert_whole_window(&events[0]);
    }
    assert_eq!(chip(|c| c.programs.len()), 1, "one program is enough");
    assert_eq!(show(&driver, &mut correction, true), [Event::Swap]);
}

#[test]
fn a_new_context_gets_its_own_correction_even_at_the_same_address() {
    // SAFETY: as above.
    let driver = unsafe { Driver::load(find) }.unwrap();
    let mut correction = Correction::default();
    let made = |correction: &mut Correction| {
        assert_eq!(show(&driver, correction, false).len(), 2);
        chip(|c| c.programs.len())
    };
    assert_eq!(made(&mut correction), 1);
    // The end of another context changes nothing.
    correction.forget(std::ptr::without_provenance_mut(2));
    assert_eq!(made(&mut correction), 1);
    correction.forget(std::ptr::without_provenance_mut(1));
    assert_eq!(made(&mut correction), 2);
    chip(|c| c.context = 2);
    assert_eq!(made(&mut correction), 3);
}

#[test]
fn without_a_correction_every_page_is_still_shown() {
    // SAFETY: as above.
    let driver = unsafe { Driver::load(find) }.unwrap();
    let mut correction = Correction::default();
    chip(|c| c.links = false);
    assert_eq!(show(&driver, &mut correction, false), [Event::Swap]);
    // It would link now, but the same context is not asked for every picture.
    chip(|c| c.links = true);
    assert_eq!(show(&driver, &mut correction, false), [Event::Swap]);

    // SAFETY: as above. This library has no OpenGL ES.
    let bare = unsafe {
        Driver::load(|name| {
            if name.to_bytes().starts_with(b"egl") {
                find(name)
            } else {
                null_mut()
            }
        })
    }
    .unwrap();
    assert_eq!(
        page(&bare, &mut Correction::default(), 1),
        (0, vec![Event::Swap])
    );
    // SAFETY: as above. The receiver does without fences if there are none.
    let plain = unsafe {
        Driver::load(|name| {
            find(name).map_addr(|at| if name == c"eglCreateSyncKHR" { 0 } else { at })
        })
    };
    assert!(plain.unwrap().fence.is_none());
    // SAFETY: as above. One without a swap cannot show anything.
    assert!(unsafe { Driver::load(find_gl) }.is_none());
}
