// SPDX-License-Identifier: GPL-2.0-or-later
//! The size in the first bytes of a VP8 picture (RFC 6386, 9.1).
//!
//! Only a picture that stands for itself says it, and all later ones have the same. Two bits in
//! front of each length are a wish for the display to enlarge the picture. libvpx leaves them zero,
//! and the TV's decoder does not follow them, so nobody gets them.
use super::natural;

/// What every picture that stands for itself has behind its first three bytes.
const MARK: [u8; 3] = [0x9d, 0x01, 0x2a];

pub(super) fn size(picture: &[u8]) -> Option<[u16; 2]> {
    let (&[form, _, _], rest) = picture.split_first_chunk()?;
    let needs_others = form & 1 != 0;
    let &[a, b, c, d, ..] = rest.strip_prefix(&MARK)? else {
        return None;
    };
    let [width, height] = [[a, b], [c, d]].map(|side| u16::from_le_bytes(side) & 0x3fff);
    natural(width.into(), height.into(), None).filter(|_| !needs_others)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_that_stands_for_itself_says_its_size() {
        // Beginning of pictures that libvpx made from testsrc2.
        let wide = [
            0x10, 0x3d, 0x02, 0x9d, 0x01, 0x2a, 0x80, 0x07, 0x38, 0x04, 0x00,
        ];
        let small = [
            0x50, 0x21, 0x01, 0x9d, 0x01, 0x2a, 0x56, 0x03, 0xe0, 0x01, 0x47,
        ];
        assert_eq!(size(&wide), Some([1920, 1080]));
        assert_eq!(size(&small), Some([854, 480]));
        for i in 0..10 {
            assert_eq!(size(&wide[..i]), None);
        }
        // It needs others, has another mark, or there is nothing to see.
        for (at, byte) in [(0, 0x11), (5, 0x2b), (7, 0), (9, 0)] {
            let mut other = wide;
            other[at] = byte;
            if at > 5 {
                other[at - 1] = 0;
            }
            assert_eq!(size(&other), None, "{at}");
        }
        // The wish of the encoder.
        let mut enlarged = wide;
        (enlarged[7], enlarged[9]) = (0x07 | 1 << 6, 0x04 | 3 << 6);
        assert_eq!(size(&enlarged), Some([1920, 1080]));
    }
}
