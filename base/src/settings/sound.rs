// SPDX-License-Identifier: GPL-2.0-or-later
//! The settings of the sound, and `CEC`, which a sound bar at HDMI-1 needs. What they do
//! in the chips is in `tone`, and what they mean for a sound bar is in `sound_bar`. `player`
//! has what `CEC` does for all other devices.
//!
//! An audio mode is a set of values for the five bands. The usual ones never change:
//! once somebody moves a band, all five go into the mode `CUSTOM`, which keeps them, and
//! that mode is chosen. The TV's network interface shows it the same way.
//!
//! `obstacle` says which settings have no effect at the moment.
use super::general::{MUTE, VOLUME};
use super::picture::{Number, in_order};
use super::{Kind, Scope, Setting, Settings, Usual};
use crate::controller::Talk;
use crate::format::{Digital, Format, Formats};
use crate::input::Input;
use crate::tone::{Analog, Bands, MODES, Speakers, Tone};

in_order!(Speakers: Auto On Off);
in_order!(Digital: Auto Pcm DolbyDigital Bitstream);
in_order!(Analog: Fixed Variable);

/// The way between a setting and the field of a `Tone` with this name.
macro_rules! part {
    ($field:ident) => {
        Usual::Tone(
            |tone| tone.$field.number(),
            |tone, value| tone.$field = Number::of(value),
        )
    };
}

/// The same for the band at this place.
macro_rules! band {
    ($place:literal) => {
        Usual::Tone(
            |tone| tone.bands[$place].number(),
            |tone, value| tone.bands[$place] = Number::of(value),
        )
    };
}

const DECIBELS: Kind = Kind::Level(-12, 12);
/// The mode with the bands that somebody has set. The words before it are in the order of
/// `tone::MODES`.
const CUSTOM: &str = "Custom";
/// The line with what the last sound bar could play.
const LAST_SOUND_BAR: &str = "sound_bar_plays";
/// The line with what somebody has heard from a device that cannot say what it plays.
const HEARD: &str = "digital_audio_out_heard";

pub static SPEAKERS: Setting = Setting {
    path: "audio/tv_speakers",
    title: "Speakers",
    help: "Auto leaves the sound to a sound bar at HDMI-1 while that plays it. On never does \
           that, and Off is for other speakers.",
    kind: Kind::Choice(&["Auto", "On", "Off"]),
    scope: Scope::Tv,
    usual: part!(speakers),
};

pub static SURROUND_SOUND: Setting = Setting {
    path: "audio/surround_sound",
    title: "Surround Sound",
    help: "Makes stereo wider than the TV is. Speech stays in the middle.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: part!(surround),
};

pub static VOLUME_LEVELING: Setting = Setting {
    path: "audio/volume_leveling",
    title: "Volume Leveling",
    help: "Makes quiet programs louder and loud ones quieter, so that the volume can stay \
           where it is.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: part!(leveling),
};

pub static BALANCE: Setting = Setting {
    path: "audio/balance",
    title: "Balance",
    help: "Where the sound comes from. Numbers below 0 move it to the left.",
    kind: Kind::Level(-50, 50),
    scope: Scope::Tv,
    usual: part!(balance),
};

pub static LIP_SYNC: Setting = Setting {
    path: "audio/lip_sync",
    title: "Lip Sync",
    help: "Holds the sound back when it comes before the picture, by 40 milliseconds for \
           each step.",
    kind: Kind::Level(0, 5),
    scope: Scope::Tv,
    usual: part!(lip_sync),
};

pub static DIGITAL_AUDIO_OUT: Setting = Setting {
    path: "audio/digital_audio_out",
    title: "Digital Audio Out",
    help: "Auto fits every device. Dolby D and Bitstream send surround sound to one that can \
           play it. The TV's own speakers stay silent with DTS.",
    kind: Kind::Choice(&["Auto", "PCM", "Dolby D", "Bitstream"]),
    scope: Scope::Tv,
    usual: part!(digital),
};

pub static ANALOG_AUDIO_OUT: Setting = Setting {
    path: "audio/analog_audio_out",
    title: "Analog Audio Out",
    help: "How loud the analog sound socket is. Fixed is for a device with a volume of its \
           own, and Variable follows the volume of the TV.",
    kind: Kind::Choice(&["Fixed", "Variable"]),
    scope: Scope::Tv,
    usual: part!(analog),
};

