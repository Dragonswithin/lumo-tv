// SPDX-License-Identifier: GPL-2.0-or-later
//! How the sound has to be: all settings of a person for it, as one value.
//!
//! `Tone` knows what each setting means for the chips, but it never talks to them. `sound`
//! does that and sends only what a change needs. There are three places for it:
//!
//! - The effects are a part of the chain in the main processor and only reach the
//!   speakers: the equalizer, the leveling, the wider stereo and a limiter. They have about
//!   460 settings, each with a number and a value that it has after the start of the TV.
//!   Lumo sets only those whose value does not fit.
//! - The audio processor takes orders for each output: how loud, how late, and which side.
//!   It forgets them with every new connection.
//! - The `amplifier` makes the speakers quieter than its full swing. What is louder than
//!   that comes from the limiter of the effects, which keeps it whole.
//!
//! The speakers get the sound with all settings. The devices at the optical and the analog
//! socket get it without them, because they have effects of their own. `Digital` says which
//! compressed sound a digital device gets as it arrived. The rest reaches it as stereo.
use crate::edid::SURROUND;
use crate::format::{Digital, Format};
use crate::wiring::{Way, Ways};

/// Whether the speakers of the TV play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speakers {
    /// They do unless a sound bar has taken over, see `Sound::sound_bar`.
    Auto,
    On,
    Off,
}

/// How loud the analog socket is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Analog {
    /// Always the full level, for a device with a volume of its own.
    Fixed,
    /// As loud as the speakers, with their balance and mute.
    Variable,
}

/// The gain at 100 Hz, 300 Hz, 1 kHz, 3 kHz and 10 kHz in decibels, -12 to 12.
pub type Bands = [i8; 5];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tone {
    pub speakers: Speakers,
    /// Makes stereo wider. What both sides have in common, like speech, stays as it is.
    pub surround: bool,
    /// Makes loud and quiet programs equally loud.
    pub leveling: bool,
    /// -50 to 50. Below 0 the right side gets quieter, above 0 the left one.
    pub balance: i8,
    /// 0 to 5, the steps by which the sound comes later.
    pub lip_sync: u8,
    pub digital: Digital,
    pub analog: Analog,
    pub bands: Bands,
}

/// The bands of the audio modes: Flat, Dynamic, Center, Bass Boost and Bright.
pub const MODES: [Bands; 5] = [
    [0; 5],
    // The quieter a film plays, the less the ear hears of its lower and upper end. At home
    // it plays about 25 dB below the 85 dB of a cinema, and this is what gets lost by the
    // curves of equal loudness (ISO 226).
    [8, 3, 0, -1, 2],
    // Speech. Most of what makes words clear is around 3 kHz, the vowels are around 1 kHz,
    // and 300 Hz keeps a voice warm. Nothing is spoken at 100 Hz, but noise there covers a
    // voice, and at 10 kHz is little more than hiss.
    [-6, 0, 3, 6, -3],
    // 10 dB more sound twice as loud. That is what the outer band gets, with a straight
    // slope to the middle.
    [10, 5, 0, 0, 0],
    [0, 0, 0, 5, 10],
];

/// A setting of the effects: its number and a value.
pub type Effect = (u32, u32);

/// Numbers of the settings of the effects. What the ones without a setting of Lumo's do is
/// only known from their names.
mod effect {
    /// How the sound arrives. 4 is stereo that the wider sound can use as it is.
    pub const FORM: u32 = 0x1001_6401;
    pub const LEVELING: u32 = 0x1001_640f;
    /// The loudness that the leveling aims at, see `loudness`.
    pub const LOUDNESS: u32 = 0x1001_6412;
    /// Lifts speech out of the rest.
    pub const SPEECH: u32 = 0x1001_642e;
    /// A volume with a balance and a mute.
    pub const VOLUME: u32 = 0x1001_6441;
    /// 0 only holds the loudest sound back. The others change every sound.
    pub const LIMITER_FORM: u32 = 0x1001_6451;
    /// How much louder the sound gets in front of the limiter. `ONE` changes nothing.
    pub const LIMITER_GAIN: u32 = 0x1001_6452;
    pub const ONE: f32 = 8192.0;
    pub const WIDE: u32 = 0x1001_647f;
    /// Three parts of the wider sound: they lift the sound up from low speakers, make
    /// quiet sound fuller, and lift speech.
    pub const FOCUS: u32 = 0x1001_648d;
    pub const DYNAMICS: u32 = 0x1001_64c1;
    pub const CLARITY: u32 = 0x1001_64d8;
    /// Corrects speakers by a table, and Lumo has none.
    pub const CORRECTION: u32 = 0x1001_64e1;
    /// The first of five, where `UNCHANGED` changes nothing.
    pub const BANDS: u32 = 0x1001_5062;
    pub const UNCHANGED: f32 = 4096.0;
}

