// SPDX-License-Identifier: GPL-2.0-or-later
//! Size and timing in an HEVC sequence parameter set (H.265, 7.3.2.2).
//!
//! The shape of the dots comes after nearly everything else, so `vui` has to know the way through
//! all of that. A set in which it gets lost still gives the visible size. Dots are square then, as
//! in nearly every movie.
use super::headers::{Bits, Unit, sequences};

/// HEVC unit containing the Dolby Vision dynamic metadata (RPU).
pub const RPU: u8 = 62;

/// Without the two-byte HEVC header. A zero in the four profile
/// bits identifies pictures whose colors need the description.
/// An ordinary HDR base layer remains usable without the RPU.
pub fn requires_vision(description: &[u8]) -> bool {
    matches!(description, [0x19, _, _, profile, ..] if profile >> 3 & 15 == 0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sequence {
    pub coded: [u32; 2],
    pub visible: [u16; 2],
    pub pixel: Option<(i32, i32)>,
    /// Luma and chroma precision. A truncated set can still report
    /// a display size, but is insufficient for player admission.
    pub depth: Option<[u32; 2]>,
    /// Pictures per second rounded up for decoder limits, when the
    /// header gives a picture duration as well as a clock.
    pub rate: Option<u32>,
    /// The curve from numbers to light (H.265, table E.4). 16 is the one of HDR10 and 18 is HLG.
    pub transfer: Option<u32>,
}

/// Every base layer sequence, including incomplete ones.
pub fn headers(data: &[u8]) -> impl Iterator<Item = Option<Sequence>> {
    sequences(data, |unit| {
        let &[first, second, ..] = unit else {
            return Unit::Other;
        };
        // Further layers are for a second eye or finer pictures. The decoder shows the first one.
        let is_first_layer = first & 1 == 0 && second >> 3 == 0;
        match first >> 1 & 63 {
            33 if is_first_layer => Unit::Sequence,
            0..=31 => Unit::Slice,
            _ => Unit::Other,
        }
    })
    .map(parse)
}

fn parse(set: &[u8]) -> Option<Sequence> {
    let mut b = Bits::of_unit(&set[2..]);
    b.skip(4)?; // video parameter set id
    let further = b.read(3).filter(|&n| n < 7)?; // temporal layers besides the lowest one
    b.skip(1)?;
    skip_profile_and_level(&mut b, further)?;
    b.number()?; // parameter set id
    // Main and Main 10 have one pair of colors for two by two dots, and count borders in such pairs.
    if b.number()? != 1 {
        return None;
    }
    let coded = [b.number()?, b.number()?];
    let [mut width, mut height] = coded.map(i64::from);
    if b.flag()? {
        width -= 2 * (i64::from(b.number()?) + i64::from(b.number()?));
        height -= 2 * (i64::from(b.number()?) + i64::from(b.number()?));
    }
    let visible = [u16::try_from(width).ok()?, u16::try_from(height).ok()?];
    if visible.contains(&0) {
        return None;
    }
    let depth = (|| Some([b.number()?.checked_add(8)?, b.number()?.checked_add(8)?]))();
    let mut rate = None;
    let mut transfer = None;
    let pixel = depth.and_then(|_| {
        vui(&mut b, further)?;
        let aspect = b.aspect();
        // A set that is cut off here still has its size and the shape of its dots.
        let colours = colours(&mut b);
        transfer = colours.flatten();
        rate = colours.and_then(|_| timing(&mut b, further));
        aspect
    });
    Some(Sequence {
        coded,
        visible,
        pixel,
        depth,
        rate,
        transfer,
    })
}

/// Those of the whole stream, and of each temporal layer that has its own (7.3.3).
fn skip_profile_and_level(b: &mut Bits, further: u32) -> Option<()> {
    const PROFILE: u32 = 88;
    const LEVEL: u32 = 8;
    b.skip(PROFILE + LEVEL)?;
    // Two flags for each layer. If there is any, there is room for eight of them.
    let own = if further == 0 { 0 } else { b.read(16)? };
    for layer in 0..further {
        let flags = own >> (14 - 2 * layer);
        b.skip((flags >> 1 & 1) * PROFILE + (flags & 1) * LEVEL)?;
    }
    Some(())
}

/// Reach the optional video usability information from behind the size.
fn vui(b: &mut Bits, further: u32) -> Option<()> {
    let order = b.number().filter(|&n| n <= 12)? + 4; // bits of a picture's number
    // How many pictures wait, for each temporal layer or once for all.
    let layers = if b.flag()? { further + 1 } else { 1 };
    b.skip_numbers(3 * layers)?;
    b.skip_numbers(6)?; // sizes of the blocks
    if b.flag()? && b.flag()? {
        skip_scaling_lists(b)?;
    }
    b.skip(2)?; // asymmetric blocks, and a filter
    if b.flag()? {
        // Blocks without any compression.
        b.skip(8)?;
        b.skip_numbers(2)?;
        b.skip(1)?;
    }
    skip_reference_sets(b)?;
    if b.flag()? {
        // Pictures that stay for long, each with its number and a flag.
        let count = b.number().filter(|&n| n <= 32)?;
        b.skip(count * (order + 1))?;
    }
    b.skip(2)?; // motion from earlier pictures, and smoothing
    b.flag()?.then_some(())
}

/// The colours follow the aspect ratio in H.265 E.2.1. The inner value is the transfer curve, if
/// the set names one.
fn colours(b: &mut Bits) -> Option<Option<u32>> {
    if b.flag()? {
        b.skip(1)?; // overscan
    }
    let mut transfer = None;
    if b.flag()? {
        b.skip(4)?; // video format and range
        if b.flag()? {
            b.skip(8)?; // primaries
            transfer = Some(b.read(8)?);
            b.skip(8)?; // matrix
        }
    }
    Some(transfer)
}

/// Timing comes behind the colours. A clock frequency alone does not
/// tell us how many ticks belong to a picture.
fn timing(b: &mut Bits, further: u32) -> Option<u32> {
    if b.flag()? {
        b.skip_numbers(2)?; // chroma locations
    }
    b.skip(3)?;
    if b.flag()? {
        b.skip_numbers(4)?; // display window
    }
    b.flag()?.then_some(())?;
    let units = b.read(32).filter(|&n| n != 0)?;
    let scale = b.read(32).filter(|&n| n != 0)?;
    let per_step = if b.flag()? {
        Some(b.number()?.checked_add(1)?)
    } else {
        None
    };
    // Prefer the duration of a displayed picture. Otherwise use the
    // interval specified for one step in picture order.
    let fixed = b.flag()?.then(|| fixed_ticks(b, further)).flatten();
    let ticks = fixed.or(per_step)?;
    let interval = u64::from(units) * u64::from(ticks);
    Some(u64::from(scale).div_ceil(interval) as u32)
}

/// The timing for the highest temporal layer includes every picture.
/// Skip the buffer sizes of the lower layers (E.2.2 and E.2.3).
fn fixed_ticks(b: &mut Bits, further: u32) -> Option<u32> {
    let buffers = b.bit()? + b.bit()?; // NAL, VCL
    let sub_picture = buffers != 0 && b.flag()?;
    if buffers != 0 {
        if sub_picture {
            b.skip(19)?;
        }
        b.skip(8 + 4 * u32::from(sub_picture) + 15)?;
    }
    for layer in 0..=further {
        let fixed = b.flag()? || b.flag()?;
        let duration = if fixed {
            Some(b.number().filter(|&n| n <= 2047)? + 1)
        } else {
            None
        };
        if layer == further {
            return duration;
        }
        let low_delay = !fixed && b.flag()?;
        let entries = if low_delay {
            1
        } else {
            b.number().filter(|&n| n <= 31)? + 1
        };
        for _ in 0..buffers * entries {
            b.skip_numbers(if sub_picture { 4 } else { 2 })?;
            b.skip(1)?;
        }
    }
    None
}

/// The weights for blocks of all four sizes (7.3.4).
fn skip_scaling_lists(b: &mut Bits) -> Option<()> {
    // The two larger ones also have a weight for the mean of a block, and the largest one has
    // only two lists.
    for (lists, weights) in [(6, 16), (6, 64), (6, 65), (2, 65)] {
        for _ in 0..lists {
            // A list has its own weights, or it says from which earlier one it takes them.
            let numbers = if b.flag()? { weights } else { 1 };
            b.skip_numbers(numbers)?;
        }
    }
    Some(())
}

/// Which other pictures a picture may need (7.3.7).
fn skip_reference_sets(b: &mut Bits) -> Option<()> {
    let count = b.number().filter(|&n| n <= 64)?;
    let mut pictures = 0;
    for set in 0..count {
        if set != 0 && b.flag()? {
            // It comes from the set before it. That one's pictures and one more are in it or not.
            b.skip(1)?;
            b.number()?;
            let mut kept = 0;
            for _ in 0..=pictures {
                kept += u32::from(b.flag()? || b.flag()?);
            }
            pictures = kept;
        } else {
            let earlier = b.number().filter(|&n| n <= 16)?;
            pictures = earlier + b.number().filter(|&n| n <= 16)?;
            for _ in 0..pictures {
                b.number()?;
                b.skip(1)?;
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed(fields: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (i, digit) in fields.bytes().filter(|&v| v != b' ').enumerate() {
            if i % 8 == 0 {
                bytes.push(0);
            }
            *bytes.last_mut().unwrap() |= (digit - b'0') << (7 - i % 8);
        }
        bytes
    }

    fn read(fields: &str, layers: u32) -> Option<u32> {
        let bytes = packed(fields);
        let mut bits = Bits::plain(&bytes);
        colours(&mut bits)?;
        timing(&mut bits, layers)
    }

    #[test]
    fn the_transfer_curve_names_the_kind_of_hdr() {
        let curve = |fields: &str| colours(&mut Bits::plain(&packed(fields)));
        for (number, words) in [(16, "HDR10"), (18, "HLG"), (1, "SDR")] {
            let set = format!("1 1 1 1010 1 {:08b} {number:08b} {:08b}", 9, 9);
            assert_eq!(curve(&set), Some(Some(number)), "{words}");
        }
        assert_eq!(curve("0 1 1010 0 0"), Some(None));
        assert_eq!(curve("0 0 000000"), Some(None));
        assert_eq!(curve("0 1 1010 1 00001001 0001"), None);
    }

    #[test]
    fn hevc_clock_alone_is_not_a_rate() {
        let rate = |units: u32, scale: u32, tail: &str| {
            read(&format!("000 000 0 1 {units:032b} {scale:032b} {tail}"), 0)
        };
        assert_eq!(rate(1, 90_000, "0 0"), None);
        assert_eq!(rate(0, 30, "1 1 0"), None);
        assert_eq!(rate(1, 0, "1 1 0"), None);
        assert_eq!(rate(1001, 30_000, "1 1 0"), Some(30));
        assert_eq!(rate(1, 60, "1 010 0"), Some(30));
        assert_eq!(rate(1, 31, "1 1 0"), Some(31));
        assert_eq!(rate(1, 60, "0 1 00 00 1"), None);
        assert_eq!(rate(1, 60, "1 1 1 00 1 010"), Some(30));
        assert_eq!(rate(u32::MAX, u32::MAX, "1 010 0"), Some(1));
        assert_eq!(read("000 000 0 1 0000", 0), None);
    }

    #[test]
    fn hevc_clock_uses_the_full_temporal_layer() {
        let colour = format!("1 1 1 0000 1 {:024b} 1 1 1 000 1 1 1 1 1 1", 0);
        let time = format!("{:032b} {:032b} 0 1", 1001, 60_000);
        let single = format!("{colour} {time} 10 0 {:023b} 1 1", 0);
        assert_eq!(read(&single, 0), Some(60));
        // Two buffer classes with a sub-picture description and one
        // entry each in layer zero. Two ticks below, one above.
        let two = format!("{colour} {time} 11 1 {:046b} 1 010 1 11110 11110 01 1", 0);
        assert_eq!(read(&two, 0), Some(30));
        assert_eq!(read(&two, 1), Some(60));
        let low = format!("{colour} {time} 00 00 1 1 1");
        assert_eq!(read(&low, 0), None);
        assert_eq!(read(&low, 1), Some(60));
    }
}
