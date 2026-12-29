// SPDX-License-Identifier: GPL-2.0-or-later
//! What the two picture chips have to hear for a look.
//!
//! The converter does most of the work, and it does so for every socket. The picture
//! processor gets neutral values for whatever the converter takes care of. A setting
//! that only the picture processor knows, such as noise reduction, has no effect on
//! HDMI-5, whose picture does not pass through it.
//!
//! The picture processor sees by itself that a picture is HDR and fits its light to the
//! panel. The converter only gets the result, so it has to hear about it for the lamps. A
//! picture in Dolby Vision arrives there just like one in HDR10, see `dolby`.
//!
//! `Look::steps` turns the settings into calls and messages without sending anything.
//! They come in groups with a fixed order, one group for each thing that can change.
//! `Look::changes` leaves out the groups that are the same as before. `Look::modes` is
//! the part that is only for a change. A device can use other values for black and white
//! at any time, and `picture` then sends `Look::black_and_white` again. The size on the
//! screen depends on the picture that arrives too, so `picture` also takes care of `fit`.
//!
//! White comes from the TV itself, see `factory`, and `tuner` puts it into its messages.
use super::{Level, Look, Range};
use crate::chip::Call;
use crate::chips::Step;
use crate::dolby;
use crate::factory::White;
use crate::signal::{Hdr, Signal};

/// Functions of the picture processor. Those with a plane or channel take it first.
mod chip {
    use crate::chip::Call;
    pub const CONTRAST: Call = Call::picture("SetContrast");
    pub const SHARPNESS: Call = Call::picture("SetSharpness");
    pub const COLOR: Call = Call::picture("SetSaturation");
    pub const TINT: Call = Call::picture("SetHue");
    pub const BRIGHTNESS: Call = Call::picture("SetBrightness");
    /// How bright an HDR picture gets, see `Look::backlight`. Nothing else uses it.
    pub const HDR_LIGHT: Call = Call::picture("BLCSetAttrHDR");
    /// Takes a channel, one of the `FEATURE` numbers and a value.
    pub const FEATURE: Call = Call::picture("SetPictureCmd_Ex");
    pub const DYNAMIC_CONTRAST: Call = Call::picture("SetPictureCmd");
    pub const LOW_LATENCY: Call = Call::picture("EnableGameMode");
    pub const MOTION: Call = Call::picture("SetCustomMEMCLevelMode");
    /// Which values a device uses, see `look::Range`.
    pub const RANGE: Call = Call::picture("SetHdmiLevelDetection");
}

/// Messages to the converter.
mod converter {
    pub const MOTION: u16 = 0x0205;
    /// How many pictures per second arrive, see `beat`.
    pub const RATE: u16 = 0x031e;
    /// The number of the kind of an HDR picture, or 0. The zones then follow the picture at
    /// once, and small bright places get more light than all lamps could have.
    pub const HDR: u16 = 0x031f;
    /// The strength of Lumo's layer, see `LAYER_ABOVE_HDR`, in four bytes with the lowest first.
    pub const LAYER: u16 = 0x0622;
    /// Whether the converter keeps the colors of every pixel.
    pub const FULL_COLOR: u16 = 0x0504;
    /// The same as `chip::RANGE`, for HDMI-5.
    pub const RANGE: u16 = 0x052d;
    pub const BACKLIGHT: u16 = 0x0600;
    /// Whether the converter goes by the light in the room. It would leave out `BACKLIGHT`
    /// then, so `light` does this and not the converter.
    pub const OWN_SENSOR: u16 = 0x060d;
    /// Steps of the backlight's control, see `LAMPS`.
    pub const LAMPS: u16 = 0x060f;
    pub const CLEAR_ACTION: u16 = 0x0610;
    pub const CONTRAST: u16 = 0x100a;
    pub const BRIGHTNESS: u16 = 0x100c;
    pub const COLOR: u16 = 0x100e;
    pub const TINT: u16 = 0x1010;
    pub const SHARPNESS: u16 = 0x1012;
    /// Takes one of the `FEATURE` numbers and a value, both with the highest byte first.
    pub const FEATURE: u16 = 0x1020;
    /// See `Tuner::table`.
    pub const COLORS: u16 = 0x1026;
    pub const LOW_LATENCY: u16 = 0x1027;
    /// See `Tuner::curve`.
    pub const CURVE: u16 = 0x1029;
}