/// What is the same for every tone. The filter that takes deep bass away is not one of
/// these, because the speakers must not play without it. See `sound/high_pass.rs`.
const ALWAYS: [Effect; 7] = [
    // With the usual 0, the loudness of the wider sound swings for seconds.
    (effect::FORM, 4),
    // These are on after the start of the TV. The volume would make everything 38 dB
    // quieter, and the others would change sound that no setting asks to change.
    (effect::VOLUME, 0),
    (effect::SPEECH, 0),
    (effect::FOCUS, 0),
    (effect::DYNAMICS, 0),
    (effect::CLARITY, 0),
    (effect::CORRECTION, 0),
];

/// The loudness of a broadcast that keeps to the rules (ATSC A/85), in LKFS. The leveling
/// aims at it, so that such a program stays as loud as it is.
const BROADCAST: f32 = -24.0;

/// The effects make everything quieter by this factor at first, so that none of them can
/// overdrive the sound. The limiter has to take it back. It is 8 after the start of the TV and 4
/// for good as soon as the effects have been told a sampling rate. `sound/chain.rs` does that
/// first, so that the first film with another rate does not make everything twice as loud.
const ROOM: f32 = 4.0;

/// Subjects of an order to the audio processor.
pub mod subject {
    /// Quarter decibels.
    pub const VOLUME: u32 = 0x0002;
    /// Decibels by which one side gets quieter. At 50 it is silent.
    pub const BALANCE: u32 = 0x0003;
    /// Milliseconds that the sound waits behind the mute. A new number throws away what waits,
    /// and the same one again changes nothing. 0 counts as 2.
    pub const DELAY: u32 = 0x100b;
}

/// An order to the audio processor: the way, the subject and the value.
pub type Order = (Way, u32, u32);

/// Milliseconds that the sound itself takes from its socket to the speakers and to the other
/// outputs. It only has to wait for the rest of the picture's time. These are the times of a
/// click in the emulator, which runs the TV's own firmware. They were the same within two
/// milliseconds after each start: 40 with stereo, 25 with Dolby Digital and 8 with Plus.
///
/// The main processor takes stereo in pieces of 5 milliseconds and gives it to the outputs in
/// pieces of 10, always with two of them ahead. The effects for the speakers need 9 more, and
/// up to 3 on top of that with the leveling and the wider sound. Dolby's formats come in
/// pieces of 32 milliseconds, and one has to be complete before it is played. A picture at 60 Hz
/// takes longer: an M60-D1 says 137 for HDMI-1 and 85 for HDMI-5. But with low latency it can
/// take only 7, and nothing can hold it back. Then this sound comes up to 74 milliseconds
/// later. Sound that is late is noticed from 125 on (ITU-R BT.1359).
fn travel(format: Format) -> [u32; 2] {
    match format {
        Format::Stereo | Format::Dts => [40, 31],
        Format::DolbyDigital => [81, 72],
        Format::DolbyDigitalPlus => [73, 64],
    }
}

