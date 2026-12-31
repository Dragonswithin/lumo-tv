// SPDX-License-Identifier: GPL-2.0-or-later
//! H.264 sequence parameter sets (H.264, 7.3.2.1). The coded dimensions determine
//! the number of stores. Cropping and pixel aspect only affect the visible dimensions.

use super::super::video::Code;
use super::super::video::headers::{self, Bits, Unit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sequence {
    pub coded: [u16; 2],
    pub visible: [u16; 2],
    pub pixel: Option<(i32, i32)>,
    pub references: u32,
    /// The sequence supplies its own clock to the decoder.
    pub timed: bool,
}

impl Sequence {
    /// Each entry bounds the coded width and height together. Equal
    /// areas can give different results. At 16 references the TV
    /// played 1920×800 but showed 232 of 240 frames at 1600×960.
    /// Crop and pixel aspect do not change the decoder's input.
    pub fn fits(self) -> bool {
        Self::can_store(self.coded, self.references)
    }

    /// A catalog may report only the visible size. If even that size
    /// cannot fit, skip the original. Admission still checks the coded
    /// size and reference count of every sequence before playback.
    pub fn can_store(size: [u16; 2], references: u32) -> bool {
        const LIMITS: &[[u16; 3]] = &include!("limits.json");
        let [width, height] = size;
        width > 0
            && height > 0
            && Code::H264.attempt(size).is_some()
            && LIMITS
                .iter()
                .any(|&[w, h, count]| width <= w && height <= h && references <= u32::from(count))
    }
}

/// A packet can carry several headers before its first slice. The display can
/// use the first available size. Admission checks must consider all of them.
pub fn sequences(picture: &[u8]) -> impl Iterator<Item = Sequence> {
    headers(picture).flatten()
}

/// Retain parse failures when checking a candidate for direct play.
pub fn headers(picture: &[u8]) -> impl Iterator<Item = Option<Sequence>> {
    presentations(picture).map(|header| Some(header?.0))
}

/// Presentation hints for a renderer reading ordinary YUV, separate
/// from the decoder's storage and timing constraints.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Colors {
    pub full_range: bool,
    pub matrix: Option<u8>,
}

pub fn presentations(picture: &[u8]) -> impl Iterator<Item = Option<(Sequence, Colors)>> {
    headers::sequences(picture, |unit| match unit.first().map(|head| head & 31) {
        Some(7) => Unit::Sequence,
        Some(1..=5) => Unit::Slice,
        _ => Unit::Other,
    })
    .map(parse)
}

fn parse(set: &[u8]) -> Option<(Sequence, Colors)> {
    let mut b = Bits::of_unit(&set[1..]);
    let profile = b.read(8)?;
    b.read(16)?; // constraint flags and level
    b.number()?; // parameter set id
    let chroma = match profile {
        66 | 77 | 88 => 1, // Baseline, Main and Extended use 4:2:0.
        100 => {
            let chroma = b.number()?;
            if chroma > 1 {
                return None;
            } // High, up to 4:2:0
            b.number()?;
            b.number()?;
            b.bit()?;
            if b.flag()? {
                for i in 0..8 {
                    if b.flag()? {
                        scaling_list(&mut b, if i < 6 { 16 } else { 64 })?;
                    }
                }
            }
            chroma
        }
        _ => return None,
    };
    b.number()?; // frame number width
    match b.number()? {
        0 => {
            b.number()?;
        }
        1 => {
            b.bit()?;
            b.number()?;
            b.number()?;
            let cycle = b.number()?;
            if cycle > 255 {
                return None;
            }
            b.skip_numbers(cycle)?;
        }
        2 => {}
        _ => return None,
    }
    let references = b.number()?;
    b.bit()?;
    // The coded height counts map units, each a row of macroblocks in a
    // progressive frame or two rows in a pair of fields.
    let mut width = (i64::from(b.number()?) + 1) * 16;
    let rows = i64::from(b.number()?) + 1;
    let fields = 2 - i64::from(b.bit()?);
    let mut height = rows * fields * 16;
    let coded = [u16::try_from(width).ok()?, u16::try_from(height).ok()?];
    if fields == 2 {
        b.bit()?;
    }
    b.bit()?;
    if b.flag()? {
        let unit = if chroma == 0 { 1 } else { 2 };
        width -= unit * (i64::from(b.number()?) + i64::from(b.number()?));
        height -= unit * fields * (i64::from(b.number()?) + i64::from(b.number()?));
    }
    let visible = [u16::try_from(width).ok()?, u16::try_from(height).ok()?];
    if visible.contains(&0) {
        return None;
    }
    // Keep a complete picture size usable even when the optional
    // presentation data ends early.
    let mut colors = Colors::default();
    let (pixel, timed) = if b.flag() == Some(true) {
        let pixel = b.aspect();
        (pixel, clock(&mut b, &mut colors).unwrap_or(false))
    } else {
        (None, false)
    };
    Some((
        Sequence {
            coded,
            visible,
            pixel,
            references,
            timed,
        },
        colors,
    ))
}

