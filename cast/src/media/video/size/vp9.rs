// SPDX-License-Identifier: GPL-2.0-or-later
//! The size in the head of a VP9 frame (VP9 Bitstream and Decoding Process Specification, 6.2).
//!
//! A packet can have several frames in it, and the first one can only be there for the others.
//! They all have the size that a frame says which needs no earlier one. A second size may follow
//! there as a wish for the display. It has no fixed meaning, so nobody gets it.
use super::{Bits, natural};

const SYNC: u32 = 0x49_83_42;
/// The color space without any conversion. Profile 0 does not have it.
const RGB: u32 = 7;

pub(super) fn size(packet: &[u8]) -> Option<[u16; 2]> {
    let mut b = Bits::plain(packet);
    // The mark of a frame, profile 0, and not just an earlier picture again.
    if b.read(5)? != 0b10000 {
        return None;
    }
    let is_key = !b.flag()?;
    let is_shown = b.flag()?;
    let is_resilient = b.flag()?;
    if !is_key {
        // Only a hidden frame can do without earlier ones and still not be a key.
        if is_shown || !b.flag()? {
            return None;
        }
        if !is_resilient {
            b.skip(2)?; // which statistics begin again
        }
    }
    if b.read(24)? != SYNC {
        return None;
    }
    if is_key {
        if b.read(3)? == RGB {
            return None;
        }
        b.skip(1)?; // range of the brightness
    } else {
        b.skip(8)?; // which earlier pictures it replaces
    }
    let width = i64::from(b.read(16)?) + 1;
    let height = i64::from(b.read(16)?) + 1;
    natural(width, height, None)
}

#[cfg(test)]
mod tests {
    use super::super::tests::bytes;
    use super::*;

    #[test]
    fn a_key_picture_says_its_size() {
        // Beginning of frames that libvpx made from testsrc2.
        let wide = [0x82, 0x49, 0x83, 0x42, 0x00, 0xef, 0xf0, 0x6b, 0x16];
        let upright = [0x82, 0x49, 0x83, 0x42, 0x00, 0x43, 0x70, 0x77, 0xf6];
        assert_eq!(size(&wide), Some([3840, 1714]));
        assert_eq!(size(&upright), Some([1080, 1920]));
        for i in 0..wide.len() {
            assert_eq!(size(&wide[..i]), None);
        }
        // Two zeros and a three are nothing special here.
        let narrow = [0x82, 0x49, 0x83, 0x42, 0x00, 0x00, 0x03, 0xff, 0xf0];
        assert_eq!(size(&narrow), Some([1, 16_384]));
        let without_conversion = [0x82, 0x49, 0x83, 0x42, 0xe0, 0xef, 0xf0, 0x6b, 0x16];
        assert_eq!(size(&without_conversion), None);
    }

    #[test]
    fn a_hidden_picture_can_say_it_and_no_other_one() {
        let frame = |front: &str| {
            let mark = "01001001 10000011 01000010";
            bytes(&format!(
                "{front} {mark} 10000000 {:016b} {:016b}",
                3839, 1713
            ))
        };
        // With and without resilience, which leaves two bits out.
        for front in ["10 00 0 1 0 1 1", "10 00 0 1 0 0 1 00"] {
            assert_eq!(size(&frame(front)), Some([3840, 1714]), "{front}");
        }
        // It needs others, is shown, is an earlier one, has another profile, or is none at all.
        for front in [
            "10 00 0 1 0 1 0",
            "10 00 0 1 1 1 1",
            "10 00 1 1 0 1 1",
            "10 10 0 1 0 1 1",
            "10 01 0 1 0 1 1",
            "01 00 0 1 0 1 1",
        ] {
            assert_eq!(size(&frame(front)), None, "{front}");
        }
    }
}
