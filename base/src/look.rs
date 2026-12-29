// SPDX-License-Identifier: GPL-2.0-or-later
//! How the picture looks: the picture settings, and the picture modes with their usual
//! values.
//!
//! What a person can choose, and the words for it, is in `settings`. `steps` turns a look
//! into what the two picture chips have to hear, and `tuner` does the part of that for
//! somebody who tunes single colors.
//!
//! The values of a usual picture are shares of the light that the TV has. Those of an HDR
//! picture stand for light itself, and for more than any lamp here gives. So the lamps are
//! all on for it, the picture processor fits it to the panel, and every mode has values of
//! its own for it, see `Mode::hdr_look`.
//!
//! In a dark room a usual picture needs less light. `light` says how bright the room is, and
//! `Looks::of` has the look for that.
//!
//! If nobody has chosen a picture mode, Lumo takes one that fits the purpose of the picture, see
//! `Mode::for_purpose`. The way to that is the same as for HDR: `Looks` has all of them, and the
//! first picture of a signal decides. So nothing changes while somebody watches.
//! A movie from the net keeps the usual mode, see `Looks::for_movies`.
use crate::fit::Fit;
use crate::signal::{Purpose, Signal};
use tuner::Tuner;

pub mod steps;
pub mod tuner;

/// How strong something is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    #[default]
    Off,
    Low,
    Medium,
    High,
}

/// The color of white.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorTemperature {
    Cool,
    Normal,
    /// The bluest one.
    Computer,
}

/// How the brightness between black and white is spread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gamma {
    G18,
    G20,
    G21,
    G22,
    G24,
}

/// Whether the source uses all values between black and white or leaves some out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    /// As the source says.
    Auto,
    Limited,
    Full,
}

/// A picture mode. Each has usual values for everything in a `Look`, and a curve for the
/// backlight that nothing else changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Standard,
    Calibrated,
    CalibratedDark,
    Vivid,
    Game,
    Computer,
}

/// The looks of an input for every kind of a picture. Which one it needs is only known when
/// the picture arrives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Looks {
    pub usual: Look,
    pub hdr: Look,
    /// The same two for each purpose, in the order of `Purpose::ALL`, if Lumo chooses the mode.
    /// Those above are the ones for `Purpose::Any` then. At a device that Lumo knows by its
    /// name, it is another mode here, see `Purpose::from`.
    pub by_purpose: Option<Box<[[Look; 2]; Purpose::ALL.len()]>>,
}

impl Looks {
    /// The same without a choice by the purpose, see `Settings::for_movie`.
    pub fn for_movies(self) -> Self {
        Self {
            by_purpose: None,
            ..self
        }
    }

    /// The look for this picture in a room with this much light, 0 to 100, see `light`.
    pub fn of(&self, signal: Signal, light: u8) -> Look {
        let own = self.by_purpose.as_ref();
        let [usual, hdr] = match own.map(|looks| &looks[signal.purpose() as usize]) {
            Some([usual, hdr]) => [usual, hdr],
            None => [&self.usual, &self.hdr],
        };
        if signal.is_hdr() {
            hdr.clone()
        } else {
            usual.in_light(light)
        }
    }
}

/// All picture settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    /// 0 to 100, like the next four. For an HDR picture it is not the light of the lamps but
    /// how bright the processor makes the picture: 50 shows the light that its values stand
    /// for, as far as the panel can, and 100 about two thirds more.
    pub backlight: u8,
    pub brightness: u8,
    pub contrast: u8,
    pub color: u8,
    pub sharpness: u8,
    /// -32 to 32.
    pub tint: i8,
    /// How much darker the backlight is in a dark room. An HDR picture does not need this, see
    /// `Mode::hdr_look`.
    pub auto_brightness: Level,
    pub color_temperature: ColorTemperature,
    pub gamma: Gamma,
    pub tuner: Tuner,
    /// How much is visible in dark parts.
    pub black_detail: Level,
    /// Whether the zones of the backlight dim one by one.
    pub led_zones: bool,
    /// 0 to 10, with pictures in between.
    pub reduce_judder: u8,
    pub reduce_motion_blur: u8,
    /// Dark pauses for sharper movement.
    pub clear_action: bool,
    pub signal_noise: Level,
    pub block_noise: Level,
    /// Whether to find the pictures of a film in 60 pictures per second.
    pub film_mode: bool,
    pub low_latency: bool,
    pub range: Range,
    pub fit: Fit,
    /// Keep the color of every single pixel, for text from a computer.
    pub full_color: bool,
    pub mode: Mode,
}

impl Mode {
    pub const ALL: [Self; 6] = [
        Self::Standard,
        Self::Calibrated,
        Self::CalibratedDark,
        Self::Vivid,
        Self::Game,
        Self::Computer,
    ];

    /// The one that Lumo chooses for a picture. Films get the colors that they were made with and no
    /// motion that is not in them. For a game the time counts, and for a computer every pixel.
    pub fn for_purpose(purpose: Purpose) -> Self {
        match purpose {
            Purpose::Any => Self::Standard,
            Purpose::Film => Self::Calibrated,
            Purpose::Game => Self::Game,
            Purpose::Computer => Self::Computer,
        }
    }