pub static AUDIO_MODE: Setting = Setting {
    path: "audio/equalizer/audio_mode",
    title: "Audio Mode",
    help: "A set of values for the five bands. Once you change one of them, all five stay \
           in Custom.",
    kind: Kind::Choice(&["Flat", "Dynamic", "Center", "Bass Boost", "Bright", CUSTOM]),
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

pub static BAND_100_HZ: Setting = Setting {
    path: "audio/equalizer/100_hz",
    title: "100 Hz",
    help: "The deepest sounds, like drums and engines.",
    kind: DECIBELS,
    scope: Scope::AudioMode,
    usual: band!(0),
};

pub static BAND_300_HZ: Setting = Setting {
    path: "audio/equalizer/300_hz",
    title: "300 Hz",
    help: "The fullness of voices and instruments.",
    kind: DECIBELS,
    scope: Scope::AudioMode,
    usual: band!(1),
};

pub static BAND_1K_HZ: Setting = Setting {
    path: "audio/equalizer/1k_hz",
    title: "1 kHz",
    help: "The middle, where most of speech is.",
    kind: DECIBELS,
    scope: Scope::AudioMode,
    usual: band!(2),
};

pub static BAND_3K_HZ: Setting = Setting {
    path: "audio/equalizer/3k_hz",
    title: "3 kHz",
    help: "How clear speech is.",
    kind: DECIBELS,
    scope: Scope::AudioMode,
    usual: band!(3),
};

pub static BAND_10K_HZ: Setting = Setting {
    path: "audio/equalizer/10k_hz",
    title: "10 kHz",
    help: "The highest sounds, like cymbals and hiss.",
    kind: DECIBELS,
    scope: Scope::AudioMode,
    usual: band!(4),
};

/// The words are those of the TV's network interface. With `ARC Only` the TV talks to a sound
/// bar and to no other device.
pub static CEC: Setting = Setting {
    path: "system/cec/cec_function",
    title: "CEC",
    help: "Lets a sound bar at HDMI-1 play the sound. With Enabled, devices also take keys \
           such as Play and switch the TV on and off.",
    kind: Kind::Choice(&["Disabled", "ARC Only", "Enabled"]),
    scope: Scope::Tv,
    usual: Usual::Value(2),
};

pub static ALL: [&Setting; 14] = [
    &SPEAKERS,
    &SURROUND_SOUND,
    &VOLUME_LEVELING,
    &BALANCE,
    &LIP_SYNC,
    &DIGITAL_AUDIO_OUT,
    &ANALOG_AUDIO_OUT,
    &AUDIO_MODE,
    &BAND_100_HZ,
    &BAND_300_HZ,
    &BAND_1K_HZ,
    &BAND_3K_HZ,
    &BAND_10K_HZ,
    &CEC,
];

/// The bands in the order of `Tone::bands`.
pub static BANDS: [&Setting; 5] = [
    &BAND_100_HZ,
    &BAND_300_HZ,
    &BAND_1K_HZ,
    &BAND_3K_HZ,
    &BAND_10K_HZ,
];

/// Why a sound setting has no effect at the moment. `sound_bar` says whether one plays.
pub fn obstacle(setting: &Setting, settings: &Settings, sound_bar: bool) -> Option<&'static str> {
    let is_effect = [&SURROUND_SOUND, &VOLUME_LEVELING, &AUDIO_MODE].contains(&setting)
        || BANDS.contains(&setting);
    let is_level = [&VOLUME, &MUTE].contains(&setting);
    if !is_effect && !is_level && *setting != BALANCE {
        // Everybody asks for all settings, and the tone takes longer than the rest of an answer.
        return None;
    }
    let tone = settings.tone();
    let off = tone.speakers == Speakers::Off;
    let silent = off || sound_bar;
    if silent && is_effect {
        Some(match off {
            true => "The speakers of the TV are off, and the sockets get the sound unchanged.",
            false => "The sound bar plays the sound. It gets it unchanged.",
        })
    } else if silent && *setting == BALANCE && tone.analog == Analog::Fixed {
        Some(match off {
            true => "The speakers of the TV are off, and the analog socket is fixed.",
            false => "The sound bar plays the sound, and the analog socket is fixed.",
        })
    } else if off && !sound_bar && is_level && tone.analog == Analog::Fixed {
        Some("The speakers of the TV are off, and the sockets are always equally loud.")
    } else {
        None
    }
}

