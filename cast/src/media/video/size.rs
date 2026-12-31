// SPDX-License-Identifier: GPL-2.0-or-later
//! The width and the height of the pictures, read from the stream itself.
//!
//! The receiver's configuration does not have them. It leaves its graphics opaque until the
//! decoder reports a size, and the base needs one to choose the limits of its decoder and the place
//! on the screen. `h264` and `hevc` look for the sequence parameter set in front of the first slice
//! of an access unit, `vp9` and `vp8` at the head of a frame. Most pictures begin with the slice
//! itself, or need an earlier one, and have nothing to report.
//!
//! No size is too large in here. What the TV's decoder can take is up to the base.
mod h264;
mod hevc;
mod vp8;
mod vp9;

use crate::frames::Aspect;
use lumo_line::cast::video::Code;
use lumo_line::cast::video::headers::Bits;

/// What this picture and the following ones measure with square dots, if it says so.
pub(super) fn size(code: Code, data: &[u8]) -> Option<[u16; 2]> {
    match code {
        Code::H264 => h264::size(data),
        Code::Hevc => hevc::size(data),
        Code::Vp9 => vp9::size(data),
        Code::Vp8 => vp8::size(data),
    }
}

/// The visible part of a picture, and the width and height of one of its dots if there are any.
fn natural(width: i64, height: i64, dot: Option<(i32, i32)>) -> Option<[u16; 2]> {
    let length = |value| u16::try_from(value).ok().filter(|&length| length != 0);
    let size = [length(width)?, length(height)?];
    let (num, den) = dot.unwrap_or((1, 1));
    let [width, height] = size.map(usize::from);
    Some(Aspect::new(width, height, num, den).natural(size))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[cfg(not(any(amazon, no_chromium)))]
    pub(crate) use h264::tests::{FULL, HD};
    #[cfg(not(any(amazon, no_chromium)))]
    pub(crate) use hevc::tests::UHD;

    /// The bytes with these bits, whatever spaces are between them. Zeros fill the last byte.
    pub(super) fn bytes(bits: &str) -> Vec<u8> {
        let bits = bits.bytes().filter(|bit| *bit != b' ');
        let bits: Vec<_> = bits.map(|bit| bit - b'0').collect();
        let byte = |bits: &[u8]| (0..8).fold(0, |n, i| n << 1 | bits.get(i).unwrap_or(&0));
        bits.chunks(8).map(byte).collect()
    }

    #[test]
    fn only_a_nal_unit_has_bytes_against_false_start_codes() {
        let bytes = [0, 0, 3, 1, 0, 0, 3, 2];
        let mut b = Bits::of_unit(&bytes);
        assert_eq!((b.read(24), b.read(24), b.bit()), (Some(1), Some(2), None));
        let mut b = Bits::plain(&bytes);
        assert_eq!((b.read(24), b.read(24)), (Some(3), Some(0x01_00_00)));
        assert_eq!((b.read(16), b.bit()), (Some(0x03_02), None));
    }

    #[test]
    fn a_size_beyond_the_page_keeps_its_own_width_and_shape() {
        assert_eq!(natural(3840, 1714, None), Some([3840, 1714]));
        assert_eq!(natural(1080, 1920, None), Some([1080, 1920]));
        assert_eq!(natural(2880, 2160, Some((4, 3))), Some([2880, 1620]));
        assert_eq!(natural(1440, 1080, Some((4, 3))), Some([1920, 1080]));
        // Nothing to divide by, and nothing to see.
        assert_eq!(natural(1280, 720, Some((0, 0))), Some([1280, 720]));
        for (width, height) in [(0, 720), (1280, -8), (65_536, 720)] {
            assert_eq!(natural(width, height, None), None);
        }
    }
}