    /// The usual values of this mode.
    pub fn look(self) -> Look {
        match self {
            Self::Standard => Look::STANDARD,
            Self::Calibrated => Look::CALIBRATED,
            Self::CalibratedDark => Look::CALIBRATED_DARK,
            Self::Vivid => Look::VIVID,
            Self::Game => Look::GAME,
            Self::Computer => Look::COMPUTER,
        }
    }

    /// Its usual values for both kinds of a picture.
    pub fn looks(self) -> Looks {
        Looks {
            usual: self.look(),
            hdr: self.hdr_look(),
            by_purpose: None,
        }
    }

    /// Its usual values for an HDR picture.
    pub fn hdr_look(self) -> Look {
        let look = self.look();
        Look {
            // Such a picture is made for a dark room and is right there as it is. Less would
            // only hide its dark parts.
            backlight: look.backlight.max(50),
            // The processor counts on a panel with this one.
            gamma: Gamma::G22,
            // Neither has an effect while all lamps are on.
            auto_brightness: Level::Off,
            clear_action: false,
            // Only the zones make black with so much light, and here they do not lag behind.
            led_zones: true,
            ..look
        }
    }
}

impl Look {
    /// The same look in a room with this much light, 0 to 100. The backlight that a person has
    /// chosen is the one for a room by day. In the dark, an eye needs less, and each level of
    /// `auto_brightness` takes another quarter away there. With the middle one, a usual picture
    /// is about as bright as one of `Mode::CalibratedDark` then.
    fn in_light(&self, light: u8) -> Self {
        /// In percent.
        const LEVEL: u32 = 25;
        let dark = 100 - u32::from(light.min(100));
        let less = LEVEL * self.auto_brightness as u32 * dark;
        let backlight = u32::from(self.backlight) * (10_000 - less);
        Self {
            backlight: ((backlight + 5_000) / 10_000) as u8,
            ..self.clone()
        }
    }
}

/// The usual values of the modes. For brightness, contrast and color, 50 leaves the
/// picture as the device sends it, and so does 0 for tint. The sharpness that does so is not
/// the same for all modes, see `EVEN_SHARPNESS`.
impl Look {
    /// The sharpness that neither blurs an edge nor draws a line beside it, in a mode where
    /// two neighbors share one color. A camera measured the light of upright stripes one pixel
    /// wide in `CALIBRATED_DARK`, at 1080p and 120 Hz and without dimmed zones: 0 takes a tenth
    /// of it away, 5 leaves it within 4 percent, and 10 adds a quarter. `GAME` takes the same
    /// value without a measurement, and nothing was measured with UHD.
    pub const EVEN_SHARPNESS: u8 = 5;

    /// The same for `COMPUTER`, where every pixel keeps its color: 0 takes a tenth of the light
    /// away there too, 14 leaves it within 1 percent, and 20 adds a twelfth.
    pub const EVEN_SHARPNESS_OF_COMPUTER: u8 = 14;

    /// Everyday television in a living room, by day and in the evening.
    pub const STANDARD: Self = Self {
        backlight: 70,
        brightness: 50,
        contrast: 50,
        // Light in the room makes colors look paler.
        color: 55,
        // Most programs have fewer lines than the screen and look soft on it.
        sharpness: 15,
        tint: 0,
        auto_brightness: Level::Medium,
        color_temperature: ColorTemperature::Normal,
        gamma: Gamma::G22,
        tuner: Tuner::NEUTRAL,
        black_detail: Level::Off,
        led_zones: true,
        reduce_judder: 0,
        reduce_motion_blur: 0,
        clear_action: false,
        // Television and streams save data, which shows as noise and blocks.
        signal_noise: Level::Low,
        block_noise: Level::Low,
        film_mode: true,
        low_latency: false,
        range: Range::Auto,
        fit: Fit::USUAL,
        full_color: false,
        mode: Mode::Standard,
    };

    /// Films as they were made: nothing is added, and the light stays the same.
    pub const CALIBRATED: Self = Self {
        backlight: 60,
        color: 50,
        sharpness: Self::EVEN_SHARPNESS,
        auto_brightness: Level::Off,
        signal_noise: Level::Off,
        block_noise: Level::Off,
        mode: Mode::Calibrated,
        ..Self::STANDARD
    };

    /// The same for a dark room. ITU-R BT.1886 gives 2.4 for one, and less light is enough.
    pub const CALIBRATED_DARK: Self = Self {
        backlight: 30,
        gamma: Gamma::G24,
        mode: Mode::CalibratedDark,
        ..Self::CALIBRATED
    };

    /// Against bright daylight: all the light there is, strong colors, a bluer white that
    /// looks brighter, and smooth movement.
    pub const VIVID: Self = Self {
        backlight: 100,
        contrast: 55,
        color: 65,
        sharpness: 25,
        auto_brightness: Level::Off,
        color_temperature: ColorTemperature::Cool,
        gamma: Gamma::G20,
        reduce_judder: 4,
        reduce_motion_blur: 4,
        mode: Mode::Vivid,
        ..Self::STANDARD
    };