impl Settings {
    /// Who may talk to the TV over HDMI, and whether a sound bar may play its sound. This is
    /// for `SoundBar::set`.
    pub fn sound_bar(&self) -> (Talk, bool) {
        let who = [Talk::Nobody, Talk::SoundBar, Talk::Everybody];
        let talk = who[self.value(&CEC, Input::ALL[0]) as usize];
        (talk, self.tone().speakers != Speakers::On)
    }

    /// Remember what a sound bar can play. If the sockets promise something else, all devices
    /// start again, so that must not change whenever the sound bar goes on or off.
    pub fn remember_sound_bar(&mut self, formats: Formats) {
        self.lines
            .insert(LAST_SOUND_BAR.into(), formats.to_string());
    }

    /// The compressed sound that the HDMI sockets promise, see `edid`.
    pub fn promised_sound(&self) -> Formats {
        self.tone().digital.promised(self.formats(LAST_SOUND_BAR))
    }

    /// Remember that somebody has heard this format from a device that cannot say what it plays.
    pub fn remember_heard(&mut self, format: Format) {
        let heard = self.formats(HEARD);
        let all = Format::COMPRESSED.into_iter();
        let all: Formats = all
            .filter(|known| heard.has(*known) || *known == format)
            .collect();
        self.lines.insert(HEARD.into(), all.to_string());
    }

    pub fn was_heard(&self, format: Format) -> bool {
        !format.is_compressed() || self.formats(HEARD).has(format)
    }

    /// The device can be another one now.
    pub(crate) fn forget_heard(&mut self) {
        self.lines.remove(HEARD);
    }

    /// The value of `DIGITAL_AUDIO_OUT` that leaves this format out.
    pub(crate) fn digital_without(&self, format: Format) -> i16 {
        self.tone().digital.without(format).number()
    }

    /// The compressed formats in this line.
    fn formats(&self, line: &str) -> Formats {
        let names = self.lines.get(line).map_or("", String::as_str);
        let named = |format: &Format| names.split(", ").any(|name| name == format.to_string());
        Format::COMPRESSED.into_iter().filter(named).collect()
    }

    /// How the sound has to be.
    pub fn tone(&self) -> Tone {
        let mut tone = Tone::STANDARD;
        for setting in ALL {
            if let Usual::Tone(_, set) = setting.usual {
                // None of them depends on the input.
                set(&mut tone, self.value(setting, Input::ALL[0]));
            }
        }
        tone
    }

    /// The first part of the lines for the bands of the present mode. Only `CUSTOM` has
    /// any.
    pub(super) fn audio_folder(&self) -> String {
        let input = Input::ALL[0];
        self.word(&AUDIO_MODE, input, self.value(&AUDIO_MODE, input))
    }

    /// The values that everything about the sound has, if nobody has changed it.
    pub(super) fn usual_tone(&self) -> Tone {
        Tone {
            bands: self.usual_bands().copied().unwrap_or(MODES[0]),
            ..Tone::STANDARD
        }
    }

    /// Move the bands of a usual mode into `CUSTOM` and choose it, so that one of them can
    /// change.
    pub(super) fn leave_usual_audio_mode(&mut self) {
        let Some(bands) = self.usual_bands() else {
            return;
        };
        self.lines.insert(AUDIO_MODE.name().into(), CUSTOM.into());
        for (setting, band) in BANDS.iter().zip(bands) {
            self.set(setting, Input::ALL[0], band.number());
        }
    }

    /// The bands of the present mode, or `None` if it is `CUSTOM`.
    fn usual_bands(&self) -> Option<&'static Bands> {
        MODES.get(self.value(&AUDIO_MODE, Input::ALL[0]) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_volume_has_an_effect_as_long_as_something_follows_it() {
        let volume = |lines: &str, sound_bar: bool| {
            let settings = Settings::read(lines);
            let obstacles = [&VOLUME, &MUTE].map(|s| obstacle(s, &settings, sound_bar));
            assert_eq!(obstacles[0], obstacles[1]);
            obstacles[0].is_none()
        };
        let off = format!("{} = Off\n", SPEAKERS.name());
        let variable = format!("{off}{} = Variable\n", ANALOG_AUDIO_OUT.name());
        assert!(volume("", false) && volume("", true));
        assert!(!volume(&off, false));
        assert!(volume(&off, true), "the sound bar follows it");
        assert!(volume(&variable, false), "the analog socket follows it");
    }
}
