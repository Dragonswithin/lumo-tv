// SPDX-License-Identifier: GPL-2.0-or-later
//! What Google's receiver wants to know about the screen and the speakers: `AvSettings` of
//! `chromecast/public`.
//!
//! Google's own file for this is empty and knows no screen. The receiver then takes the screen for
//! one of 0x0, and a page that asks before it sends 1920x1080 hears no. `media_library` in `main.rs`
//! puts this library in the place of that file.
//!
//! A page sends what it is promised here. So the constants below are the one place for the size and
//! the colors, and they go up only after the TV has shown such a movie right on its panel, together
//! with the codecs and the level in `media`.
//!
//! The receiver also uses the size to say where a movie is. Its pages keep their own size, so
//! `on_page` turns that back into a place on the page.
//!
//! Nothing here acts. The base owns the input, the sound and the power of the TV, and every order
//! gets a no. The receiver asks for everything at its start, from one thread. Nothing of it changes
//! later, so there are no events and the listener for them is not kept.
use crate::cxx::{Object, Table, This, end};
use lumo_line::cast::video::UHD;
use lumo_line::graphics::{HEIGHT, WIDTH};
use std::ffi::c_void;
use std::sync::OnceLock;

/// The width and the height of the receiver's pages, as the switches in `main.rs` set them. Lumo
/// puts a page and its movie together in these pixels.
const PAGE: [u16; 2] = [WIDTH as u16, HEIGHT as u16];
/// The width and the height of the largest movie, those of the panel. An app that asks for more hears
/// a no. For a smaller one, `media` says what the TV's decoder can do with its codec. With `PAGE`
/// here instead, apps that ask send 1080p at most, and nothing else changes.
const SCREEN: [u16; 2] = UHD;
/// The brightness curves that apps hear about, as flags. PQ is that of HDR10. HEVC with 10 bits in
/// `media` can have the last two as well: the display finds the curve in the movie itself, and the
/// base chooses the look for it. A camera has seen both of them right on the panel, in 4K with 60
/// pictures per second. A plain file plays without a question. But a list of streams can name the
/// curve of each one, and an app leaves those out whose curve is missing here.
const CURVES: i32 = ORDINARY | PQ | HLG;
const ORDINARY: i32 = 1;
const PQ: i32 = 1 << 2;
const HLG: i32 = 1 << 3;
/// Dolby Vision, as a flag for a TV that can show it. The next one would promise it in 4K with 60
/// pictures per second, see `media::DOLBY_VISION_LEVEL`.
const DOLBY_VISION: i32 = 1;
/// The version of HDCP times ten. The way from the chip to the panel is inside the TV and has none.
const HDCP: i32 = 0;

/// Plain samples, the only ones that `media` hands on. The receiver decodes the rest itself.
const PLAIN: i32 = 1 << 4;
const CHANNELS: i32 = 2;

/// The library is not told which input is on the screen.
const UNKNOWN: i32 = 0;
/// Cast's volume makes its own samples quieter and leaves that of the TV alone, see `gain`.
const ATTENUATION: i32 = 2;
/// A phone cannot wake the TV through Cast.
const NOT_SUPPORTED: i32 = 1;

#[repr(C)]
struct Settings {
    end: unsafe extern "C" fn(This) -> This,
    free: unsafe extern "C" fn(This),
    initialize: extern "C" fn(This, This),
    finalize: unsafe extern "C" fn(This),
    active: extern "C" fn(This) -> i32,
    turn_active: extern "C" fn(This, bool) -> bool,
    turn_standby: extern "C" fn(This) -> bool,
    keep_awake: extern "C" fn(This, i32) -> bool,
    volume_kind: extern "C" fn(This) -> i32,
    volume_step: extern "C" fn(This, *mut f32) -> bool,
    sound_codecs: extern "C" fn(This) -> i32,
    channels: extern "C" fn(This, i32) -> i32,
    size: unsafe extern "C" fn(This, *mut i32, *mut i32) -> bool,
    hdcp: extern "C" fn(This) -> i32,
    curves: extern "C" fn(This) -> i32,
    dolby_vision: extern "C" fn(This) -> i32,
    width_mm: extern "C" fn(This) -> i32,
    height_mm: extern "C" fn(This) -> i32,
    restrictions: extern "C" fn(This, This) -> bool,
    restrict: extern "C" fn(This, This),
    wake: extern "C" fn(This) -> i32,
    set_wake: extern "C" fn(This, bool) -> bool,
    hdr_output: extern "C" fn(This) -> i32,
    set_hdmi_mode: extern "C" fn(This, bool, i32, i32) -> bool,
    hdmi_mode_has: extern "C" fn(This, i32) -> bool,
}

