// SPDX-License-Identifier: GPL-2.0-or-later
//! Display dimensions from the same parameter set Base uses for admission.
use super::natural;
use lumo_line::cast::h264::sequences;

pub(super) fn size(data: &[u8]) -> Option<[u16; 2]> {
    let sequence = sequences(data).next()?;
    let [width, height] = sequence.visible.map(i64::from);
    natural(width, height, sequence.pixel)
}

#[cfg(test)]
pub(in crate::media) mod tests {
    use super::*;

    // Beginning of sequence headers generated with x264 from testsrc2.
    pub(in crate::media) const HD: &[u8] = &[0, 0, 1, 103, 100, 0, 31, 172, 180, 2, 128, 45, 216];
    pub(in crate::media) const FULL: &[u8] =
        &[0, 0, 0, 1, 103, 100, 0, 40, 172, 180, 3, 192, 17, 63, 46];

    #[test]
    fn visible_dimensions_exclude_coded_padding() {
        assert_eq!(size(HD), Some([1280, 720]));
        assert_eq!(size(FULL), Some([1920, 1080]));
        let main = [
            0, 0, 1, 9, 16, 0, 0, 1, 103, 77, 64, 30, 218, 2, 128, 246, 192,
        ];
        assert_eq!(size(&main), Some([640, 480]));
        let baseline = [0, 0, 1, 103, 66, 192, 31, 218, 3, 96, 247, 155, 192];
        assert_eq!(size(&baseline), Some([854, 480]));
    }

    #[test]
    fn a_picture_can_be_higher_than_wide_or_larger_than_the_screen() {
        // Beginning of x264 sequence headers from testsrc2.
        let upright = [
            0, 0, 1, 103, 100, 0, 40, 172, 217, 64, 68, 3, 199, 151, 192, 68, 0,
        ];
        assert_eq!(size(&upright), Some([1080, 1920]));
        let large = [
            0, 0, 1, 103, 100, 0, 50, 172, 217, 64, 40, 0, 181, 176, 17, 0, 0,
        ];
        assert_eq!(size(&large), Some([2560, 1440]));
    }

    #[test]
    fn receiver_sees_natural_dimensions_after_crop_and_sample_aspect() {
        // Beginning of x264 sequence headers from color and setsar.
        let hd = [
            0, 0, 0, 1, 103, 100, 0, 40, 172, 217, 64, 90, 2, 39, 229, 195, 132,
        ];
        let wide = [
            0, 0, 0, 1, 103, 100, 0, 30, 172, 217, 64, 180, 18, 111, 252, 1, 0, 0, 180,
        ];
        let narrow = [
            0, 0, 0, 1, 103, 100, 0, 30, 172, 217, 64, 180, 61, 191, 240, 0, 128, 0, 145,
        ];
        let extra_wide = [
            0, 0, 0, 1, 103, 100, 0, 40, 172, 217, 64, 120, 2, 39, 229, 196, 4,
        ];
        assert_eq!(size(&hd), Some([1920, 1080])); // 1440x1080, 4:3
        assert_eq!(size(&wide), Some([1024, 576])); // 720x576, 64:45
        assert_eq!(size(&narrow), Some([640, 480])); // 720x480, 8:9
        assert_eq!(size(&extra_wide), Some([1920, 540])); // 1920x1080, 2:1
        assert_eq!(size(&narrow[..18]), Some([720, 480]));
    }

    #[test]
    fn no_size_from_a_slice_or_a_short_or_impossible_header() {
        for i in 0..FULL.len() {
            assert_eq!(size(&FULL[..i]), None);
        }
        let slice = [&[0, 0, 1, 101][..], HD].concat();
        assert_eq!(size(&slice), None);
        let mut invalid = vec![0, 0, 1, 103, 77];
        invalid.extend([0; 100]);
        assert_eq!(size(&invalid), None);
    }
}