/// Milliseconds from the head of the first piece of compressed sound until `sound::doors` has shut
/// all outputs. Until then the audio processor passes a noise on. An M60-D1 took 10.8 to 16.7 in
/// 12 tries: about 5 until the audio processor names the kind, up to 5 until the next look, and
/// the orders. The TV's own outputs are silent some milliseconds before the return channel, which is
/// the last one.
const SHUTTING: u32 = 17;
/// The longest pieces at 48 kHz, in milliseconds. A device can begin in the middle of one, and only
/// the head of the next one tells what it is.
const DOLBY_PIECE: u32 = 32;
const DTS_PIECE: u32 = 43;
/// Nobody has measured how long an output plays on after its order, so there is some time for that.
const SPARE: u32 = 11;
/// Milliseconds for which plain sound stays inside at least. While no socket promises DTS, only a
/// device that ignores its card sends that, and then there is no time to spare for its longest
/// pieces. More than needed would make the sound of a picture with low latency later for everybody.
const HELD: u32 = DOLBY_PIECE + SHUTTING + SPARE;
const HELD_FOR_DTS: u32 = DTS_PIECE + SHUTTING + SPARE;
const _: () = assert!(HELD >= DTS_PIECE + SHUTTING);
/// With more, HDMI-5 would have its sound noticeably late (ITU-R BT.1359). Such a TV must not
/// ask for compressed sound, see `SURROUND` and `Digital::promised`.
const _: () = assert!(HELD_FOR_DTS < 125);

/// The same as `travel` for Dolby Digital that leaves the optical socket as it arrived. The audio
/// processor only holds back whole pieces, so it rounds an order to 32 milliseconds.
const HANDED_ON: u32 = 64;
/// Sound that comes up to 45 milliseconds before its picture is not noticed (ITU-R
/// BT.1359).
const UNNOTICED: u32 = 45;
/// Milliseconds of one step of the lip sync. It is less than what is noticed, so one of the
/// steps always fits.
const STEP: u32 = 40;
/// Quarter decibels for silence.
pub(crate) const SILENT: i32 = -512;

/// The volume where the amplifier has its full swing and sound is as loud as it arrives.
///
/// Every step of the volume is half a decibel, the smallest one that the amplifier knows,
/// so all of them sound equally large. The 20 above this are 10 dB: with them a broadcast
/// at -24 LKFS gets as loud as music from the internet, which has -14 LKFS. 1 is 50 dB
/// below the loudest, which is what lies between a loud TV and a quiet room.
const FULL: u8 = 80;
const LOUDEST: u8 = 100;

/// The half decibels that the amplifier stays below its full swing. At volume 0 it is
/// silent.
pub fn quieter(volume: u8) -> Option<u8> {
    (volume > 0).then(|| FULL.saturating_sub(volume))
}

/// What the limiter has to do for a volume. Above `FULL` it makes the sound louder than it
/// arrived and holds back only the peaks that the amplifier could not play.
pub fn louder(volume: u8) -> Effect {
    let steps = volume.clamp(FULL, LOUDEST) - FULL;
    let gain = effect::ONE * ROOM * 10f32.powf(f32::from(steps) / 40.0);
    (effect::LIMITER_GAIN, gain.round() as u32)
}

impl Tone {
    pub const STANDARD: Self = Self {
        speakers: Speakers::Auto,
        surround: false,
        leveling: false,
        balance: 0,
        lip_sync: 0,
        digital: Digital::Auto,
        analog: Analog::Fixed,
        bands: MODES[0],
    };

    /// All settings of the effects that Lumo needs.
    pub fn effects(&self, volume: u8) -> Vec<Effect> {
        let mut effects = ALWAYS.to_vec();
        effects.extend([(effect::LOUDNESS, loudness(BROADCAST)), louder(volume)]);
        effects.extend(self.groups().concat());
        let bands = (effect::BANDS..).zip(self.bands);
        effects.extend(bands.map(|(band, decibels)| (band, gain(decibels.into()))));
        effects
    }

    /// What has to be set to come from another tone to this one, apart from the bands.
    pub fn changes(&self, before: &Self) -> Vec<Effect> {
        let groups = self.groups().into_iter().zip(before.groups());
        let changed = groups.filter(|(new, old)| new != old);
        changed.flat_map(|(new, _)| new).collect()
    }