/// For the listener, and for the rules that PlayReady has for a TV's outputs: this TV has none.
extern "C" fn ignore(_: This, _: This) {}
extern "C" fn active(_: This) -> i32 {
    UNKNOWN
}
extern "C" fn turn_active(_: This, _: bool) -> bool {
    false
}
extern "C" fn turn_standby(_: This) -> bool {
    false
}
extern "C" fn keep_awake(_: This, _: i32) -> bool {
    false
}
extern "C" fn volume_kind(_: This) -> i32 {
    ATTENUATION
}
/// The receiver has a step of its own for this kind of volume: a twentieth, 3 dB of `RANGE`.
extern "C" fn volume_step(_: This, _: *mut f32) -> bool {
    false
}
extern "C" fn sound_codecs(_: This) -> i32 {
    PLAIN
}
extern "C" fn channels(_: This, codec: i32) -> i32 {
    if codec == PLAIN { CHANNELS } else { 0 }
}
unsafe extern "C" fn size(_: This, width: *mut i32, height: *mut i32) -> bool {
    // SAFETY: the receiver gives two places for numbers.
    unsafe { [*width, *height] = SCREEN.map(i32::from) };
    true
}
/// Where a movie is on the page: from the left, from the top, its width and its height. The
/// receiver says it as if the page were as large as `SCREEN`.
pub(super) fn on_page(area: [f32; 4]) -> [f32; 4] {
    from_screen(SCREEN, area)
}
fn from_screen(screen: [u16; 2], area: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|i| area[i] * f32::from(PAGE[i % 2]) / f32::from(screen[i % 2]))
}
extern "C" fn hdcp(_: This) -> i32 {
    HDCP
}
extern "C" fn curves(_: This) -> i32 {
    CURVES
}
/// Whether this TV can show Dolby Vision. `main.rs` has asked the base before the start.
pub(super) fn has_dolby_vision() -> bool {
    static ANSWER: OnceLock<bool> = OnceLock::new();
    *ANSWER.get_or_init(|| std::env::var_os(lumo_line::cast::DOLBY_VISION).is_some())
}
extern "C" fn dolby_vision(_: This) -> i32 {
    if has_dolby_vision() { DOLBY_VISION } else { 0 }
}
/// Nobody has measured the panel.
extern "C" fn millimetres(_: This) -> i32 {
    0
}
extern "C" fn restrictions(_: This, _: This) -> bool {
    false
}
extern "C" fn wake(_: This) -> i32 {
    NOT_SUPPORTED
}
extern "C" fn set_wake(_: This, _: bool) -> bool {
    false
}
/// What the display shows now, for pages that want to know: 0 is the ordinary picture. The receiver
/// asks at its start, before any movie, and then only after an event, which this library never sends.
extern "C" fn hdr_output(_: This) -> i32 {
    0
}
/// This is for a stick at a TV's HDMI input. Others have to say no.
extern "C" fn set_hdmi_mode(_: This, _: bool, _: i32, _: i32) -> bool {
    false
}
/// Whether the screen can show such a picture without a change of its mode. The receiver asks a TV,
/// too. After a no it refuses Dolby Vision, whatever `dolby_vision` has said.
extern "C" fn hdmi_mode_has(_: This, picture: i32) -> bool {
    shows(picture, CURVES, has_dolby_vision())
}
/// The kinds have the numbers of `hdr_output`: an ordinary picture, HDR and Dolby Vision.
fn shows(picture: i32, curves: i32, dolby_vision: bool) -> bool {
    match picture {
        0 => true,
        1 => curves & (PQ | HLG) != 0,
        2 => dolby_vision,
        _ => false,
    }
}

