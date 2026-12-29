// SPDX-License-Identifier: GPL-2.0-or-later
//! The colors of a photo from a newer phone.
//!
//! Many phones save photos with the primaries of Display P3, whose red and green are stronger than
//! those of sRGB. The same numbers mean less color on the screen of the TV, so such a photo would look pale.
//! Immich keeps the colors of the camera and says so with an ICC profile in the preview.
//!
//! Only the primaries of the profile count here, because Display P3 has the same curve as sRGB. A
//! profile with other ones changes nothing. That is how a picture without a profile is shown, too.
use std::array::from_fn;

const NAME: &[u8] = b"ICC_PROFILE\0";
/// Red, green and blue of Display P3 as X, Y and Z under the light of a profile, D50. See ICC.1 and
/// SMPTE EG 432-1.
const P3: [[f32; 3]; 3] = [
    [0.5151, 0.2412, -0.0011],
    [0.2920, 0.6922, 0.0419],
    [0.1571, 0.0666, 0.7841],
];
/// How much of each P3 color is in red, green and blue of sRGB, in parts of 4096. It follows from the
/// primaries of both, which have the same white. So each line has all of the parts.
const TO_SRGB: [[i32; 3]; 3] = [[5017, -921, 0], [-172, 4268, 0], [-80, -322, 4498]];
/// The steps between dark and bright light, before the curve.
const LIGHTS: usize = 4096;

#[derive(Default)]
pub(super) struct Gamut {
    is_wide: bool,
}

/// The three numbers of a tag with a color, each with 16 bits after the point.
fn color(profile: &[u8], tag: &[u8; 4]) -> Option<[f32; 3]> {
    let word = |at: usize| Some(u32::from_be_bytes(*profile.get(at..)?.first_chunk()?));
    let count = word(128)?.min(100) as usize;
    let entry = (0..count).map(|number| 132 + 12 * number);
    let entry = entry
        .into_iter()
        .find(|at| profile.get(*at..at + 4) == Some(tag))?;
    let at = usize::try_from(word(entry + 4)?).ok()?;
    let number = |place: usize| Some(word(at.checked_add(8 + 4 * place)?)? as i32 as f32 / 65536.0);
    Some([number(0)?, number(1)?, number(2)?])
}

impl Gamut {
    /// A piece that can have the profile. A long one has several, and the first has the primaries.
    pub fn read(&mut self, data: &[u8]) {
        let Some([1, _, profile @ ..]) = data.strip_prefix(NAME) else {
            return;
        };
        let is_p3 = |(tag, p3): (&[u8; 4], [f32; 3])| {
            let found = color(profile, tag);
            found.is_some_and(|found| found.iter().zip(p3).all(|(a, b)| (a - b).abs() < 0.004))
        };
        self.is_wide = [b"rXYZ", b"gXYZ", b"bXYZ"].into_iter().zip(P3).all(is_p3);
    }

    /// `None` if the colors are those of the screen already.
    pub fn change(&self) -> Option<Change> {
        if !self.is_wide {
            return None;
        }
        // The curve of IEC 61966-2-1 in both directions.
        let light: [i32; 256] = from_fn(|code| {
            let code = code as f32 / 255.0;
            let light = match code {
                ..=0.04045 => code / 12.92,
                _ => ((code + 0.055) / 1.055).powf(2.4),
            };
            (light * (LIGHTS - 1) as f32).round() as i32
        });
        let codes = (0..LIGHTS)
            .map(|light| {
                let light = light as f32 / (LIGHTS - 1) as f32;
                let code = match light {
                    ..=0.003_130_8 => light * 12.92,
                    _ => 1.055 * light.powf(1.0 / 2.4) - 0.055,
                };
                (code * 255.0).round() as u8
            })
            .collect();
        Some(Change { light, codes })
    }
}

/// The way from one kind of colors to the other.
pub(super) struct Change {
    /// The light of each code, and the code of each light.
    light: [i32; 256],
    codes: Vec<u8>,
}

impl Change {
    /// Red, green and blue of a point.
    pub fn of(&self, point: [u8; 3]) -> [u8; 3] {
        let from = point.map(|code| self.light[usize::from(code)]);
        TO_SRGB.map(|parts| {
            let parts = parts.iter().zip(from);
            let sum: i32 = parts.map(|(part, light)| part * light).sum();
            self.codes[((sum + 2048) >> 12).clamp(0, LIGHTS as i32 - 1) as usize]
        })
    }
}
