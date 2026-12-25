// SPDX-License-Identifier: GPL-2.0-or-later
//! The formats in which sound comes through a cable.
//!
//! Stereo is plain sound: the samples themselves. The others are compressed and come in
//! pieces (IEC 61937) that take the place of samples. Played as samples, they are a noise at
//! full level. This module knows the numbers by which others call a format, and what the TV
//! can do with it. `Heard` is what becomes of the sound that arrives. `Formats` is what a device
//! can take, and `Digital` is the choice of a person for the devices that get digital sound.
use std::fmt;
use std::ops::BitAnd;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Format {
    Stereo,
    DolbyDigital,
    DolbyDigitalPlus,
    Dts,
}

impl Format {
    /// Those that can go out as they arrived, instead of as stereo.
    pub const COMPRESSED: [Self; 3] = [Self::DolbyDigital, Self::DolbyDigitalPlus, Self::Dts];

    /// The format by the number that the audio processor has for what arrives. `None` stands
    /// for nothing at all and for a format that it does not know.
    pub fn heard(number: u32) -> Option<Self> {
        Some(match number {
            1 => Self::Stereo,
            2 => Self::DolbyDigital,
            3 => Self::Dts,
            4 => Self::DolbyDigitalPlus,
            _ => return None,
        })
    }

    /// The number of the format in the ID card of a device and in the words of a sound bar
    /// (CTA-861).
    pub fn code(self) -> u8 {
        match self {
            Self::Stereo => 1,
            Self::DolbyDigital => 2,
            Self::Dts => 7,
            Self::DolbyDigitalPlus => 10,
        }
    }

    /// Whether the TV can play it itself. The firmware of its chips has decoders for both
    /// formats of Dolby, but none for DTS.
    pub fn is_played(self) -> bool {
        self != Self::Dts
    }

    pub fn is_compressed(self) -> bool {
        self != Self::Stereo
    }

    /// Its name where it stands alone, as in the menu.
    pub fn title(self) -> &'static str {
        match self {
            Self::Stereo => "Stereo",
            Self::DolbyDigital => "Dolby Digital",
            Self::DolbyDigitalPlus => "Dolby Digital Plus",
            Self::Dts => "DTS",
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Stereo => "stereo",
            other => other.title(),
        })
    }
}

/// The sound of the chosen input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub format: Format,
    /// Whether it leaves for a sound bar or the optical socket as it arrived. If not, those get
    /// stereo.
    pub handed_on: bool,
}

impl Heard {
    /// The format that leaves the TV.
    pub fn leaves(self) -> Format {
        if self.handed_on {
            self.format
        } else {
            Format::Stereo
        }
    }

    /// Whether nobody plays it: the TV has no decoder for it, and no device gets it.
    pub fn is_lost(self) -> bool {
        !self.handed_on && !self.format.is_played()
    }
}

/// Some of the compressed formats. Everybody takes stereo, so nothing has to say that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Formats(u8);

impl Formats {
    pub const NONE: Self = Self(0);

    pub fn has(self, format: Format) -> bool {
        self.0 >> format as u8 & 1 == 1
    }
}

impl FromIterator<Format> for Formats {
    fn from_iter<I: IntoIterator<Item = Format>>(formats: I) -> Self {
        let compressed = formats.into_iter().filter(|format| format.is_compressed());
        Self(compressed.fold(0, |all, format| all | 1 << format as u8))
    }
}

/// What both can take.
impl BitAnd for Formats {
    type Output = Self;

    fn bitand(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

impl fmt::Display for Formats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("stereo")?;
        let mut all = Format::COMPRESSED
            .iter()
            .filter(|format| self.has(**format));
        all.try_for_each(|format| write!(f, ", {format}"))
    }
}

/// The form of the sound for a digital device, which is a sound bar at the return channel or
/// anything at the optical socket.
///
/// A device that cannot play a format is silent with it, or makes a noise. A sound bar can be
/// asked, see `sound_bar`. The optical socket has no way for an answer, so there a person has
/// to know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Digital {
    /// Only what a sound bar has said that it can play.
    Auto,
    /// Always stereo.
    Pcm,
    DolbyDigital,
    /// Both formats that fit through every optical cable. Dolby Digital Plus needs four times
    /// the rate, so it only goes to a sound bar that has said that it can play it.
    Bitstream,
}