    /// A picture that answers at once. Everything that needs time is off. The zones of the
    /// backlight are too, since they lag behind fast movement.
    pub const GAME: Self = Self {
        backlight: 70,
        led_zones: false,
        film_mode: false,
        low_latency: true,
        mode: Mode::Game,
        ..Self::CALIBRATED
    };

    /// Text and windows, seen from close by: every pixel keeps its color, and less light
    /// is enough. Dimmed zones would show as clouds around a white window.
    pub const COMPUTER: Self = Self {
        backlight: 40,
        sharpness: Self::EVEN_SHARPNESS_OF_COMPUTER,
        full_color: true,
        mode: Mode::Computer,
        ..Self::GAME
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::Hdr;

    #[test]
    fn a_calibrated_mode_adds_nothing() {
        for look in [Look::CALIBRATED, Look::CALIBRATED_DARK] {
            assert_eq!([look.brightness, look.contrast, look.color], [50; 3]);
            assert_eq!((look.tint, look.sharpness), (0, Look::EVEN_SHARPNESS));
            assert_eq!(look.color_temperature, ColorTemperature::Normal);
            assert_eq!(look.tuner, Tuner::NEUTRAL);
            let off = [
                look.black_detail,
                look.signal_noise,
                look.block_noise,
                look.auto_brightness,
            ];
            assert_eq!(off, [Level::Off; 4]);
            assert_eq!([look.reduce_judder, look.reduce_motion_blur], [0; 2]);
        }
    }

    #[test]
    fn a_fast_mode_has_nothing_that_needs_time() {
        let mut fast = Mode::ALL.to_vec();
        fast.retain(|mode| mode.look().low_latency);
        assert_eq!(fast, [Mode::Game, Mode::Computer]);
        for look in fast.into_iter().map(Mode::look) {
            assert_eq!([look.signal_noise, look.block_noise], [Level::Off; 2]);
            assert_eq!([look.reduce_judder, look.reduce_motion_blur], [0; 2]);
            assert!(!look.film_mode && !look.led_zones);
        }
    }

    #[test]
    fn an_hdr_picture_is_never_darker_than_its_own_light() {
        let light = |look: fn(Mode) -> Look| Mode::ALL.map(|mode| look(mode).backlight);
        assert_eq!(light(Mode::look), [70, 60, 30, 100, 70, 40]);
        assert_eq!(light(Mode::hdr_look), [70, 60, 50, 100, 70, 50]);
        for (usual, hdr) in Mode::ALL.map(|mode| (mode.look(), mode.hdr_look())) {
            assert!(hdr.led_zones && !hdr.clear_action);
            assert_eq!((hdr.gamma, hdr.auto_brightness), (Gamma::G22, Level::Off));
            // Whoever knows a mode finds everything else as before.
            let other = Look {
                backlight: usual.backlight,
                gamma: usual.gamma,
                auto_brightness: usual.auto_brightness,
                clear_action: usual.clear_action,
                led_zones: usual.led_zones,
                ..hdr
            };
            assert_eq!(other, usual);
        }
    }

    #[test]
    fn the_kind_of_the_picture_chooses_the_look() {
        let looks = Mode::Game.looks();
        let kind = |hdr| Signal {
            width: 3840,
            height: 2160,
            interlaced: false,
            rate: 60,
            hdr,
        };
        assert_eq!(looks.of(kind(None), 100), looks.usual);
        for hdr in [Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision] {
            assert_eq!(looks.of(kind(Some(hdr)), 100), looks.hdr);
            // Such a picture is made for a dark room.
            assert_eq!(looks.of(kind(Some(hdr)), 0), looks.hdr);
        }
        assert_eq!(looks.of(kind(None), 0), looks.usual.in_light(0));
    }

    #[test]
    fn a_dark_room_takes_a_part_of_the_backlight() {
        let lamps = |auto_brightness, backlight, light| {
            let look = Look {
                auto_brightness,
                backlight,
                ..Look::STANDARD
            };
            let there = look.in_light(light);
            let same = Look {
                backlight,
                ..there.clone()
            };
            assert_eq!(same, look, "nothing else changes");
            there.backlight
        };
        for (level, dark, evening) in [
            (Level::Off, 100, 100),
            (Level::Low, 75, 88),
            (Level::Medium, 50, 75),
            (Level::High, 25, 63),
        ] {
            assert_eq!(lamps(level, 100, 0), dark);
            assert_eq!(lamps(level, 100, 50), evening);
            // By day it is what the person has chosen.
            assert_eq!(
                [0, 33, 70, 100].map(|it| lamps(level, it, 100)),
                [0, 33, 70, 100]
            );
        }
        // A person's own choice counts in the dark, too.
        assert_eq!(
            [30, 70, 90].map(|it| lamps(Level::Medium, it, 0)),
            [15, 35, 45]
        );
    }

    #[test]
    fn every_mode_has_its_place() {
        for (place, mode) in Mode::ALL.into_iter().enumerate() {
            assert_eq!((mode as usize, mode.look().mode), (place, mode));
        }
    }
}