/// Numbers of features that both chips know.
mod feature {
    pub const NOISE: u8 = 0x01;
    pub const BLACK: u8 = 0x03;
    /// The firmware calls it white extension: bright parts become brighter still, and less is
    /// visible in them. The first channel has it for both.
    pub const WHITE: u8 = 0x04;
    pub const DYNAMIC_CONTRAST: u8 = 0x07;
    pub const BLOCKS: u8 = 0x14;
    pub const FILM: u8 = 0x16;
}

/// The values of `converter::LAMPS`: hold the lamps still for a change, go on, let the
/// zones dim one by one or not, and the picture mode's own curve.
mod lamps {
    pub const HOLD: u8 = 0x0e;
    pub const GO_ON: u8 = 0x0f;
    pub const MODE: u8 = 0x80;
}

/// The light of all lamps.
const ALL_LAMPS: u8 = 100;

/// How strong Lumo's layer is above an HDR picture, in 2048 parts of its values. All lamps are on
/// then, so its white would have the 330 candela per square meter of the whole panel. The converter
/// halves the values by itself, which leaves 72. This gives white the 203 that ITU-R BT.2408 names
/// for titles and menus: (203 / 330) ^ (1 / 2.2), with the curve of the panel. White titles in an
/// HDR10 film have 170 to 225 here, depending on the backlight.
const LAYER_ABOVE_HDR: u32 = 1642;

/// Values with which the picture processor changes nothing, from the curves in its firmware.
mod neutral {
    use super::Hdr;
    pub const SHARPNESS: u32 = 0;
    pub const COLOR: u32 = 50;
    pub const TINT: u32 = 50;

    /// Contrast and brightness. With 50 for both, the processor would stretch the limited range
    /// to the full one, and the converter does that already. Only a Dolby Vision picture has
    /// curves of its own, with their neutral point there.
    pub fn light(hdr: Option<Hdr>) -> [u32; 2] {
        match hdr {
            Some(Hdr::DolbyVision) => [50, 50],
            _ => [40, 60],
        }
    }
}

impl Look {
    /// What the chips have to hear for a new picture with this look, on a TV with this
    /// `white`.
    pub fn steps(&self, signal: Signal, white: &White) -> Vec<Step> {
        self.groups(signal, white).concat()
    }

    /// What decides how black and white look, for both chips. They only store a new range and
    /// use it from the next contrast and the next brightness on, so it comes first.
    pub fn black_and_white(&self, hdr: Option<Hdr>) -> Vec<Step> {
        let [contrast, brightness] = neutral::light(hdr);
        // The values of a packed picture are no colors, so nobody can choose what they mean.
        let range = match hdr {
            Some(Hdr::DolbyVision) => Range::Auto,
            _ => self.range,
        } as u8;
        let range = vec![
            Step::Call(chip::RANGE, vec![range.into()]),
            Step::Tell(converter::RANGE, vec![range]),
        ];
        let contrast = both(converter::CONTRAST, self.contrast, chip::CONTRAST, contrast);
        let brightness = both(
            converter::BRIGHTNESS,
            self.brightness,
            chip::BRIGHTNESS,
            brightness,
        );
        [range, contrast, brightness].concat()
    }

    /// What they have to hear when until now this look and this picture were `before`.
    pub fn changes(&self, signal: Signal, before: (&Self, Signal), white: &White) -> Vec<Step> {
        let before = before.0.groups(before.1, white);
        let pairs = self.groups(signal, white).into_iter().zip(before);
        let new = pairs.filter(|(now, before)| now != before);
        new.flat_map(|(now, _)| now).collect()
    }

