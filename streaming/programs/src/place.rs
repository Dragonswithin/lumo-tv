// SPDX-License-Identifier: GPL-2.0-or-later
//! Where the picture of a film is on the screen, `libtplfavctrlClient.so`.
//!
//! Cobalt says it with `SetAR` for each film. Netflix's program says it with `SetMPWinPosition`, and only
//! if `GetMPWinPosition` has not given the same place before. Both speak of a screen of a size that
//! comes with the place. The base wants it on one of 1920 by 1080, see `Film::move_to`.
use crate::film::with;
use crate::{DONE, FAILED, answer};
use std::sync::Mutex;

/// The picture fills the screen, or the program has a place for it.
const WHOLE: i32 = 10;
const IN_PLACE: i32 = 0x7e;
const SCREEN: [f32; 2] = [1920.0, 1080.0];

/// The end of what comes with a place. The other words have to do with the cut of the picture, and the
/// base shows all of it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct OnScreen {
    /// The edges of the whole screen: from 0 to its width, and from 0 to its height.
    screen: [[f32; 2]; 2],
    /// The edges of the picture on it, from the left and from the top.
    picture: [[f32; 2]; 2],
}

#[repr(C)]
pub struct Ratio {
    _more: [u32; 10],
    place: OnScreen,
}
#[repr(C)]
pub struct Window {
    _more: [u32; 18],
    place: OnScreen,
    _last: u32,
}

impl OnScreen {
    const ALL: Self = {
        let all = [[0.0, SCREEN[0]], [0.0, SCREEN[1]]];
        Self {
            screen: all,
            picture: all,
        }
    };

    /// The left, the top, the width and the height on the base's screen.
    fn area(&self) -> Option<[i16; 4]> {
        let mut area = [0; 4];
        for side in 0..2 {
            let scale = SCREEN[side] / self.screen[side][1];
            let [begin, end] = self.picture[side].map(|edge| (edge * scale).round());
            let is_possible =
                scale.is_finite() && end > begin && begin.abs().max(end.abs()) < 16_384.0;
            if !is_possible {
                return None;
            }
            area[side] = begin as i16;
            area[side + 2] = (end - begin) as i16;
        }
        Some(area)
    }
}

/// The last place that a program has given with `SetMPWinPosition`.
static WINDOW: Mutex<OnScreen> = Mutex::new(OnScreen::ALL);

fn show(place: &OnScreen) -> bool {
    let area = place.area();
    if let Some(area) = area {
        with(|film| film.move_to(area));
    }
    area.is_some()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_VCTRL_SetAR(_: u32, _: u32, way: i32, ratio: *const Ratio) -> i32 {
    answer(match way {
        WHOLE => show(&OnScreen::ALL),
        // SAFETY: this way comes with a place.
        IN_PLACE if !ratio.is_null() => show(unsafe { &(*ratio).place }),
        _ => false,
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_VCTRL_SetMPWinPosition(_: u32, window: *const Window) -> i32 {
    if window.is_null() {
        return FAILED;
    }
    // SAFETY: the program gives all words of it.
    let place = unsafe { (*window).place };
    let is_shown = show(&place);
    if is_shown {
        *WINDOW.lock().unwrap() = place;
    }
    answer(is_shown)
}
/// Only the place is answered. The program has values of its own for the other words.
#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_VCTRL_GetMPWinPosition(_: u32, window: *mut Window) -> i32 {
    if window.is_null() {
        return FAILED;
    }
    // SAFETY: as above.
    unsafe { (*window).place = *WINDOW.lock().unwrap() };
    DONE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_has_a_place_on_the_base_s_screen() {
        let mut place = OnScreen {
            screen: [[0.0, 3840.0], [0.0, 2160.0]],
            picture: [[200.0, 1160.0], [100.0, 640.0]],
        };
        assert_eq!(place.area(), Some([100, 50, 480, 270]));
        place.picture[0][1] = 200.0;
        assert_eq!(place.area(), None);
        place.screen = [[0.0; 2]; 2];
        assert_eq!(place.area(), None);
        assert_eq!(OnScreen::ALL.area(), Some([0, 0, 1920, 1080]));
    }

    #[test]
    fn both_programs_have_their_words_where_these_are_read() {
        assert_eq!(size_of::<Ratio>(), 18 * 4);
        assert_eq!(size_of::<Window>(), 27 * 4);
        let picture = std::mem::offset_of!(OnScreen, picture) / 4;
        assert_eq!(std::mem::offset_of!(Ratio, place) / 4 + picture, 14);
        assert_eq!(std::mem::offset_of!(Window, place) / 4 + picture, 22);
    }

    #[test]
    fn the_program_gets_back_the_place_that_it_gave() {
        let place = OnScreen {
            screen: OnScreen::ALL.screen,
            picture: [[1200.0, 1840.0], [60.0, 420.0]],
        };
        let mut window = Window {
            _more: [0; 18],
            place,
            _last: 0,
        };
        // SAFETY: the window has all its words.
        unsafe {
            assert_eq!(Tplf_VCTRL_SetMPWinPosition(0, &window), DONE);
            window.place.picture[0] = [5.0, 5.0];
            assert_eq!(Tplf_VCTRL_SetMPWinPosition(0, &window), FAILED);
            assert_eq!(Tplf_VCTRL_GetMPWinPosition(0, &mut window), DONE);
        }
        assert_eq!(window.place, place);
    }
}