impl Digital {
    /// What goes out as it arrived. `known` is what the device has said that it can play.
    pub fn untouched(self, known: Option<Formats>) -> Formats {
        let dolby = Formats::from_iter([Format::DolbyDigital]);
        match (self, known) {
            (Self::Pcm, _) | (Self::Auto, None) => Formats::NONE,
            (Self::DolbyDigital, None) => dolby,
            (Self::DolbyDigital, Some(known)) => known & dolby,
            (Self::Bitstream, None) => Formats::from_iter([Format::DolbyDigital, Format::Dts]),
            (Self::Auto | Self::Bitstream, Some(known)) => known,
        }
    }

    /// The compressed sound that the HDMI sockets promise, see `edid`: what a person vouches
    /// for, and what the last sound bar could play. That one can be off at any time. So the TV
    /// has to play it as well, which leaves out DTS.
    pub fn promised(self, last: Formats) -> Formats {
        let (person, sound_bar) = (self.untouched(None), self.untouched(Some(last)));
        let fits =
            |format: &Format| person.has(*format) || sound_bar.has(*format) && format.is_played();
        Format::COMPRESSED.into_iter().filter(fits).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_are_a_set() {
        let film = Formats::from_iter([Format::DolbyDigital, Format::Dts, Format::Stereo]);
        assert_eq!(film.to_string(), "stereo, Dolby Digital, DTS");
        assert!(film.has(Format::Dts) && !film.has(Format::DolbyDigitalPlus));
        assert!(!film.has(Format::Stereo));
        let dolby = Formats::from_iter([Format::DolbyDigitalPlus, Format::DolbyDigital]);
        assert_eq!(film & dolby, Formats::from_iter([Format::DolbyDigital]));
        assert_eq!(film & Formats::NONE, Formats::default());
        assert_eq!(Formats::NONE.to_string(), "stereo");
    }

    #[test]
    fn a_device_never_gets_a_format_that_nobody_vouches_for() {
        let [dolby, plus, dts] = Format::COMPRESSED;
        let modes = [
            Digital::Auto,
            Digital::Pcm,
            Digital::DolbyDigital,
            Digital::Bitstream,
        ];
        let sent = |known: Option<Formats>| modes.map(|mode| mode.untouched(known));
        let set = |formats: &[Format]| Formats::from_iter(formats.iter().copied());
        // Nobody has said anything, so only the choice of the person counts.
        assert_eq!(
            sent(None),
            [set(&[]), set(&[]), set(&[dolby]), set(&[dolby, dts])]
        );
        // A sound bar for films, and one that knows no compressed format at all.
        let film = set(&[dolby, plus]);
        assert_eq!(sent(Some(film)), [film, set(&[]), set(&[dolby]), film]);
        assert_eq!(sent(Some(Formats::NONE)), [Formats::NONE; 4]);
    }

    #[test]
    fn the_sockets_promise_dts_only_if_a_person_wants_it() {
        let [dolby, plus, dts] = Format::COMPRESSED;
        let modes = [
            Digital::Auto,
            Digital::Pcm,
            Digital::DolbyDigital,
            Digital::Bitstream,
        ];
        let promised = |last: &[Format]| {
            let last = Formats::from_iter(last.iter().copied());
            modes.map(|mode| mode.promised(last).to_string())
        };
        let (none, only_dolby, both) = (
            "stereo",
            "stereo, Dolby Digital",
            "stereo, Dolby Digital, DTS",
        );
        // There was no sound bar yet.
        assert_eq!(promised(&[]), [none, none, only_dolby, both]);
        // It could play everything.
        let (played, all) = (
            "stereo, Dolby Digital, Dolby Digital Plus",
            "stereo, Dolby Digital, Dolby Digital Plus, DTS",
        );
        let everything = [dolby, plus, dts];
        assert_eq!(promised(&everything), [played, none, only_dolby, all]);
    }
}