    /// The part that stays when the picture changes. The picture processor needs a quarter of
    /// a second to change its latency, so this is only for a change, or if nobody knows what
    /// was `before`.
    pub fn modes(&self, before: Option<&Self>) -> Vec<Step> {
        let mut steps = Vec::new();
        if before.is_none_or(|before| before.low_latency != self.low_latency) {
            steps.push(Self::processor_latency(self.low_latency));
        }
        if before.is_none_or(|before| before.full_color != self.full_color) {
            let keep = if self.full_color { 1 } else { 9 };
            steps.push(Step::Tell(converter::FULL_COLOR, vec![keep, 0, 0, 0]));
        }
        steps
    }

    /// What the converter has to hear if only the light in the room is another one than for
    /// `before`. It follows at once, without the pause for the lamps that `changes` has.
    pub fn lamps(&self, before: &Self) -> Option<Step> {
        let other = self.backlight != before.backlight;
        other.then(|| Step::Tell(converter::BACKLIGHT, vec![self.backlight]))
    }

    /// The processor alone can use the short path while the decoder needs its memory.
    /// Leave the converter and the person's choice of Game Low Latency alone.
    pub(crate) fn processor_latency(on: bool) -> Step {
        Step::Call(chip::LOW_LATENCY, vec![on.into()])
    }

    /// How strong the noise filter of the picture processor is. It takes a part of every picture from
    /// the ones before: in a still place 61 percent with `Low`.
    pub fn noise_filter(strength: Level) -> Vec<Step> {
        feature(feature::NOISE, strength as u8)
    }

    /// How bright the picture processor makes an HDR picture.
    fn hdr_light(&self, hdr: Option<Hdr>) -> Step {
        let (call, values) = match hdr {
            Some(Hdr::DolbyVision) => dolby::brightness(self.backlight),
            _ => (chip::HDR_LIGHT, vec![self.backlight.into()]),
        };
        Step::Call(call, values)
    }

    fn groups(&self, signal: Signal, white: &White) -> [Vec<Step>; 17] {
        let level = |level: Level| level as u8;
        let (rate, hdr) = (signal.rate, signal.is_hdr());
        // An HDR picture needs all the light, and the pauses take a part of it.
        let clear_action = self.clear_action && !hdr;
        [
            vec![Step::Tell(converter::RATE, vec![beat(rate)])],
            self.black_and_white(signal.hdr),
            both(
                converter::SHARPNESS,
                self.sharpness,
                chip::SHARPNESS,
                neutral::SHARPNESS,
            ),
            both(converter::COLOR, self.color, chip::COLOR, neutral::COLOR),
            both(
                converter::TINT,
                self.tint.saturating_add(50).max(0) as u8,
                chip::TINT,
                neutral::TINT,
            ),
            above(signal.hdr),
            vec![
                Step::Tell(converter::LAMPS, vec![lamps::HOLD]),
                self.hdr_light(signal.hdr),
                Step::Tell(
                    converter::BACKLIGHT,
                    vec![if hdr { ALL_LAMPS } else { self.backlight }],
                ),
                Step::Tell(converter::OWN_SENSOR, vec![0]),
                Step::Tell(converter::CLEAR_ACTION, vec![clear_action.into()]),
                Step::Tell(converter::LAMPS, vec![lamps::GO_ON]),
                Step::Tell(converter::LAMPS, vec![self.led_zones.into()]),
                Step::Tell(converter::LAMPS, vec![lamps::MODE | self.mode as u8]),
            ],
            feature(feature::BLACK, level(self.black_detail)),
            vec![Step::Call(chip::FEATURE, vec![0, feature::WHITE.into(), 0])],
            {
                let number = feature::DYNAMIC_CONTRAST;
                vec![
                    Step::Call(chip::DYNAMIC_CONTRAST, vec![number.into(), 0]),
                    converter_feature(number, share(self.black_detail)),
                ]
            },
            feature(feature::BLOCKS, level(self.block_noise))
                .into_iter()
                .chain([converter_feature(feature::BLOCKS, level(self.block_noise))])
                .collect(),
            Self::noise_filter(self.signal_noise),
            {
                // No film hides in more than 60 pictures per second.
                let on = self.film_mode && rate <= 60;
                let chip = vec![0, feature::FILM.into(), on.into()];
                vec![
                    Step::Call(chip::FEATURE, chip),
                    converter_feature(feature::FILM, on.into()),
                ]
            },
            vec![Step::Tell(
                converter::LOW_LATENCY,
                vec![self.low_latency.into()],
            )],
            {
                let (judder, blur) = (self.reduce_judder, self.reduce_motion_blur);
                vec![
                    Step::Call(chip::MOTION, vec![4, judder.into(), blur.into()]),
                    Step::Tell(converter::MOTION, vec![4, judder, blur]),
                ]
            },
            vec![Step::Tell(
                converter::COLORS,
                self.tuner
                    .table(self.mode, hdr, white.strengths(self.color_temperature)),
            )],
            vec![Step::Tell(
                converter::CURVE,
                self.tuner.curve(self.color_temperature, self.gamma),
            )],
        ]
    }
}