    /// The way of the bands from another tone to this one, step by step. The effects take a
    /// new value at once, and 12 decibels more at 100 Hz click four times as high as the
    /// sound itself. The click of half a decibel is 35 decibels below the sound.
    pub fn glide(&self, before: &Self) -> impl Iterator<Item = Vec<Effect>> {
        let way = before.bands.into_iter().zip(self.bands);
        let way: Vec<_> = (effect::BANDS..).zip(way).collect();
        let farthest = way.iter().map(|(_, (from, to))| from.abs_diff(*to)).max();
        let steps = 2 * farthest.unwrap_or(0);
        (1..=steps).map(move |step| {
            let moving = way.iter().filter(|(_, (from, to))| from != to);
            let now = moving.map(|&(band, (from, to))| {
                let part = f32::from(to - from) * f32::from(step) / f32::from(steps);
                (band, gain(f32::from(from) + part))
            });
            now.collect()
        })
    }

    /// Whether the change from another tone switches an effect, which would click. The
    /// bands glide.
    pub fn jumps(&self, before: &Self) -> bool {
        (self.leveling, self.surround) != (before.leveling, before.surround)
    }

    /// Whether the change from another tone gives the outputs other times to wait. They throw
    /// away what waits then, which clicks.
    pub fn moves(&self, before: &Self) -> bool {
        (self.lip_sync, self.held()) != (before.lip_sync, before.held())
    }

    /// How long plain sound has to stay inside, because it can turn into a noise.
    fn held(&self) -> u32 {
        // Only the word of a person lets the sockets promise DTS.
        match SURROUND && self.digital.untouched(None).has(Format::Dts) {
            true => HELD_FOR_DTS,
            false => HELD,
        }
    }

    /// Settings of the effects that belong together.
    fn groups(&self) -> [Vec<Effect>; 2] {
        [
            // The leveling changes the form of the limiter.
            vec![
                (effect::LEVELING, self.leveling.into()),
                (effect::LIMITER_FORM, 0),
            ],
            vec![(effect::WIDE, self.surround.into())],
        ]
    }

    /// The orders for the outputs of an input, with the volume of the speakers, the
    /// milliseconds that the picture takes from its socket to the panel, and what is played.
    pub fn orders(&self, ways: Ways, volume: u8, picture: u32, format: Format) -> [Order; 6] {
        let later = STEP * u32::from(self.lip_sync);
        // Only plain sound can turn into a noise.
        let least = if format.is_compressed() {
            0
        } else {
            self.held()
        };
        let wait = |until: u32, takes: u32| until.max(least).saturating_sub(takes);
        let [speakers, sockets] = travel(format);
        // Nothing holds back what goes straight from one socket to the other.
        let optical = match ways.optical {
            Way::HandedOnToOptical => HANDED_ON,
            _ => sockets,
        };
        // A device at the optical socket takes time of its own and cannot be asked for it.
        // Its sound leaves as early as is not noticed even if the device takes none.
        let ahead = picture.saturating_sub(UNNOTICED);
        let balance = i32::from(self.balance);
        let (analog_volume, analog_balance) = match self.analog {
            Analog::Fixed => (0, 0),
            Analog::Variable if volume == 0 => (SILENT, balance),
            Analog::Variable => (2 * (i32::from(volume) - i32::from(LOUDEST)), balance),
        };
        [
            (
                ways.speakers,
                subject::DELAY,
                wait(picture, speakers) + later,
            ),
            (ways.speakers, subject::BALANCE, balance as u32),
            (ways.optical, subject::DELAY, wait(ahead, optical) + later),
            (ways.analog, subject::DELAY, wait(picture, sockets) + later),
            (ways.analog, subject::VOLUME, analog_volume as u32),
            (ways.analog, subject::BALANCE, analog_balance as u32),
        ]
    }
}

/// Decibels as a factor for a band.
fn gain(decibels: f32) -> u32 {
    (effect::UNCHANGED * 10f32.powf(decibels / 20.0)).round() as u32
}

