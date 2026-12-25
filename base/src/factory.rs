// SPDX-License-Identifier: GPL-2.0-or-later
//! What the factory left on this one TV.
//!
//! TVs of the same model can have different panels, and two panels of the same kind never
//! have quite the same white. So each TV knows its panel, and somebody measured once how
//! strong red, green and blue have to be on it. These values belong to this TV alone. Lumo
//! reads them here at every start. It never writes to their files and never copies them.
//! Without them the picture still works, only its white can be a little off.
//!
//! The converter keeps one more measured curve in a memory of its own, see `look::steps`.
use crate::look::ColorTemperature;
use crate::note;
use std::fs::read;
use std::io::{Error, ErrorKind, Result};

/// The locked part of the system writes the number of the panel into this file at every
/// start. It has it from the TV's protected data.
const PANEL: &str = "/tmp/panelid";
/// The measured strengths of red, green and blue, on the data partition.
const WHITE: &str = "/data/Factory/APPFacInfo_WhiteBalance";

/// What `Picture` has to know about this TV.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Factory {
    /// The number by which the converter knows the panel.
    pub panel: Option<u8>,
    pub white: White,
}

impl Factory {
    /// Read everything. The data partition has to be there already, see `store::mount`.
    pub fn read() -> Self {
        let panel = read(PANEL).ok();
        let white = read(WHITE).and_then(|file| White::parse(&file));
        Self {
            panel: panel.and_then(|text| number(&text)),
            white: white.unwrap_or_else(|error| {
                note!("factory: no measured white: {error}");
                White::NEUTRAL
            }),
        }
    }
}

/// The number in the file `PANEL`, which is written like `0x27`.
fn number(text: &[u8]) -> Option<u8> {
    let text = str::from_utf8(text).ok()?.trim();
    u8::from_str_radix(text.trim_start_matches("0x"), 16).ok()
}

/// How the converter has to change red, green and blue: what it multiplies them by, and
/// then what it adds to them. All go from 0 to 1023, and `NEUTRAL` changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strengths {
    pub gain: [u16; 3],
    pub offset: [u16; 3],
}

impl Strengths {
    const NEUTRAL: Self = Self {
        gain: [NEUTRAL; 3],
        offset: [NEUTRAL; 3],
    };

    /// The same after somebody has moved them by these steps, as far as they go.
    pub fn moved(self, gain: [i8; 3], offset: [i8; 3]) -> Self {
        let moved = |from: [u16; 3], by: [i8; 3]| {
            std::array::from_fn(|color| {
                let strength = from[color].saturating_add_signed(by[color].into());
                strength.min(HIGHEST)
            })
        };
        Self {
            gain: moved(self.gain, gain),
            offset: moved(self.offset, offset),
        }
    }
}

const NEUTRAL: u16 = 512;
const HIGHEST: u16 = 1023;

/// The measured strengths for each `ColorTemperature`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct White([Strengths; 3]);

impl White {
    /// For a panel that nobody has measured.
    pub const NEUTRAL: Self = Self([Strengths::NEUTRAL; 3]);

    /// The strengths for a color temperature.
    pub fn strengths(&self, temperature: ColorTemperature) -> Strengths {
        self.0[temperature as usize]
    }

    /// The first four bytes of the file do not matter here. After them come a version, the
    /// letters `7XS`, 18 numbers and a checksum of all that, each with the lowest byte
    /// first. The numbers are the gains for red, green and blue and the offsets for red,
    /// blue and green, in this order, and each of them for the three color temperatures.
    fn parse(file: &[u8]) -> Result<Self> {
        let broken = || Error::new(ErrorKind::InvalidData, "the file is damaged");
        let (body, sum) = file
            .get(4..)
            .and_then(<[u8]>::split_last_chunk)
            .ok_or_else(broken)?;
        let (words, _) = body.as_chunks();
        let words: &[[u8; 4]; 19] = words.try_into().map_err(|_| broken())?;
        if words[0][1..] != *b"7XS" || u32::from_le_bytes(*sum) != checksum(body) {
            return Err(broken());
        }
        let mut white = Self::NEUTRAL;
        for (place, word) in words[1..].iter().enumerate() {
            let value = u32::from_le_bytes(*word);
            if value == 0 || value > HIGHEST.into() {
                return Err(Error::other("nobody has measured this TV"));
            }
            let (kind, temperature) = (place / 3, &mut white.0[place % 3]);
            let part = match kind {
                0..3 => &mut temperature.gain[kind],
                _ => &mut temperature.offset[[0, 2, 1][kind - 3]],
            };
            *part = value as u16;
        }
        Ok(white)
    }
}

/// The checksum CRC-32, but without its last step, which would turn all bits around.
fn checksum(data: &[u8]) -> u32 {
    data.iter().fold(u32::MAX, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            (sum >> 1) ^ (0xedb8_8320 * (sum & 1))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with made-up numbers.
    fn file(numbers: [u32; 18]) -> Vec<u8> {
        let mut body = b"\x017XS".to_vec();
        body.extend(numbers.into_iter().flat_map(u32::to_le_bytes));
        let sum = checksum(&body).to_le_bytes();
        [b"abcd".as_slice(), &body, &sum].concat()
    }

    #[test]
    fn the_checksum_is_the_common_one_without_its_last_step() {
        assert_eq!(checksum(b"123456789"), !0xcbf4_3926);
    }

    #[test]
    fn every_number_has_its_place() {
        let numbers = std::array::from_fn(|place| 100 + place as u32);
        let white = White::parse(&file(numbers)).unwrap();
        for (temperature, gain, offset) in [
            (ColorTemperature::Cool, [100, 103, 106], [109, 115, 112]),
            (ColorTemperature::Normal, [101, 104, 107], [110, 116, 113]),
            (ColorTemperature::Computer, [102, 105, 108], [111, 117, 114]),
        ] {
            let expected = Strengths { gain, offset };
            assert_eq!(white.strengths(temperature), expected, "{temperature:?}");
        }
    }

    #[test]
    fn a_damaged_file_is_not_used() {
        let good = file([500; 18]);
        assert!(White::parse(&good).is_ok());
        for place in 4..good.len() {
            let mut bad = good.clone();
            bad[place] ^= 4;
            assert!(White::parse(&bad).is_err(), "{place}");
        }
        for length in [0, 3, 4, 8, 80, 83] {
            assert!(White::parse(&good[..length]).is_err(), "{length}");
        }
        assert!(White::parse(&[good.as_slice(), &[0; 4]].concat()).is_err());
    }

    #[test]
    fn a_tv_that_nobody_measured_stays_neutral() {
        for value in [0, 1024] {
            let mut numbers = [512; 18];
            numbers[7] = value;
            assert!(White::parse(&file(numbers)).is_err(), "{value}");
        }
    }

    #[test]
    fn a_change_stays_within_the_limits() {
        let strengths = Strengths {
            gain: [50, 512, 1000],
            offset: [1023, 0, 300],
        };
        let expected = Strengths {
            gain: [0, 612, 1023],
            offset: [1023, 0, 299],
        };
        assert_eq!(strengths.moved([-100, 100, 100], [1, -1, -1]), expected);
        assert_eq!(strengths.moved([0; 3], [0; 3]), strengths);
    }

    #[test]
    fn the_number_of_the_panel_comes_from_the_tv() {
        assert_eq!(number(b"0x27\n"), Some(0x27));
        assert_eq!(number(b"5"), Some(5));
        for other in ["", "0x127", "panel"] {
            assert_eq!(number(other.as_bytes()), None, "{other}");
        }
    }
}
