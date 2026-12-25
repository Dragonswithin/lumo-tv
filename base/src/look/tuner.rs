// SPDX-License-Identifier: GPL-2.0-or-later
//! Red, green and blue as a person tunes them, and how the converter hears it.
//!
//! The converter has two places for this. Its color table has a strength for red, green
//! and blue, and it moves six colors in hue, saturation and brightness. Its curve turns
//! the values of the source into those for the panel, and it can be raised or lowered at
//! single points. `Tuner::table` and `Tuner::curve` make the two messages for `steps`.
//!
//! White comes from the TV itself: what a person changes is added to the strengths that
//! somebody measured on this one, see `factory`. For `Normal`, the converter also keeps a
//! curve from that time.
use super::{ColorTemperature, Gamma, Mode};
use crate::factory::Strengths;

/// The points of the curve that a person can change, in percent of the brightest value of
/// the source.
pub const POINTS: [u8; 11] = [5, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100];

/// What a person has tuned. A value of 0 changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tuner {
    /// Whether red, green and blue are in the picture. A color is easier to judge without
    /// the others.
    pub shown: [bool; 3],
    /// How much stronger red, green and blue are in bright parts, and how much in dark
    /// ones: -100 to 100, in the steps of `Strengths`.
    pub gain: [i8; 3],
    pub offset: [i8; 3],
    /// -50 to 50 for red, green, blue, cyan, magenta and yellow.
    pub hue: [i8; 6],
    pub saturation: [i8; 6],
    pub brightness: [i8; 6],
    /// How much red, green and blue there is more at each of `POINTS`: -50 to 50.
    pub points: [[i8; 3]; POINTS.len()],
}

impl Tuner {
    pub const NEUTRAL: Self = Self {
        shown: [true; 3],
        gain: [0; 3],
        offset: [0; 3],
        hue: [0; 6],
        saturation: [0; 6],
        brightness: [0; 6],
        points: [[0; 3]; POINTS.len()],
    };

    /// The color table for a TV whose white has these strengths. The converter has three to
    /// put it in: for most modes, for the calibrated ones, and for an HDR picture. The last one
    /// also has a matrix that brings the wider colors of such a picture to the panel.
    pub(super) fn table(&self, mode: Mode, hdr: bool, white: Strengths) -> Vec<u8> {
        /// The number of each color's hue. Its saturation and brightness come right after.
        const SHIFTS: [u8; 6] = [0, 5, 10, 15, 18, 21];
        let white = white.moved(self.gain, self.offset);
        let shown = self.shown.into_iter().zip(white.gain);
        let gain = shown.map(|(shown, gain)| if shown { gain } else { 0 });
        // The numbers of the white come again for the colors. The converter tells them apart by
        // their places: the first six parts are the white.
        let white = gain.chain(white.offset).map(u16::to_le_bytes);
        let mut parts: Vec<_> = (0..).zip(white).collect();
        for (color, first) in SHIFTS.into_iter().enumerate() {
            let shifts = [self.hue, self.saturation, self.brightness];
            let shifts = shifts.map(|shifts| i16::from(shifts[color]).to_le_bytes());
            parts.extend((first..).zip(shifts));
        }
        let place = match mode {
            _ if hdr => 2,
            Mode::Calibrated | Mode::CalibratedDark => 1,
            _ => 0,
        };
        let mut data = vec![place, 0, parts.len() as u8, 0];
        for (part, [low, high]) in parts {
            data.extend([part, 0, low, high]);
        }
        data
    }