/// The rate as the converter hears it. Its lamps blink 100 times per second for 25 and 50
/// pictures and 120 times for all other rates, because the panel doubles or repeats them to
/// one of these. With 100 pictures the panel needs the first, so they count as 50.
fn beat(rate: u16) -> u8 {
    if rate == 100 { 50 } else { rate.min(255) as u8 }
}

/// How much of its dynamic contrast the converter uses. It works out a correction for each
/// picture that makes the dark parts of a dark one brighter, and takes this many tenths of it:
/// one third, two thirds or all. It knows no step beyond ten. Without the 0 it would take a
/// share of its own after each start.
fn share(level: Level) -> u8 {
    match level {
        Level::Off => 0,
        Level::Low => 3,
        Level::Medium => 7,
        Level::High => 10,
    }
}

/// The kind of the picture, and how strong Lumo's layer is above it. The converter goes back to a
/// strength of its own whenever it hears the kind, so the two belong together. That is half for an
/// HDR picture and all for any other.
fn above(hdr: Option<Hdr>) -> Vec<Step> {
    let kind = Step::Tell(converter::HDR, vec![hdr.map_or(0, |hdr| hdr as u8)]);
    let layer = || Step::Tell(converter::LAYER, LAYER_ABOVE_HDR.to_le_bytes().to_vec());
    [kind].into_iter().chain(hdr.map(|_| layer())).collect()
}

/// A value for the converter, and the neutral one for both channels of the processor.
fn both(message: u16, value: u8, call: Call, neutral: u32) -> Vec<Step> {
    vec![
        Step::Tell(message, vec![0, value, 0]),
        Step::Call(call, vec![0, neutral]),
        Step::Call(call, vec![1, neutral]),
    ]
}

/// A feature of the picture processor, for both of its channels.
fn feature(number: u8, value: u8) -> Vec<Step> {
    let one = |channel| Step::Call(chip::FEATURE, vec![channel, number.into(), value.into()]);
    vec![one(0), one(1)]
}

