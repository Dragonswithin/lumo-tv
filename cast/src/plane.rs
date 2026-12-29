// SPDX-License-Identifier: GPL-2.0-or-later
//! Where a page has its movie, as the receiver tells it.
//!
//! The receiver draws a page with a hole in it and expects the library to show the movie exactly
//! there: this is Chromium's `VideoPlane`. It says so whenever that changes, also while a page moves
//! its movie. The base gives the pictures that place, see `Kind::VideoPlace` and the base's
//! `media::place`.
//!
//! It also says how the movie is turned. A phone that somebody held upright writes lying pictures
//! and a mark that they have to be turned, and the page leaves an upright hole for them. The TV
//! cannot turn a movie. So such pictures lie on their side in the middle of the hole, all of them and
//! in their own shape.
use crate::cxx::{Object, Table, This, end};
use crate::{av_settings, keep, media, say};
use std::ffi::c_void;

#[repr(C)]
struct Plane {
    end: unsafe extern "C" fn(This) -> This,
    free: unsafe extern "C" fn(This),
    set_geometry: unsafe extern "C" fn(This, *const [f32; 4], i32),
}

/// `area` is in pixels of the screen that `av_settings` names: from the left, from the top, the width
/// and the height. The receiver calls this on its media thread.
unsafe extern "C" fn set_geometry(_: This, area: *const [f32; 4], turn: i32) {
    // SAFETY: the receiver gives the four numbers of a RectF.
    let area = av_settings::on_page(unsafe { *area });
    if media::move_to(room(area, turn).map(|side| side.round() as i16)) {
        say(&format!("video at {area:?}, turn {turn}"));
    }
}
static PLANE: Table<Plane> = Table {
    offset: 0,
    kind: 0,
    calls: Plane {
        end,
        free: keep,
        set_geometry,
    },
};
static THE_PLANE: Object<Plane, ()> = Object {
    calls: &PLANE.calls,
    data: (),
};

#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib13GetVideoPlaneEv")]
extern "C" fn video_plane() -> *const c_void {
    (&raw const THE_PLANE).cast()
}

/// The receiver's numbers for a quarter turn to the left and to the right.
const QUARTERS: [i32; 2] = [1, 3];

/// The part of a hole that the pictures fill without a turn. The hole has the shape of the turned
/// ones. With a quarter turn they are as much wider than high as the hole is higher than wide.
fn room([left, top, width, height]: [f32; 4], turn: i32) -> [f32; 4] {
    let short = width.min(height);
    if !QUARTERS.contains(&turn) || short <= 0.0 {
        return [left, top, width, height];
    }
    let [lying, upright] = [height, width].map(|side| short * side / width.max(height));
    [
        left + (width - lying) / 2.0,
        top + (height - upright) / 2.0,
        lying,
        upright,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_movie_fills_its_hole_unless_it_needs_a_quarter_turn() {
        for hole in [
            [0.0, 0.0, 1920.0, 1080.0],
            [656.0, 0.0, 608.0, 1080.0],
            [0.0; 4],
        ] {
            for turn in [0, 2, 4, 5] {
                assert_eq!(room(hole, turn), hole);
            }
        }
        assert_eq!(room([0.0; 4], 1), [0.0; 4]);
        assert_eq!(room([5.0, 5.0, 0.0, 90.0], 1), [5.0, 5.0, 0.0, 90.0]);
    }

    #[test]
    fn a_lying_picture_stays_whole_in_an_upright_hole() {
        let whole = |hole, turn| room(hole, turn).map(f32::round);
        for turn in QUARTERS {
            // 1920x1080 from a phone, on all of the screen and in a small part of a page.
            let phone = whole([656.25, 0.0, 607.5, 1080.0], turn);
            assert_eq!(phone, [656.0, 369.0, 608.0, 342.0]);
            let small = whole([100.0, 100.0, 180.0, 320.0], turn);
            assert_eq!(small, [100.0, 209.0, 180.0, 101.0]);
            // An upright picture with a mark that it has to lie.
            let upright = whole([0.0, 0.0, 1920.0, 1080.0], turn);
            assert_eq!(upright, [656.0, 0.0, 608.0, 1080.0]);
        }
    }
}