    /// The curve from the values of the source to those for the panel. The converter has
    /// one for each color temperature. If the message begins with a size, it takes the one
    /// that was measured on this TV and is in its own memory. There is only one for
    /// `Normal`. Without it, the converter goes on with its usual one.
    pub(super) fn curve(&self, temperature: ColorTemperature, gamma: Gamma) -> Vec<u8> {
        /// Three colors with 1024 places of two bytes each.
        const MEASURED: u16 = 3 * 1024 * 2;
        /// The last place, for the brightest value of the source.
        const LAST: u32 = 1023;
        /// The curve ends at 4095, so a step is a thousandth of all that the panel can do.
        /// The converter takes a quarter of it at 5 percent and half of it at 10 percent.
        const STEP: i16 = 4;
        const ALL_COLORS: u8 = 7;
        let size = match temperature {
            ColorTemperature::Normal => MEASURED,
            ColorTemperature::Cool | ColorTemperature::Computer => 0,
        };
        let mut data = size.to_le_bytes().to_vec();
        data.extend([temperature as u8, gamma as u8]);
        if self.points == Self::NEUTRAL.points {
            data.extend([0, 0, ALL_COLORS]);
            return data;
        }
        // One more point keeps black as it is.
        data.extend([1 + POINTS.len() as u8, 0, ALL_COLORS]);
        for color in 0..3 {
            let points = self.points.map(|point| STEP * i16::from(point[color]));
            let points = [0].into_iter().chain(points);
            data.extend(points.flat_map(i16::to_le_bytes));
        }
        let places = POINTS.map(|percent| ((u32::from(percent) * LAST + 50) / 100) as u16);
        let places = [0].into_iter().chain(places);
        data.extend(places.flat_map(u16::to_le_bytes));
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::factory::White;

    const NORMAL: ColorTemperature = ColorTemperature::Normal;

    fn neutral() -> Strengths {
        White::NEUTRAL.strengths(NORMAL)
    }

    /// The value of a part in a table.
    fn part(table: &[u8], part: u8) -> i16 {
        let (parts, rest) = table[4..].as_chunks();
        assert!(parts.len() == 24 && rest.is_empty());
        let [_, _, low, high] = *parts
            .iter()
            .find(|entry: &&[u8; 4]| entry[0] == part)
            .unwrap();
        i16::from_le_bytes([low, high])
    }

    /// The numbers behind the head of a curve, in rows of 12.
    fn rows(curve: &[u8]) -> Vec<Vec<i16>> {
        let (numbers, rest) = curve[7..].as_chunks();
        assert!(rest.is_empty());
        let numbers: Vec<_> = numbers.iter().map(|two| i16::from_le_bytes(*two)).collect();
        numbers.chunks(12).map(<[_]>::to_vec).collect()
    }

    #[test]
    fn a_table_begins_with_the_strengths() {
        let white = Strengths {
            gain: [500, 501, 502],
            offset: [510, 511, 1023],
        };
        let table = Tuner::NEUTRAL.table(Mode::Standard, false, white);
        let expected = [
            [0, 0, 0x18, 0],
            [0, 0, 0xf4, 1],
            [1, 0, 0xf5, 1],
            [2, 0, 0xf6, 1],
            [3, 0, 0xfe, 1],
            [4, 0, 0xff, 1],
            [5, 0, 0xff, 3],
            [0, 0, 0, 0],
            [1, 0, 0, 0],
        ];
        assert_eq!(table[..36], expected.concat());
        assert_eq!(table.len(), 100);
        let place = |mode, hdr| Tuner::NEUTRAL.table(mode, hdr, white)[0];
        assert_eq!(place(Mode::Calibrated, false), 1);
        assert_eq!(
            [Mode::Calibrated, Mode::Game].map(|mode| place(mode, true)),
            [2; 2]
        );
    }

    #[test]
    fn a_change_is_added_to_the_white_of_the_tv() {
        let tuner = Tuner {
            gain: [-100, 5, 100],
            offset: [100, 0, -7],
            ..Tuner::NEUTRAL
        };
        let white = Strengths {
            gain: [500, 501, 1000],
            offset: [510, 511, 512],
        };
        let table = tuner.table(Mode::Standard, false, white);
        let parts = [0, 1, 2, 3, 4, 5].map(|number| part(&table, number));
        // The shifts have the same numbers, but they come later.
        assert_eq!(parts, [400, 506, 1023, 610, 511, 505]);
    }

    #[test]
    fn a_color_can_leave_the_picture() {
        let tuner = Tuner {
            shown: [false, false, true],
            gain: [50, 0, 0],
            ..Tuner::NEUTRAL
        };
        let table = tuner.table(Mode::Standard, false, neutral());
        assert_eq!([0, 1, 2].map(|number| part(&table, number)), [0, 0, 512]);
    }

    #[test]
    fn every_color_has_three_numbers_of_its_own() {
        let tuner = Tuner {
            hue: [-50, 2, 3, 4, 5, 6],
            saturation: [11, 12, 13, 14, 15, 16],
            brightness: [21, 22, 23, 24, 25, 50],
            ..Tuner::NEUTRAL
        };
        let table = tuner.table(Mode::Standard, false, neutral());
        let (parts, _) = table[28..].as_chunks::<4>();
        let parts: Vec<_> = parts
            .iter()
            .map(|[part, _, low, high]| (*part, i16::from_le_bytes([*low, *high])))
            .collect();
        let expected = [
            [(0, -50), (1, 11), (2, 21)],
            [(5, 2), (6, 12), (7, 22)],
            [(10, 3), (11, 13), (12, 23)],
            [(15, 4), (16, 14), (17, 24)],
            [(18, 5), (19, 15), (20, 25)],
            [(21, 6), (22, 16), (23, 50)],
        ];
        assert_eq!(parts, expected.concat());
    }

    #[test]
    fn normal_white_has_the_curve_that_was_measured() {
        for (temperature, curve) in [
            (ColorTemperature::Cool, [0, 0, 0, 3, 0, 0, 7]),
            (ColorTemperature::Normal, [0, 0x18, 1, 3, 0, 0, 7]),
            (ColorTemperature::Computer, [0, 0, 2, 3, 0, 0, 7]),
        ] {
            assert_eq!(Tuner::NEUTRAL.curve(temperature, Gamma::G22), curve);
        }
    }

    #[test]
    fn a_curve_moves_at_the_points_that_somebody_changed() {
        let mut tuner = Tuner::NEUTRAL;
        tuner.points[0] = [20, 0, 0];
        tuner.points[5] = [0, -50, 0];
        tuner.points[10] = [0, 0, 50];
        let curve = tuner.curve(NORMAL, Gamma::G20);
        assert_eq!(curve[..7], [0, 0x18, 1, 1, 12, 0, 7]);
        let mut expected = vec![vec![0; 12]; 3];
        expected[0][1] = 80;
        expected[1][6] = -200;
        expected[2][11] = 200;
        expected.push(vec![
            0, 51, 102, 205, 307, 409, 512, 614, 716, 818, 921, 1023,
        ]);
        assert_eq!(rows(&curve), expected);
    }
}