fn converter_feature(number: u8, value: u8) -> Step {
    Step::Tell(converter::FEATURE, vec![0, number, 0, 0, 0, value])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::{ColorTemperature, Gamma, Mode};

    fn picture(rate: u16) -> Signal {
        Signal {
            width: 3840,
            height: 2160,
            interlaced: false,
            rate,
            hdr: None,
        }
    }

    /// All data that the converter gets with a message for this picture.
    fn told_for(look: &Look, signal: Signal, message: u16) -> Vec<Vec<u8>> {
        let data = |step| match step {
            Step::Tell(other, data) if other == message => Some(data),
            _ => None,
        };
        let steps = look.steps(signal, &White::NEUTRAL);
        steps.into_iter().filter_map(data).collect()
    }

    fn told(look: &Look, message: u16) -> Vec<Vec<u8>> {
        told_for(look, picture(60), message)
    }

    #[test]
    fn the_processor_changes_neither_black_nor_white() {
        let light = |hdr| {
            let steps = Mode::Vivid.look().black_and_white(hdr);
            let calls = steps.into_iter().filter_map(|step| match step {
                Step::Call(_, values) => Some(values),
                _ => None,
            });
            calls.collect::<Vec<_>>()
        };
        let expected = [vec![0], vec![0, 40], vec![1, 40], vec![0, 60], vec![1, 60]];
        for usual in [None, Some(Hdr::Hdr10), Some(Hdr::Hlg)] {
            assert_eq!(light(usual), expected);
        }
        let expected = [vec![0], vec![0, 50], vec![1, 50], vec![0, 50], vec![1, 50]];
        assert_eq!(light(Some(Hdr::DolbyVision)), expected);
    }

    #[test]
    fn nobody_chooses_the_range_of_a_packed_picture() {
        let look = Look {
            range: Range::Limited,
            ..Look::STANDARD
        };
        for (hdr, range) in [
            (None, 1),
            (Some(Hdr::Hdr10), 1),
            (Some(Hdr::DolbyVision), 0),
        ] {
            let steps = look.black_and_white(hdr);
            let expected = [
                Step::Call(chip::RANGE, vec![range.into()]),
                Step::Tell(converter::RANGE, vec![range]),
            ];
            assert_eq!(steps[..2], expected);
        }
    }

    #[test]
    fn a_picture_that_becomes_hdr_changes_only_the_light_and_the_colors() {
        let (usual, hdr) = (Mode::Standard.look(), Mode::Standard.hdr_look());
        let bright = Signal {
            hdr: Some(Hdr::Hdr10),
            ..picture(60)
        };
        let light = [0x060f, 0x0600, 0x060d, 0x0610, 0x060f, 0x060f, 0x060f];
        for (to, from, kind) in [
            ((&hdr, bright), (&usual, picture(60)), &[0x031f, 0x0622][..]),
            ((&usual, picture(60)), (&hdr, bright), &[0x031f]),
        ] {
            let steps = to.0.changes(to.1, from, &White::NEUTRAL);
            let told = steps.iter().filter_map(|step| match step {
                Step::Tell(message, _) => Some(*message),
                _ => None,
            });
            let expected = [kind, &light, &[converter::COLORS]].concat();
            assert_eq!(told.collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn white_in_the_menu_has_203_candela_above_every_kind_of_hdr() {
        let strength = (203.0_f64 / 330.0).powf(1.0 / 2.2) * 2048.0;
        assert_eq!(LAYER_ABOVE_HDR, strength.round() as u32);
        let look = Mode::Standard.hdr_look();
        let kinds = [Hdr::DolbyVision, Hdr::Hdr10, Hdr::Hlg];
        let signal = |hdr| Signal { hdr, ..picture(24) };
        for (kind, before) in kinds
            .into_iter()
            .zip([Some(Hdr::Hdr10), None, Some(Hdr::Hdr10)])
        {
            let before = (&look, signal(before));
            // Also when one kind follows another, because the converter forgets it then.
            let steps = look.changes(signal(Some(kind)), before, &White::NEUTRAL);
            let expected = [
                Step::Tell(0x031f, vec![kind as u8]),
                Step::Tell(0x0622, vec![0x6a, 0x06, 0, 0]),
            ];
            assert_eq!(steps.windows(2).filter(|two| *two == expected).count(), 1);
        }
        assert_eq!(told(&look, 0x0622), Vec::<Vec<u8>>::new());
    }

    #[test]
    fn an_hdr_picture_gets_all_the_light_and_the_backlight_level_goes_to_the_processor() {
        let look = Look {
            backlight: 60,
            auto_brightness: Level::High,
            clear_action: true,
            ..Mode::Standard.hdr_look()
        };
        let usual = || Step::Call(chip::HDR_LIGHT, vec![60]);
        let dolby = Step::Call(Call::picture("DolbyVisionParam"), vec![0xffff_ffff, 60, 0]);
        for (hdr, number, lamps, pauses, processor) in [
            (None, 0, 60, 1, usual()),
            (Some(Hdr::Hdr10), 2, 100, 0, usual()),
            (Some(Hdr::Hlg), 3, 100, 0, usual()),
            (Some(Hdr::DolbyVision), 1, 100, 0, dolby),
        ] {
            let signal = Signal { hdr, ..picture(24) };
            let told = |message| told_for(&look, signal, message);
            assert_eq!(told(0x031f), [[number]]);
            assert_eq!(told(0x0600), [[lamps]]);
            assert_eq!(
                (told(0x060d), told(0x0610)),
                (vec![vec![0]], vec![vec![pauses]])
            );
            assert!(look.steps(signal, &White::NEUTRAL).contains(&processor));
        }
    }

    #[test]
    fn dolby_vision_and_hdr10_only_differ_at_the_processor() {
        let look = Look {
            backlight: 0,
            ..Mode::Standard.hdr_look()
        };
        let [dolby, hdr10] = [Hdr::DolbyVision, Hdr::Hdr10].map(|hdr| Signal {
            hdr: Some(hdr),
            ..picture(24)
        });
        let changes = |to, from| look.changes(to, (&look, from), &White::NEUTRAL);
        for (to, from, (call, values)) in [
            (dolby, hdr10, ("DolbyVisionParam", vec![u32::MAX, 0, 0])),
            (hdr10, dolby, ("BLCSetAttrHDR", vec![0])),
        ] {
            let light = Step::Call(Call::picture(call), values);
            let steps = changes(to, from);
            assert_eq!(steps.iter().filter(|step| **step == light).count(), 1);
            let told = |signal, number| told_for(&look, signal, number);
            for number in [converter::COLORS, converter::CURVE, converter::BACKLIGHT] {
                assert_eq!(told(to, number), told(from, number));
            }
        }
    }

    #[test]
    fn the_messages_have_the_form_that_the_converter_knows() {
        let look = Look {
            backlight: 90,
            contrast: 56,
            color_temperature: ColorTemperature::Computer,
            gamma: Gamma::G21,
            reduce_judder: 3,
            reduce_motion_blur: 5,
            clear_action: true,
            low_latency: true,
            ..Look::VIVID
        };
        for (message, data) in [
            (0x0600, vec![vec![90]]),
            (0x100a, vec![vec![0, 56, 0]]),
            (0x1029, vec![vec![0, 0, 2, 2, 0, 0, 7]]),
            (0x0205, vec![vec![4, 3, 5]]),
            (0x060f, vec![vec![0x0e], vec![0x0f], vec![1], vec![0x83]]),
            (0x0610, vec![vec![1]]),
            (0x1027, vec![vec![1]]),
        ] {
            assert_eq!(told(&look, message), data, "{message:04x}");
        }
    }

    #[test]
    fn only_the_backlight_says_how_bright_the_room_is() {
        for (auto_brightness, clear_action) in [(Level::High, false), (Level::High, true)] {
            let look = Look {
                auto_brightness,
                clear_action,
                ..Look::STANDARD
            };
            assert_eq!(told(&look, 0x060d), [[0]]);
        }
        let (day, night) = (
            Look::STANDARD,
            Look {
                backlight: 35,
                ..Look::STANDARD
            },
        );
        assert_eq!(night.lamps(&day), Some(Step::Tell(0x0600, vec![35])));
        assert_eq!(night.lamps(&night), None);
    }

    #[test]
    fn a_mode_is_only_set_when_it_changes() {
        let (standard, computer) = (Look::STANDARD, Look::COMPUTER);
        assert_eq!(standard.modes(Some(&Look::VIVID)), []);
        assert_eq!(standard.modes(None).len(), 2);
        let expected = [
            Step::Call(chip::LOW_LATENCY, vec![1]),
            Step::Tell(0x0504, vec![1, 0, 0, 0]),
        ];
        assert_eq!(computer.modes(Some(&standard)), expected);
        assert_eq!(computer.modes(Some(&Look::GAME)), expected[1..]);
    }

    #[test]
    fn a_change_sends_only_what_it_needs() {
        let before = Look::STANDARD;
        let white = &White::NEUTRAL;
        assert_eq!(
            before.changes(picture(60), (&before, picture(60)), white),
            []
        );
        let after = Look {
            color: 75,
            ..before.clone()
        };
        let expected = [
            Step::Tell(0x100e, vec![0, 75, 0]),
            Step::Call(chip::COLOR, vec![0, 50]),
            Step::Call(chip::COLOR, vec![1, 50]),
        ];
        let changes = after.changes(picture(60), (&before, picture(60)), white);
        assert_eq!(changes, expected);
    }

    #[test]
    fn another_range_comes_with_contrast_and_brightness_behind_it() {
        let before = Look::STANDARD;
        let after = Look {
            range: Range::Full,
            ..before.clone()
        };
        let signal = picture(60);
        let changes = after.changes(signal, (&before, signal), &White::NEUTRAL);
        assert_eq!(changes, after.black_and_white(None));
        let place = |wanted: Step| changes.iter().position(|step| *step == wanted).unwrap();
        let processor = place(Step::Call(chip::RANGE, vec![2]));
        for call in [chip::CONTRAST, chip::BRIGHTNESS] {
            let is_later = |step: &Step| matches!(step, Step::Call(other, _) if *other == call);
            assert_eq!(
                changes[processor..].iter().filter(|s| is_later(s)).count(),
                2
            );
        }
        let converter = place(Step::Tell(0x052d, vec![2]));
        assert!(place(Step::Tell(0x100a, vec![0, before.contrast, 0])) > converter);
        assert!(place(Step::Tell(0x100c, vec![0, before.brightness, 0])) > converter);
    }

    #[test]
    fn a_tuned_color_does_not_load_the_curve_again() {
        let mut look = Look::STANDARD;
        let messages = |look: &Look| {
            let before = (&Look::STANDARD, picture(60));
            let steps = look.changes(picture(60), before, &White::NEUTRAL);
            let number = |step| match step {
                Step::Tell(message, _) => message,
                Step::Call(..) => 0,
            };
            steps.into_iter().map(number).collect::<Vec<_>>()
        };
        look.tuner.gain[1] = 3;
        assert_eq!(messages(&look), [0x1026]);
        look.tuner = Look::STANDARD.tuner;
        look.tuner.points[4][2] = 3;
        assert_eq!(messages(&look), [0x1029]);
        look.color_temperature = ColorTemperature::Cool;
        assert_eq!(
            messages(&look),
            [0x1029],
            "every white is the same without a factory"
        );
    }

    #[test]
    fn the_lamps_know_the_rate_of_every_picture() {
        let look = Look::STANDARD;
        let steps = |rate| look.steps(picture(rate), &White::NEUTRAL);
        for (rate, heard) in [(24, 24), (50, 50), (60, 60), (100, 50), (120, 120)] {
            assert!(steps(rate).contains(&Step::Tell(0x031e, vec![heard])));
        }
        let mut other = look.clone();
        other.contrast += 1;
        let changes = other.changes(picture(60), (&look, picture(60)), &White::NEUTRAL);
        assert!(!changes.contains(&Step::Tell(0x031e, vec![60])));
    }

    #[test]
    fn a_fast_picture_is_no_film() {
        let film = |rate| {
            let wanted = |step: &Step| matches!(step, Step::Tell(0x1020, data) if data[1] == 0x16);
            let steps = Look::STANDARD.steps(picture(rate), &White::NEUTRAL);
            steps.into_iter().find(wanted)
        };
        let expected = |value| Some(Step::Tell(0x1020, vec![0, 0x16, 0, 0, 0, value]));
        assert_eq!(film(24), expected(1));
        assert_eq!(film(60), expected(1));
        assert_eq!(film(120), expected(0));
    }

    #[test]
    fn black_detail_uses_even_shares_and_says_that_it_is_off() {
        let levels = [Level::Off, Level::Low, Level::Medium, Level::High];
        for (black_detail, tenths) in levels.into_iter().zip([0, 3, 7, 10]) {
            let look = Look {
                black_detail,
                ..Look::STANDARD
            };
            let steps = look.steps(picture(60), &White::NEUTRAL);
            assert!(steps.contains(&Step::Tell(0x1020, vec![0, 0x07, 0, 0, 0, tenths])));
        }
    }

    #[test]
    fn tint_moves_around_its_middle() {
        for (tint, sent) in [(-32, 0x12), (-16, 0x22), (0, 0x32), (16, 0x42), (32, 0x52)] {
            let look = Look {
                tint,
                ..Look::STANDARD
            };
            assert_eq!(told(&look, 0x1010), [[0, sent, 0]]);
        }
    }
}
