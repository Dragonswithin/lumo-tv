// SPDX-License-Identifier: GPL-2.0-or-later
//! What the picture processor needs for a Dolby Vision picture on this panel.
//!
//! Such a picture arrives packed into ordinary RGB, and the lowest bits describe the light of each
//! scene. The processor of HDMI-1 to HDMI-4 finds that out by itself, unpacks the picture and fits
//! its light to the panel. It only takes this standard form, not the one with low latency.
//!
//! It has to know the panel for that. `set_up` gives it two things after each start: a `table` of
//! colors, which says what the panel gets for each color of the fitted picture, and a row of
//! `numbers`, which say how the light is fitted. Nothing of them comes from a file. They follow from
//! published standards (SMPTE ST 2084, ITU-R BT.1886 and BT.2020, and the color space IPT) and from
//! the choices here, whose reasons stand next to them.
//!
//! The table makes the same kind of picture as the processor does from HDR10: the wide colors of
//! BT.2020 with a usual curve. So the converter treats both alike, see `look`.
//!
//! Not every board and chip may do this, see `is_possible`. `edid` only promises the kind to a
//! device if this one can, and `picture` takes the promise back if `set_up` fails. The device sends
//! HDR10 then. A movie from the TV's own decoder comes in another form, but the processor uses the
//! same two things for it, so `media` asks `is_ready`.
use crate::chip::{Call, Chip};
use std::io::{Error, Result};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

mod numbers;
mod table;

/// Takes the addresses of the table and of the numbers. The processor copies both at once, but it
/// reads the head of the table again for every picture.
const TABLES: Call = Call::picture("EDRAllocShareMemory");
/// Takes `BY_BACKLIGHT`, a level from 0 to 100 and nothing. The processor goes to that level in the
/// tables of the numbers and answers how much light the lamps need by them, in percent.
const LIGHT: Call = Call::picture("DolbyVisionParam");
/// With any smaller number, `LIGHT` would only change the number at that place.
const BY_BACKLIGHT: u32 = u32::MAX;

/// The start script of the locked part makes this file on a board that may show Dolby Vision, and
/// takes it away if the chip was made without it. The processor looks at the same switch in the
/// chip and never recognizes such a picture without it.
const MARK: &str = "/tmp/EDR";

/// The brightest light of the panel, in candela per square meter. Nobody has measured it. It is what
/// the processor itself counts on for HDR10: there it shows 100 candela with 30.3 percent of all
/// light. With the same number here, both kinds are equally bright.
const PEAK: f64 = 330.0;
/// The darkest one. The lamps behind a black part of the picture go out, so this is only as much as
/// the processor needs to work out a smooth curve. With 0 it makes small steps near black.
const BLACK: f64 = 0.001;
/// The curve of the panel, which the converter expects of an HDR picture, see `Mode::hdr_look`.
const GAMMA: f64 = 2.2;

/// Whether the processor has taken both. The picture thread sets it up, and the chips thread wants to
/// know.
static READY: AtomicBool = AtomicBool::new(false);

/// Whether this TV can show Dolby Vision at all.
pub fn is_possible() -> bool {
    Path::new(MARK).exists()
}

/// Whether `set_up` has worked. Such a picture would be wrong without it.
pub fn is_ready() -> bool {
    READY.load(Ordering::Relaxed)
}

/// The call that makes such a picture as bright as this level of the backlight says, 0 to 100, and
/// its values.
pub fn brightness(backlight: u8) -> (Call, Vec<u32>) {
    (LIGHT, vec![BY_BACKLIGHT, backlight.into(), 0])
}

/// Give the processor what it needs. Without this, it would show a wrong picture. This has to
/// come before the first `brightness` for such a picture.
pub fn set_up(chip: &Chip) -> Result<()> {
    let give = |words: &[u32]| {
        let piece = chip.shared(words.len())?;
        for (i, word) in words.iter().enumerate() {
            piece.set(i, *word);
        }
        Result::Ok(piece)
    };
    let numbers = give(&numbers::words())?;
    let table = give(&table::words())?;
    let done = chip.call(TABLES, &[table.address(), numbers.address()]);
    // The processor goes on reading there when this program ends. If somebody else got the place,
    // it could stop for good. So each start of this program takes a new one, 64 KB of 22 MB.
    table.retain();
    done?;
    // If the loader has not told the processor that this board may show Dolby Vision, it leaves
    // both alone and does not say so. But then it does not know the share for the lamps either.
    let (call, values) = brightness(50);
    if chip.call(call, &values)?.values() == [numbers::LAMPS] {
        READY.store(true, Ordering::Relaxed);
        Ok(())
    } else {
        Err(Error::other("the processor does not take the numbers"))
    }
}

/// The darkest and the brightest light of the panel as an identity card says them: shares of the
/// curve in 4095 steps.
pub fn light() -> [u16; 2] {
    [BLACK, PEAK].map(steps)
}

/// The curve of an HDR picture (PQ, SMPTE ST 2084).
mod curve {
    const M1: f64 = 2610.0 / 16384.0;
    const M2: f64 = 2523.0 / 4096.0 * 128.0;
    const C1: f64 = 3424.0 / 4096.0;
    const C2: f64 = 2413.0 / 4096.0 * 32.0;
    const C3: f64 = 2392.0 / 4096.0 * 32.0;
    const MOST: f64 = 10_000.0;

    /// The value for this light in candela per square meter, 0 to 1.
    pub fn value(light: f64) -> f64 {
        let light = (light / MOST).max(0.0).powf(M1);
        ((C1 + C2 * light) / (1.0 + C3 * light)).powf(M2)
    }

    /// The light for this value.
    pub fn light(value: f64) -> f64 {
        let value = value.clamp(0.0, 1.0).powf(1.0 / M2);
        MOST * ((value - C1).max(0.0) / (C2 - C3 * value)).powf(1.0 / M1)
    }
}

/// A light in the 4095 steps in which the numbers and the identity card have it.
fn steps(light: f64) -> u16 {
    (curve::value(light) * 4095.0).round() as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_has_the_values_of_the_standard() {
        for (light, value) in [(0.0, 0.0), (100.0, 0.508), (1000.0, 0.752), (10_000.0, 1.0)] {
            assert!((curve::value(light) - value).abs() < 0.001, "{light}");
            assert!((curve::light(curve::value(light)) - light).abs() < 0.001);
        }
        assert_eq!((steps(100.0), steps(1000.0)), (2081, 3079));
        assert_eq!(light(), [26, 2588]);
    }
}