/// AVC VUI after the aspect ratio (H.264 Annex E). A variable frame
/// interval still has a clock. Leave it to the decoder in either case.
fn clock(b: &mut Bits<'_>, colors: &mut Colors) -> Option<bool> {
    if b.flag()? {
        b.bit()?; // overscan
    }
    if b.flag()? {
        b.skip(3)?; // video format
        colors.full_range = b.flag()?;
        if b.flag()? {
            b.skip(16)?; // primaries and transfer
            colors.matrix = Some(b.read(8)? as u8);
        }
    }
    if b.flag()? {
        b.skip_numbers(2)?; // chroma location
    }
    if !b.flag()? {
        return Some(false);
    }
    let tick = b.read(32)?;
    let scale = b.read(32)?;
    b.bit()?; // fixed frame rate
    Some(tick != 0 && scale != 0)
}

fn scaling_list(b: &mut Bits, count: usize) -> Option<()> {
    let mut value = 8;
    for _ in 0..count {
        let code = i64::from(b.number()?);
        let delta = if code % 2 == 0 {
            -(code / 2)
        } else {
            (code + 1) / 2
        };
        value = (value + delta).rem_euclid(256);
        if value == 0 {
            break;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Start of the SPS from solid-color 1920-wide x264 streams at 24 fps.
    const WIDE: &[u8] = &[0, 0, 1, 103, 100, 0, 50, 172, 76, 34, 3, 192, 50, 216, 8];
    const EIGHT: &[u8] = &[
        0, 0, 1, 103, 100, 0, 50, 172, 177, 32, 60, 1, 19, 242, 224, 34,
    ];
    const SIXTEEN: &[u8] = &[
        0, 0, 0, 1, 103, 100, 0, 51, 172, 76, 34, 3, 192, 17, 63, 46, 2,
    ];

    #[test]
    fn small_avc_may_be_full_range_or_use_the_hd_matrix() {
        // After aspect and overscan, describe the signal with an unspecified
        // format (5), range, primaries and transfer (both 2), then matrix.
        // Each of those three bytes starts one bit before a byte boundary.
        for (full, matrix) in [(false, 1u8), (true, 6)] {
            let flags = 0b0110_1010 | (u8::from(full) << 2);
            let input = [flags, 2 << 1, 2 << 1, matrix << 1, 0];
            let mut colors = Colors::default();
            assert_eq!(clock(&mut Bits::of_unit(&input), &mut colors), Some(false));
            assert_eq!((colors.full_range, colors.matrix), (full, Some(matrix)));
        }
    }

    #[test]
    fn read_the_clock_after_overscan_colours_and_chroma_location() {
        // A gray x264 frame with a 4:3 pixel ratio at 24 fps. Both
        // clock fields include an emulation-prevention byte.
        let timed = [
            0, 0, 1, 103, 100, 0, 31, 172, 217, 64, 80, 5, 187, 14, 181, 2, 2, 1, 165, 0, 0, 3, 0,
            1, 0, 0, 3, 0, 48, 15, 24, 49, 150,
        ];
        let seq = sequences(&timed).next().unwrap();
        assert_eq!(seq.pixel, Some((4, 3)));
        assert!(seq.timed);
        assert!(!sequences(&timed[..25]).next().unwrap().timed);
        let mut untimed = timed;
        untimed[18] &= !1;
        let seq = sequences(&untimed).next().unwrap();
        assert!(!seq.timed);
        assert_eq!(seq.visible, [1280, 720]);
        assert_eq!(seq.pixel, Some((4, 3)));
    }

    #[test]
    fn count_stores_before_crop_and_aspect() {
        for (data, rows, refs, fits) in [
            (WIDE, 800, 16, true),
            (EIGHT, 1088, 8, true),
            (SIXTEEN, 1088, 16, false),
        ] {
            let seq = sequences(data).next().unwrap();
            assert_eq!(seq.coded, [1920, rows]);
            assert_eq!(seq.references, refs);
            assert_eq!(seq.fits(), fits);
            if rows == 1088 {
                assert_eq!(seq.visible, [1920, 1080]);
            }
        }
        let mut seq = sequences(SIXTEEN).next().unwrap();
        seq.visible = [1280, 720];
        assert!(!seq.fits());
        seq.references = 9;
        assert!(!seq.fits());
        seq.coded = [1920, 976];
        assert!(!seq.fits());
        seq.coded = [1920, 960];
        seq.references = 10;
        assert!(seq.fits());
        seq.references = 11;
        assert!(!seq.fits());
        seq.coded = [1920, 800];
        assert!(seq.fits());
        seq.references = 17;
        assert!(!seq.fits());
    }

    #[test]
    fn count_the_coded_width_and_height_before_the_display_crop() {
        let mut seq = sequences(EIGHT).next().unwrap();
        for (coded, allowed) in [
            ([1440, 1088], 9),
            ([1280, 960], 16),
            ([1536, 960], 16),
            ([1536, 976], 16),
            ([1536, 1008], 10),
            ([1536, 1040], 10),
            ([1552, 960], 12),
            ([1600, 960], 12),
            ([1664, 960], 12),
            ([1664, 1040], 10),
            ([1664, 1088], 9),
            ([1792, 1088], 9),
            ([1792, 960], 11),
            ([1808, 1088], 8),
            ([1920, 816], 10),
            ([1920, 976], 8),
            ([1920, 1088], 8),
        ] {
            seq.coded = coded;
            seq.visible = [640, 360];
            seq.references = allowed;
            assert!(seq.fits(), "{coded:?}");
            seq.references += 1;
            assert!(!seq.fits(), "{coded:?}");
        }
        for coded in [[1936, 480], [720, 1280], [0, 480], [65535, 65535]] {
            seq.coded = coded;
            seq.references = 1;
            assert!(!seq.fits(), "{coded:?}");
        }
    }

    #[test]
    fn admission_also_sees_an_unreadable_set() {
        let frame = [&[0, 0, 1, 103][..], EIGHT, &[0, 0, 1, 101, 0x80]].concat();
        let mut all = headers(&frame);
        assert_eq!(all.next(), Some(None));
        assert!(all.next().unwrap().unwrap().fits());
        assert_eq!(all.next(), None);
        assert_eq!(sequences(&frame).count(), 1);
    }

    #[test]
    fn inspect_every_set_before_the_first_slice_and_only_those() {
        let data = [WIDE, SIXTEEN, &[0, 0, 1, 101], EIGHT].concat();
        let decisions: Vec<_> = sequences(&data).map(Sequence::fits).collect();
        assert_eq!(decisions, [true, false]);
        for len in 0..SIXTEEN.len() {
            if let Some(seq) = sequences(&SIXTEEN[..len]).next() {
                assert_eq!(seq.references, 16);
                assert!(!seq.fits());
            }
        }
    }
}
