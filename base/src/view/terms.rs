// SPDX-License-Identifier: GPL-2.0-or-later
//! Where to read Google's terms, beside the question whether somebody accepts them.
//!
//! The TV has no browser. So a phone opens them with its camera, from the two codes here. The
//! addresses are below them for everybody without one.
use super::part::{Element, Step};
use super::sheet::PANEL;
use super::style::{INK, SAFE, SOFT, WHITE, panel};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::language::say;
use crate::text::{BODY, NAME, SMALL};
use std::time::Instant;

/// A QR code of version 3, which is the smallest one with room for such an address at the error
/// level M. Each number is a row, and its highest used bit the left square. `qrencode -8 -l M`
/// makes them from the whole address, with `https://` before it.
const SQUARES: i32 = 29;
struct Code {
    title: &'static str,
    address: &'static str,
    rows: [u32; SQUARES as usize],
}

const CODES: [Code; 2] = [
    Code {
        title: "Terms of Service",
        address: "policies.google.com/terms",
        rows: [
            0x1fd8_ec7f,
            0x104c_2441,
            0x175b_8a5d,
            0x1745_3a5d,
            0x174b_345d,
            0x1054_dd41,
            0x1fd5_557f,
            0x0005_8300,
            0x1460_b325,
            0x051b_1363,
            0x045b_d6dd,
            0x141e_77d8,
            0x10d8_d161,
            0x158e_cb63,
            0x0cda_22b1,
            0x0513_a7b0,
            0x0edc_a161,
            0x07a4_3b67,
            0x1beb_ea49,
            0x0321_57b0,
            0x1cdb_d7fa,
            0x001b_f91d,
            0x1fd2_3151,
            0x104e_a712,
            0x174f_a3fb,
            0x174b_b59d,
            0x1754_2813,
            0x1042_1108,
            0x1fdb_f331,
        ],
    },
    Code {
        title: "Privacy Policy",
        address: "policies.google.com/privacy",
        rows: [
            0x1fd6_377f,
            0x1050_6d41,
            0x1745_e75d,
            0x175d_0e5d,
            0x1744_825d,
            0x1048_4f41,
            0x1fd5_557f,
            0x001f_ca00,
            0x16e8_ee4b,
            0x1d1c_17f1,
            0x0067_5006,
            0x0432_f591,
            0x0851_2a0c,
            0x1aac_b247,
            0x0951_4f07,
            0x11b2_a322,
            0x0ef0_07ba,
            0x0399_a92e,
            0x11d3_2124,
            0x04b0_3e94,
            0x0b7a_8bfc,
            0x0016_dd1f,
            0x1fd9_975a,
            0x1053_151a,
            0x1744_49f6,
            0x1756_fcb9,
            0x1752_11a5,
            0x1040_059a,
            0x1fdf_55ea,
        ],
    },
];

/// The size of a square, in pixels. A phone's camera reads a code from about ten times its width.
/// On this TV that is from a sofa two to three meters away.
const SQUARE: i32 = 12;
/// A code needs a bright rim as wide as four of its squares.
const TILE: i32 = (SQUARES + 2 * 4) * SQUARE;
const RADIUS: i32 = 36;
/// Everything right of the menu.
const PADDING: i32 = 40;
const LEFT: i32 = PANEL.right() + PADDING;
const WIDTH: i32 = SAFE.right() - LEFT;
/// The words above the codes, and those below them.
const ABOVE: i32 = 108;
const BELOW: i32 = 130;
const HEIGHT: i32 = ABOVE + TILE + BELOW;
const PLACE: Area = Area::new(LEFT, SAFE.y + (SAFE.height - HEIGHT) / 2, WIDTH, HEIGHT);
const WORDS: &str = "Scan to read on your phone";

pub struct Terms;

impl Element for Terms {
    type State = ();

    fn new((): &(), _: Instant) -> Self {
        Self
    }

    fn follow(&mut self, _: Option<&()>, _: Instant) -> Step {
        Step::default()
    }

    fn area(&self) -> Area {
        PLACE
    }

    fn way(&self) -> (i32, i32) {
        (32, 0)
    }

    fn draw(&self, canvas: &mut Canvas) {
        panel(canvas, PLACE, RADIUS);
        let words = PLACE.x + PADDING;
        canvas.text(&NAME, words, PLACE.y + 68, WHITE, say(WORDS));
        let tiles = [words, PLACE.right() - PADDING - TILE];
        for (code, x) in CODES.iter().zip(tiles) {
            let y = PLACE.y + ABOVE;
            canvas.rounded(Area::new(x, y, TILE, TILE), 16, WHITE);
            let first = (x + 4 * SQUARE, y + 4 * SQUARE);
            for (row, bits) in (0..).zip(code.rows) {
                for column in (0..SQUARES).filter(|column| bits >> (SQUARES - 1 - column) & 1 == 1)
                {
                    let place = (first.0 + column * SQUARE, first.1 + row * SQUARE);
                    canvas.paint(Area::new(place.0, place.1, SQUARE, SQUARE), |_, _| INK);
                }
            }
            canvas.text(&BODY, x, y + TILE + 48, WHITE, say(code.title));
            canvas.text(&SMALL, x, y + TILE + 92, SOFT, code.address);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::{Language, speak};

    #[test]
    fn both_codes_and_their_words_have_room() {
        let tiles = 2 * (PADDING + TILE);
        assert!(tiles + PADDING <= WIDTH, "{tiles} of {WIDTH}");
        for language in Language::ALL {
            speak(language, || {
                let words = say(WORDS);
                assert!(NAME.width(words) <= WIDTH - 2 * PADDING, "{words}");
                for title in CODES.map(|code| say(code.title)) {
                    assert!(BODY.width(title) <= TILE + PADDING / 2, "{title}");
                }
            });
        }
        for code in CODES {
            let words = SMALL.width(code.address);
            assert!(words <= TILE + PADDING / 2, "{words}");
            // The three large marks, by which a camera finds a code, are complete.
            let corner = |right: i32, row: usize| code.rows[row] >> right & 0x7f;
            for (right, top) in [(22, 0), (0, 0), (22, 22)] {
                let mark = [0x7f, 0x41, 0x5d, 0x5d, 0x5d, 0x41, 0x7f];
                assert_eq!(
                    [0, 1, 2, 3, 4, 5, 6].map(|row| corner(right, top + row)),
                    mark
                );
            }
        }
    }
}