static SETTINGS: Table<Settings> = Table {
    offset: 0,
    kind: 0,
    calls: Settings {
        end,
        // The one object is part of the library, so there is nothing to give back.
        free: crate::keep,
        initialize: ignore,
        finalize: crate::keep,
        active,
        turn_active,
        turn_standby,
        keep_awake,
        volume_kind,
        volume_step,
        sound_codecs,
        channels,
        size,
        hdcp,
        curves,
        dolby_vision,
        width_mm: millimetres,
        height_mm: millimetres,
        restrictions,
        restrict: ignore,
        wake,
        set_wake,
        hdr_output,
        set_hdmi_mode,
        hdmi_mode_has,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;
    use std::ptr::null_mut;

    /// The way of the receiver: from the object to its table.
    fn receiver() -> (This, &'static Settings) {
        let this = create(null_mut()).cast_mut();
        // SAFETY: an object of C++ begins with the address of its functions.
        (this, unsafe { &**this.cast::<*const Settings>() })
    }

    /// The receiver calls by number. These are counted in the header, where the destructor has two.
    #[test]
    fn functions_have_the_numbers_of_the_header() {
        let numbers = [
            (offset_of!(Settings, initialize), 2),
            (offset_of!(Settings, active), 4),
            (offset_of!(Settings, volume_kind), 8),
            (offset_of!(Settings, size), 12),
            (offset_of!(Settings, hdcp), 13),
            (offset_of!(Settings, curves), 14),
            (offset_of!(Settings, restrictions), 18),
            (offset_of!(Settings, wake), 20),
            (offset_of!(Settings, hdmi_mode_has), 24),
            (size_of::<Settings>(), 25),
        ];
        for (at, number) in numbers {
            assert_eq!(at, number * size_of::<usize>());
        }
    }

    #[test]
    fn a_page_is_promised_4k_and_both_curves_of_hdr() {
        let (this, tv) = receiver();
        let (mut width, mut height) = (0, 0);
        // SAFETY: both places live during the call.
        assert!(unsafe { (tv.size)(this, &raw mut width, &raw mut height) });
        assert_eq!((width, height), (3840, 2160));
        // By the numbers of the header: the ordinary curve, PQ and HLG.
        assert_eq!((tv.curves)(this), 0b1101);
        // Nobody has told the library about Dolby Vision here.
        assert_eq!((tv.dolby_vision)(this), 0);
        assert_eq!(
            [0, 1, 2].map(|kind| (tv.hdmi_mode_has)(this, kind)),
            [true, true, false]
        );
        assert_eq!((tv.hdr_output)(this), 0);
        assert_eq!((tv.hdcp)(this), 0);
    }

    #[test]
    fn the_mode_of_the_screen_never_stands_in_the_way() {
        let kinds =
            |curves, dolby_vision| [0, 1, 2, 3].map(|kind| shows(kind, curves, dolby_vision));
        assert_eq!(kinds(ORDINARY, true), [true, false, true, false]);
        assert_eq!(kinds(ORDINARY | PQ, false), [true, true, false, false]);
        assert_eq!(kinds(ORDINARY | PQ | HLG, true), [true, true, true, false]);
    }

    #[test]
    fn a_movie_has_the_same_place_on_the_page_for_every_screen() {
        // The second one is partly outside.
        for area in [[192.0, 216.0, 768.0, 432.0], [-40.0, 1070.0, 1.0, 300.0]] {
            assert_eq!(from_screen(PAGE, area), area);
            assert_eq!(from_screen([3840, 2160], area.map(|side| 2.0 * side)), area);
        }
        assert_eq!(on_page([0.0; 4]), [0.0; 4]);
        let all = SCREEN.map(f32::from);
        assert_eq!(
            on_page([0.0, 0.0, all[0], all[1]]),
            [0.0, 0.0, 1920.0, 1080.0]
        );
    }

    #[test]
    fn only_plain_stereo_goes_out() {
        let (this, tv) = receiver();
        let codecs = (tv.sound_codecs)(this);
        for codec in (0..6).map(|bit| 1 << bit) {
            let expected = if codec == 16 { 2 } else { 0 };
            assert_eq!((tv.channels)(this, codec), expected);
            assert_eq!(codecs & codec != 0, expected != 0);
        }
    }

    #[test]
    fn the_volume_is_that_of_cast_alone_with_the_usual_step() {
        let (this, tv) = receiver();
        let mut step = 7.0;
        assert!(!(tv.volume_step)(this, &raw mut step));
        assert_eq!(((tv.volume_kind)(this), step), (2, 7.0));
    }

    #[test]
    fn no_order_is_carried_out() {
        let (this, tv) = receiver();
        for yes in [false, true] {
            assert!(!(tv.turn_active)(this, yes));
            assert!(!(tv.set_wake)(this, yes));
            assert!(!(tv.set_hdmi_mode)(this, yes, 2400, 1));
        }
        assert!(!(tv.turn_standby)(this));
        assert!(!(tv.keep_awake)(this, 60_000));
        assert_eq!(((tv.active)(this), (tv.wake)(this)), (0, 1));
    }

    #[test]
    fn a_no_about_restrictions_leaves_the_place_alone() {
        let (this, tv) = receiver();
        let mut place = [7_u8; 64];
        assert!(!(tv.restrictions)(this, place.as_mut_ptr().cast()));
        assert_eq!(place, [7; 64]);
    }
}