/// What `LOUDNESS` has to be for a loudness in LKFS (ITU-R BS.1770). That counts the sum of
/// both sides and 0.691 dB less. The effects count what one side has, as a part of 0x8000.
fn loudness(lkfs: f32) -> u32 {
    let one_side = lkfs + 0.691 - 3.01;
    (32768.0 * 10f32.powf(one_side / 20.0)).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Input;

    const STANDARD: Tone = Tone::STANDARD;

    fn orders(tone: &Tone, volume: u8, picture: u32) -> Vec<(u32, u32, i32)> {
        orders_for(tone, volume, picture, Format::Stereo)
    }

    fn orders_for(tone: &Tone, volume: u8, picture: u32, format: Format) -> Vec<(u32, u32, i32)> {
        let orders = tone.orders(Ways::from(Input::HDMI_1), volume, picture, format);
        let order = |(way, subject, value): Order| (way as u32, subject, value as i32);
        orders.map(order).to_vec()
    }

    fn delays(orders: &[(u32, u32, i32)]) -> Vec<i32> {
        let delays = orders.iter().filter(|order| order.1 == subject::DELAY);
        delays.map(|order| order.2).collect()
    }

    #[test]
    fn the_sound_waits_for_what_the_picture_takes_longer() {
        // When the sound leaves the speakers, the optical and the analog socket, for the time
        // of a picture. The lip sync comes on top of that.
        for (picture, leaves) in [(0, [40, 31, 31]), (54, [54, 31, 54]), (100, [100, 55, 100])] {
            for lip_sync in [0, 1, 5] {
                let tone = Tone {
                    lip_sync,
                    ..STANDARD
                };
                let waits = delays(&orders(&tone, 50, picture)).into_iter();
                let found: Vec<_> = waits
                    .zip([40, 31, 31])
                    .map(|(wait, takes)| wait + takes)
                    .collect();
                let steps = i32::from(lip_sync) * 40;
                let leaves = leaves.map(|time: u32| time.max(HELD) as i32 + steps);
                assert_eq!(found, leaves, "{picture}, {lip_sync}");
            }
        }
    }

    #[test]
    fn plain_sound_stays_inside_until_a_noise_could_be_stopped() {
        for (digital, piece, spare) in [
            (Digital::Pcm, DOLBY_PIECE, SPARE),
            (Digital::Auto, DOLBY_PIECE, SPARE),
            (Digital::DolbyDigital, DOLBY_PIECE, SPARE),
            (
                Digital::Bitstream,
                DTS_PIECE,
                if SURROUND { SPARE } else { 0 },
            ),
            // This device ignores what the socket promises.
            (Digital::Pcm, DTS_PIECE, 0),
        ] {
            let tone = Tone {
                digital,
                ..STANDARD
            };
            for picture in 0..=250 {
                let orders = orders(&tone, 50, picture);
                for (wait, takes) in delays(&orders).into_iter().zip([40, 31, 31]) {
                    let noise = (piece + SHUTTING + spare) as i32;
                    assert!(wait + takes >= noise, "{digital:?}, {picture}");
                }
            }
            let is_longer = SURROUND && digital == Digital::Bitstream;
            assert_eq!(tone.moves(&STANDARD), is_longer);
        }
        // This goes to its decoder and is no noise, so it does not wait.
        let dolby = orders_for(&STANDARD, 50, 0, Format::DolbyDigital);
        assert_eq!(delays(&dolby), [0, 0, 0]);
    }

    #[test]
    fn sound_that_takes_longer_itself_waits_less() {
        for (format, picture, waits) in [
            (Format::DolbyDigital, 54, [0, 0, 0]),
            (Format::DolbyDigital, 89, [8, 0, 17]),
            (Format::DolbyDigitalPlus, 89, [16, 0, 25]),
        ] {
            let orders = orders_for(&STANDARD, 50, picture, format);
            assert_eq!(delays(&orders), waits, "{format}, {picture}");
        }
    }

    #[test]
    fn only_a_variable_analog_socket_follows_the_speakers() {
        let mut tone = Tone {
            balance: -25,
            ..STANDARD
        };
        let analog = |tone: &Tone, volume| orders(tone, volume, 0)[4..].to_vec();
        assert_eq!(analog(&tone, 20), [(5, 2, 0), (5, 3, 0)]);
        assert_eq!(orders(&tone, 20, 0)[1], (1, 3, -25));
        tone.analog = Analog::Variable;
        // Quarter decibels, two for each step.
        for (volume, quarters) in [(100, 0), (99, -2), (1, -198), (0, SILENT)] {
            assert_eq!(analog(&tone, volume), [(5, 2, quarters), (5, 3, -25)]);
        }
    }

    #[test]
    fn every_step_of_the_volume_is_half_a_decibel() {
        // Together, in half decibels: the amplifier and the limiter.
        let level = |volume: u8| {
            let gain = louder(volume).1 as f32 / (effect::ONE * ROOM);
            40.0 * gain.log10() - f32::from(quieter(volume).unwrap())
        };
        for volume in 1..100 {
            assert!((level(volume + 1) - level(volume) - 1.0).abs() < 0.001);
        }
        assert!((level(100) - 20.0).abs() < 0.001);
        assert_eq!((quieter(0), louder(0)), (None, louder(80)));
        // The effects take a gain of up to 0x17_c000.
        assert_eq!((louder(80).1, louder(255).1), (0x8000, 0x1_94c6));
    }

    #[test]
    fn the_leveling_aims_at_a_broadcast() {
        // Two equal sides, each with this mean, have -24 LKFS together.
        let one_side = loudness(BROADCAST) as f32 / 32768.0;
        let both = 10.0 * (2.0 * one_side * one_side).log10() - 0.691;
        assert!((both + 24.0).abs() < 0.01, "{both}");
    }

    #[test]
    fn a_change_sends_only_what_it_needs() {
        assert_eq!(STANDARD.changes(&STANDARD), []);
        let leveling = Tone {
            leveling: true,
            ..STANDARD
        };
        // The limiter takes another form with the leveling and has to be told again.
        assert_eq!(
            leveling.changes(&STANDARD),
            [(0x1001_640f, 1), (0x1001_6451, 0)]
        );
        assert!(leveling.jumps(&STANDARD));
        let wide = Tone {
            surround: true,
            ..leveling.clone()
        };
        assert_eq!(wide.changes(&leveling), [(0x1001_647f, 1)]);
        assert!(wide.jumps(&leveling));
    }

    #[test]
    fn the_bands_glide_in_steps_of_half_a_decibel() {
        let [flat, center] = [0, 2].map(|mode| Tone {
            bands: MODES[mode],
            ..STANDARD
        });
        assert_eq!(center.glide(&center).count(), 0);
        assert_eq!(center.changes(&flat), []);
        assert!(!center.jumps(&flat));
        let steps: Vec<Vec<Effect>> = center.glide(&flat).collect();
        // Two for each of the 6 dB at 100 Hz and at 3 kHz. The band at 300 Hz stays.
        assert_eq!(steps.len(), 12);
        let goal = [
            (0x1001_5062, 2053),
            (0x1001_5064, 5786),
            (0x1001_5065, 8173),
            (0x1001_5066, 2900),
        ];
        assert_eq!(steps[11], goal);
        let start = goal.map(|(band, _)| (band, 4096)).to_vec();
        for (old, new) in std::iter::once(&start).chain(&steps).zip(&steps) {
            for (old, new) in old.iter().zip(new) {
                let step = 20.0 * (new.1 as f32 / old.1 as f32).log10();
                assert!(old.0 == new.0 && step.abs() < 0.51, "{step} dB");
            }
        }
    }

    #[test]
    fn every_effect_is_set_once() {
        let effects = STANDARD.effects(20);
        let mut numbers: Vec<u32> = effects.iter().map(|effect| effect.0).collect();
        let count = numbers.len();
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!((count, numbers.len()), (17, 17));
        assert_eq!([0.0, 12.0, -12.0].map(gain), [0x1000, 0x3fb2, 0x405]);
    }
}
