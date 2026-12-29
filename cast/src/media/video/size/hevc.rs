// SPDX-License-Identifier: GPL-2.0-or-later
//! Convert the HEVC sequence geometry to the receiver's square dots.
use super::natural;
use lumo_line::cast::video::hevc;

pub(super) fn size(data: &[u8]) -> Option<[u16; 2]> {
    let sequence = hevc::headers(data).next()??;
    let [width, height] = sequence.visible.map(i64::from);
    natural(width, height, sequence.pixel)
}

#[cfg(test)]
pub(in crate::media) mod tests {
    use super::super::tests::bytes;
    use super::*;

    /// 3840x2160 in Main 10. Like the others in here, a set that x265 made from testsrc2.
    pub(in crate::media) const UHD: &[u8] = &[
        0, 0, 1, 66, 1, 1, 34, 32, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 153, 160, 1, 224, 32, 2,
        28, 77, 150, 86, 105, 36, 202, 240, 22, 128, 128, 0, 0, 3, 0, 128, 0, 0, 30, 4,
    ];

    #[test]
    fn visible_dimensions_exclude_coded_padding() {
        assert_eq!(size(UHD), Some([3840, 2160]));
        let small = [
            0, 0, 1, 66, 1, 1, 1, 96, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 90, 160, 6, 178, 1,
            225, 215, 150, 86, 105, 36, 202, 240, 22, 128, 128,
        ];
        assert_eq!(size(&small), Some([854, 480]));
        let upright = [
            0, 0, 1, 66, 1, 1, 1, 96, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 120, 160, 2, 28, 128,
            30, 5, 150, 86, 105, 36, 202, 240, 22, 128, 128,
        ];
        assert_eq!(size(&upright), Some([1080, 1920]));
    }

    #[test]
    fn dots_have_a_shape_behind_temporal_layers_and_weights() {
        // 1440x1080 with dots of 4:3 in three temporal layers, with the usual weights.
        let layers = [
            0, 0, 1, 66, 1, 4, 1, 96, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 120, 0, 0, 160, 2, 208,
            128, 16, 229, 150, 86, 82, 178, 149, 150, 73, 57, 94, 28, 208, 16,
        ];
        assert_eq!(size(&layers), Some([1920, 1080]));
        // 720x576 with dots of 64:45, which both numbers follow in full.
        let wide = [
            0, 0, 1, 66, 1, 1, 1, 96, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 90, 160, 5, 162, 0,
            144, 89, 101, 102, 146, 76, 175, 255, 0, 64, 0, 45, 104, 8,
        ];
        assert_eq!(size(&wide), Some([1024, 576]));
        assert_eq!(size(&wide[..36]), Some([720, 576]));
    }

    #[test]
    fn no_size_from_a_slice_another_layer_or_a_short_header() {
        // The size ends in the 28th byte. Without the rest, dots are square.
        for i in 0..28 {
            assert_eq!(size(&UHD[..i]), None);
        }
        assert_eq!(size(&UHD[..28]), Some([3840, 2160]));
        let slice = [&[0, 0, 1, 38, 1][..], UHD].concat();
        assert_eq!(size(&slice), None);
        let mut second = UHD.to_vec();
        second[4] |= 1 << 3;
        assert_eq!(size(&second), None);
        assert_eq!(size(&[&second[..], UHD].concat()), Some([3840, 2160]));
        // 640x480 with a color for each dot.
        let colors = [
            0, 0, 1, 66, 1, 1, 4, 8, 0, 0, 3, 0, 158, 8, 0, 0, 3, 0, 0, 90, 144, 0, 160, 64, 60,
            44, 178, 179, 73, 38, 87,
        ];
        assert_eq!(size(&colors), None);
    }

    /// Numbers as they are in a set: as many zeros in front as there are bits after the first one.
    fn numbers(values: &[u32]) -> String {
        let code = |value: &u32| {
            let length = 2 * (value + 1).ilog2() as usize + 1;
            format!("{:0length$b}", value + 1)
        };
        values.iter().map(code).collect()
    }

    /// A set with these fields, and with the bytes against false start codes.
    fn unit(fields: &str) -> Vec<u8> {
        let mut unit = vec![0, 0, 1, 66, 1];
        for byte in bytes(fields) {
            if unit.ends_with(&[0, 0]) && byte < 4 {
                unit.push(3);
            }
            unit.push(byte);
        }
        unit
    }

    #[test]
    fn every_optional_part_in_front_of_the_dots_has_its_length() {
        let ones = |count| "1".repeat(count);
        // A list with its own weights, and one that takes them from an earlier one.
        let two = |weights| ["1", &numbers(&vec![5; weights]), "0", &numbers(&[1])].concat();
        let fields = [
            // Three temporal layers. After the whole stream, one of them has a profile and a
            // level, and the next one only a level.
            "0000 010 0",
            &ones(96),
            "11 01 0000 0000 0000",
            &ones(96 + 8),
            // The size with its borders, the depths, and 16 bits for the number of a picture.
            &numbers(&[0, 1, 728, 480]),
            "1",
            &numbers(&[1, 3, 0, 0, 2, 2, 12]),
            // How many pictures wait, for each layer. Sizes of the blocks.
            "1",
            &numbers(&[4, 2, 5, 4, 2, 5, 4, 2, 5, 0, 3, 0, 3, 1, 1]),
            // Weights.
            "11",
            &two(16).repeat(3),
            &two(64).repeat(3),
            &two(65).repeat(4),
            // Blocks without compression.
            "11 1 0111 0111",
            &numbers(&[0, 2]),
            "1",
            // Four sets of pictures: two earlier ones and a later one, two sets that follow from
            // the one before, with three of four and two of four, and another one of its own.
            &numbers(&[4, 2, 1, 0]),
            "1",
            &numbers(&[7]),
            "0",
            &numbers(&[3]),
            "1",
            "1 0",
            &numbers(&[4]),
            "1 01 00 1",
            "1 1",
            &numbers(&[0]),
            "00 00 1 01",
            "0",
            &numbers(&[1, 0, 0]),
            "1",
            // Two pictures that stay for long.
            "1",
            &numbers(&[2]),
            &ones(2 * (16 + 1)),
            "00",
        ]
        .concat();
        let dots = format!("1 1 11111111 {:016b} {:016b}", 8, 9);
        assert_eq!(size(&unit(&(fields.clone() + &dots))), Some([640, 480]));
        assert_eq!(size(&unit(&(fields + "0"))), Some([720, 480]));
    }
}
