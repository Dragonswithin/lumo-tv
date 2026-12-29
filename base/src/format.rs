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
    /// The form in which a sound bar or the optical socket gets it.
    pub leaves: Format,
}

impl Heard {
    /// Whether nobody plays it: the TV has no decoder for it, and no device gets it.
    pub fn is_lost(self) -> bool {
        !self.leaves.is_compressed() && !self.format.is_played()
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

/// Whether a device that plays Dolby Digital but not Plus gets Plus in the older form. Without
/// that, it gets stereo.
///
/// The TV's decoder makes the older form, and nobody has heard that on a real TV yet. So this stays off
/// until somebody has.
const CONVERTS_PLUS: bool = false;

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
    /// the rate, so it only goes to a sound bar that has said that it can play it. The others get
    /// stereo, or Dolby Digital with `CONVERTS_PLUS`.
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

    /// The format for the selected output. A receiver that cannot play
    /// Plus gets stereo while `CONVERTS_PLUS` is off.
    pub fn sent(self, known: Option<Formats>, format: Format) -> Format {
        let played = self.untouched(known);
        match format {
            format if played.has(format) => format,
            Format::DolbyDigitalPlus if CONVERTS_PLUS && played.has(Format::DolbyDigital) => {
                Format::DolbyDigital
            }
            _ => Format::Stereo,
        }
    }

    /// The same for sound of the Cast player. Plus can only leave straight from a socket, so of the
    /// player's own the device gets Dolby Digital at best.
    pub fn sent_from_inside(self, known: Option<Formats>, format: Format) -> Format {
        let dolby = Formats::from_iter([Format::DolbyDigital]);
        self.sent(known.map(|known| known & dolby), format)
    }

    /// The choice that leaves this format out, for a device that turned out not to play it.
    pub fn without(self, format: Format) -> Self {
        match (self, format) {
            // `DolbyDigital` leaves out nothing else.
            (Self::Bitstream, Format::Dts) => Self::DolbyDigital,
            _ => Self::Pcm,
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
    fn plus_leaves_in_the_older_form_only_for_a_device_that_does_not_play_it() {
        let [dolby, plus, dts] = Format::COMPRESSED;
        let bar = |formats: &[Format]| Some(Formats::from_iter(formats.iter().copied()));
        let older = if CONVERTS_PLUS { dolby } else { Format::Stereo };
        for (mode, known, sent) in [
            (Digital::Pcm, None, Format::Stereo),
            (Digital::Auto, None, Format::Stereo),
            (Digital::DolbyDigital, None, older),
            (Digital::Bitstream, None, older),
            (Digital::Auto, bar(&[dolby]), older),
            (Digital::Auto, bar(&[dolby, plus]), plus),
            (Digital::DolbyDigital, bar(&[dolby, plus]), older),
            (Digital::Bitstream, bar(&[dts]), Format::Stereo),
            (Digital::Pcm, bar(&[dolby, plus]), Format::Stereo),
        ] {
            assert_eq!(mode.sent(known, plus), sent, "{mode:?}, {known:?}");
        }
        // Nothing else changes its form, except into stereo.
        assert_eq!(Digital::DolbyDigital.sent(None, dts), Format::Stereo);
        assert_eq!(Digital::Bitstream.sent(None, dts), dts);
        assert_eq!(
            Digital::Bitstream.sent(None, Format::Stereo),
            Format::Stereo
        );
    }

    #[test]
    fn the_player_never_sends_what_can_only_leave_from_a_socket() {
        let [dolby, plus, dts] = Format::COMPRESSED;
        let bars = [
            &[][..],
            &[dolby],
            &[plus],
            &[dolby, plus],
            &[dolby, plus, dts],
        ];
        let bars = bars.map(|formats| Some(Formats::from_iter(formats.iter().copied())));
        for known in bars.into_iter().chain([None]) {
            for mode in [Digital::Auto, Digital::DolbyDigital, Digital::Bitstream] {
                let film = mode.sent_from_inside(known, dolby);
                assert_eq!(film, mode.sent(known, dolby));
                assert!(matches!(film, Format::Stereo | Format::DolbyDigital));
                let older = if CONVERTS_PLUS { film } else { Format::Stereo };
                let sent = mode.sent_from_inside(known, plus);
                assert_eq!(sent, older, "{mode:?}, {known:?}");
            }
            assert_eq!(Digital::Pcm.sent_from_inside(known, plus), Format::Stereo);
        }
    }

    #[test]
    fn a_format_that_a_device_does_not_play_goes_away_for_good() {
        for mode in [Digital::DolbyDigital, Digital::Bitstream] {
            for format in Format::COMPRESSED {
                let left = mode.without(format).untouched(None);
                assert!(!left.has(format), "{mode:?}, {format}");
            }
        }
        // Dolby Digital may still be right then.
        let left = Digital::Bitstream.without(Format::Dts);
        assert_eq!(left, Digital::DolbyDigital);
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
