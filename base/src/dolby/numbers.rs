// SPDX-License-Identifier: GPL-2.0-or-later
//! The row of numbers with which the picture processor fits the light of a Dolby Vision picture to
//! this panel. `dolby::set_up` hands it over.
//!
//! Other makers' chips have the same part inside. The public Linux driver of one of them names the
//! numbers in this order: the first 123 of `struct TargetDisplayConfig` in `amdolby_vision.h` by
//! Amlogic. It also has the usual weights for a screen of any kind, which are the ones here.
//!
//! What the panel can do is in `dolby`, and why the light changes with the backlight is said at
//! `MIDDLE`.
use super::{BLACK, GAMMA, PEAK, steps};

const COUNT: usize = 123;
/// How many numbers a table by the backlight has, see `by_backlight`.
const PLACES: usize = 14;

/// The places of the numbers in the row. All others stay 0, which changes nothing.
mod place {
    /// Two numbers that the processor only hands on to the part with the table. Their names say a
    /// factor and a distance, but nothing published says what they do there. See `NO_OFFSET`.
    pub const GAIN: usize = 0;
    pub const OFFSET: usize = 1;
    /// The curve of the panel.
    pub const GAMMA: usize = 2;
    pub const BITS: usize = 4;
    pub const ALL_VALUES: usize = 5;
    pub const INCHES: usize = 6;
    pub const PEAK: usize = 7;
    pub const BLACK: usize = 8;
    /// The weights of a filter that keeps fine detail where the fitted picture gets flatter:
    /// in areas and at edges.
    pub const DETAIL: usize = 9;
    pub const EDGES: usize = 10;
    pub const CHROMA: usize = 22;
    pub const SATURATION: usize = 23;
    pub const CROSSTALK: usize = 24;
    /// The first places of two tables by the backlight: how much brighter the middle tones
    /// get, and how much steeper the curve is.
    pub const MIDDLE: usize = 39;
    pub const SLOPE: usize = 81;
    /// And that of the one for the lamps, see `LAMPS`.
    pub const LAMPS: usize = 109;
}

/// The number 1 in the units of this row for a factor or a weight, and for a gamma.
const ONE: u16 = 2048;
const ONE_GAMMA: f64 = 16384.0;
/// The same for the weight at edges, which has 12 bits and two more behind them.
const ONE_EDGES: u16 = 4095 * 4;
/// The table already has the whole curve of the panel, so there is nothing to add. It is not
/// published whether the 12 bits of this distance have a sign. All ones are right for both:
/// with a sign they are almost nothing, and without one they do not cut anything off.
///
/// This one and the `ONE` for `GAIN` belong to the chip, whatever the panel is. That they mean what
/// is said here is a guess. The owner has allowed both on December 27, 2026, until a trial with a
/// film on the TV shows what each of them does.
const NO_OFFSET: u16 = 0xfff;

/// The size that films name for the screen on which they were made. For another one, the
/// processor would change the picture so that it fits a viewer who sits closer or farther.
const INCHES: u16 = 42;
/// The share of each kind of cone that the color space mixes into the others: 2 percent, in
/// 32768 parts, as every Dolby Vision picture has it.
const CROSSTALK: u16 = 655;

/// Every step of the backlight above 50 adds so much to the middle tones and to the slope, and
/// every one below takes it away. With 100, the middle tones of a film get 1.6 times the light,
/// about as much as those of HDR10 do. The slope brings the brightest light back to that of the
/// panel. Without it, more light in the middle would cost some there.
const MIDDLE: i32 = 2;
const SLOPE: i32 = 4;

/// How much light the lamps need, in percent. The processor only says it back, and nobody goes
/// by it: all lamps are on for every HDR picture, see `look`. So it is a sign that the
/// processor has these numbers. Without them, it would say 100.
pub const LAMPS: u32 = 50;
/// The table for the lamps has the difference from all of the light, in so many parts of it.
const ALL_LIGHT: i32 = 4096;

fn row() -> [u16; COUNT] {
    let mut row = [0; COUNT];
    for (place, number) in [
        (place::GAIN, ONE),
        (place::OFFSET, NO_OFFSET),
        (place::GAMMA, (GAMMA * ONE_GAMMA).round() as u16),
        (place::BITS, super::table::BITS),
        (place::ALL_VALUES, 1),
        (place::INCHES, INCHES),
        (place::PEAK, steps(PEAK)),
        (place::BLACK, steps(BLACK)),
        (place::DETAIL, ONE),
        (place::EDGES, ONE_EDGES),
        (place::CHROMA, ONE),
        (place::SATURATION, ONE),
        (place::CROSSTALK, CROSSTALK),
    ] {
        row[place] = number;
    }
    for (place, step) in [(place::MIDDLE, MIDDLE), (place::SLOPE, SLOPE)] {
        row[place..place + PLACES].copy_from_slice(&by_backlight(step));
    }
    let lamps = LAMPS as i32 * ALL_LIGHT / 100 - ALL_LIGHT;
    row[place::LAMPS..].fill(lamps as u16);
    row
}

/// A table by the backlight that is 0 at 50 and changes by `step` with each step of it. The
/// places stand for the backlights -2, 6, 14 and so on, and the processor takes the values
/// between them from both neighbors. Negative numbers are the usual kind for 16 bits.
fn by_backlight(step: i32) -> [u16; PLACES] {
    std::array::from_fn(|place| ((8 * place as i32 - 2 - 50) * step) as u16)
}

pub fn words() -> Vec<u32> {
    let pair = |pair: &[u16]| {
        let [low, high] = [0, 1].map(|i| pair.get(i).copied().unwrap_or(0));
        u32::from(low) | u32::from(high) << 16
    };
    row().chunks(2).map(pair).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the processor takes from a table for this backlight, 1 to 100.
    fn at(place: usize, backlight: i32) -> f64 {
        let row = row();
        let [first, part] = [(backlight + 2) / 8, (backlight + 2) % 8];
        let [low, high] = [0, 1].map(|next| f64::from(row[place + first as usize + next] as i16));
        low + (high - low) * f64::from(part) / 8.0
    }

    #[test]
    fn the_backlight_moves_middle_tones_and_slope_around_50() {
        for backlight in 1..=100 {
            let more = f64::from(backlight - 50);
            assert_eq!(at(place::MIDDLE, backlight), 2.0 * more);
            assert_eq!(at(place::SLOPE, backlight), 4.0 * more);
            // As the processor works out its answer.
            let lamps = (at(place::LAMPS, backlight) + 4096.0) * 100.0 / 4096.0;
            assert_eq!(lamps, f64::from(LAMPS));
        }
        assert_eq!(place::LAMPS + PLACES, COUNT);
    }

    #[test]
    fn the_row_names_the_panel_and_leaves_the_colors_alone() {
        let row = row();
        // 330 and 0.001 candela per square meter in SMPTE ST 2084.
        assert_eq!((row[7], row[8]), (2588, 26));
        assert_eq!(f64::from(row[2]) / 16384.0, 2.20001220703125);
        assert_eq!([row[4], row[5], row[22], row[23]], [10, 1, 2048, 2048]);
        assert_eq!(words().len(), COUNT.div_ceil(2));
        assert_eq!(words()[3], 2588 << 16 | 42);
        // The last of the 123 numbers has nobody beside it.
        assert_eq!(words()[61], 0xf800);
    }
}
