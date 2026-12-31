// SPDX-License-Identifier: GPL-2.0-or-later
//! The receiver's sound on its way to the base: plain samples, or frames for the TV's own decoder.
//!
//! The receiver first asks `Audio::open` for the sound as it comes from the net. If it hears no, it
//! decodes the sound itself and asks again with plain samples (`AudioDecoderSoftwareWrapper` in
//! `chromecast/media`). It does so for one and two channels, and for six only with Opus. So the
//! frames that it cannot decode go on untouched, and `lumo_line::cast::sound` reads their heads. The
//! same happens to the AAC of films, which costs the receiver too much, see `Session::by_itself`.
//! Of a protected film, only the TV's decoder can play the sound. The receiver does not say here that
//! it is one; the older browser of `streaming/media` does. The seals of both come through `decryptor`.
//!
//! That older browser, Chrome 72 as the TV has it, must never decode sound itself, see
//! `BROWSER_DECODES`. All of its AAC goes to the TV's decoder, `Mp3` decodes that code here, and others
//! are refused for good.
//!
//! `Plain` turns samples of every form into pairs of signed 16-bit ones at 48 kHz, as on the HDMI
//! path. `Rate` changes the rate, and `Peaks` makes room for more channels than two.
#[cfg(chrome_72)]
use super::mp3::Mp3;
use super::{Bytes, peaks::Peaks, protected, rate::Rate};
use lumo_line::cast::sound::{Code, SEALED_DOLBY};
use std::f32::consts::FRAC_1_SQRT_2 as HALF_POWER;
use std::ops::RangeInclusive;

/// The receiver's numbers for the codes that count here.
const AAC: i32 = 1;
#[cfg(chrome_72)]
const MP3: i32 = 2;
pub(super) const PCM: i32 = 3;
const DOLBY_DIGITAL_PLUS: i32 = 7;
const DOLBY_DIGITAL: i32 = 8;
/// The rate that the player takes.
const RATE: i32 = 48_000;
/// The sound of films. Speech and radio with other rates are no load, so they stay as they are.
const FILMS: RangeInclusive<i32> = 32_000..=48_000;
/// Whether the browser may decode what is refused here.
///
/// Chrome 72, as the TV has it, sets that decoder up on one thread and brings the packets on another.
/// In the emulator a third to a half of the sound was then missing, and once the browser ended with a
/// failed check of its own, as if both threads had changed one list. On the TV it ended with the first
/// packet of an MP3 of PBS Kids. Without that decoder, a page hears that the sound cannot play, and the
/// browser goes on.
pub(super) const BROWSER_DECODES: bool = !cfg!(chrome_72);
/// The AAC that goes to the TV's decoder then, in one channel as well. In the emulator the decoder played
/// 16, 22.05 and 44.1 kHz to the end, and up to 96 kHz for `base/src/media/audio.rs`.
const ANY_AAC: RangeInclusive<i32> = 16_000..=96_000;
/// No packet is longer: the largest block that FLAC can have. In slow speech that is 8 seconds.
const LONGEST: usize = 65_535;
/// From one pair to the next, the volume changes by no more than this, which is 50 ms from silence to
/// full level. A jump would be a click with every step of the phone's volume.
const GLIDE: f32 = 1.0 / 2400.0;

/// How loud each channel is on the left and on the right.
///
/// A stereo film has the voices in both channels, 3 dB down in each, and the ear puts them into the
/// middle. ITU-R BS.775 adds the middle and the sides of surround sound the same way and leaves out
/// the channel for the deepest effects. The TV's own decoder does the same with AAC, so a film is as
/// loud in one code as in the other. If too many channels are loud at once, `Peaks` has to help.
type Mix = &'static [[f32; 2]];
const MONO: Mix = &[[1.0, 1.0]];
const STEREO: Mix = &[[1.0, 0.0], [0.0, 1.0]];
/// Left, right, middle, deep, left side, right side.
const FIVE: Mix = &[
    [1.0, 0.0],
    [0.0, 1.0],
    [HALF_POWER, HALF_POWER],
    [0.0, 0.0],
    [HALF_POWER, 0.0],
    [0.0, HALF_POWER],
];
/// The same, and one more on each side.
const SEVEN: Mix = &[
    [1.0, 0.0],
    [0.0, 1.0],
    [HALF_POWER, HALF_POWER],
    [0.0, 0.0],
    [HALF_POWER, 0.0],
    [0.0, HALF_POWER],
    [HALF_POWER, 0.0],
    [0.0, HALF_POWER],
];

/// AudioConfig in the receiver's public interface.
#[repr(C)]
pub(super) struct Config {
    pub id: i32,
    pub codec: i32,
    #[cfg(not(chrome_72))]
    pub layout: i32,
    pub format: i32,
    pub width: i32,
    pub channels: i32,
    pub rate: i32,
    pub extra: Bytes,
    /// Chrome 72 has a pattern behind it, which no film in the clear needs.
    pub encryption: i32,
}

impl Config {
    #[cfg(not(chrome_72))]
    fn layout(&self) -> i32 {
        self.layout
    }
    /// Chrome 72 only counts the channels, and orders those of each count in the same way.
    #[cfg(chrome_72)]
    fn layout(&self) -> i32 {
        match self.channels {
            1 => 1,
            2 => 2,
            6 => 3,
            _ => 0,
        }
    }
}

/// How the receiver stores a sample.
#[derive(Clone, Copy)]
enum Sample {
    U8,
    I16,
    I32,
    Float,
}

impl Sample {
    fn width(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::I16 => 2,
            Self::I32 | Self::Float => 4,
        }
    }

    /// Full level is 1.
    fn read(self, data: &[u8], index: usize) -> f32 {
        let at = index * self.width();
        let bytes = &data[at..at + self.width()];
        match self {
            Self::U8 => (f32::from(bytes[0]) - 128.0) / 128.0,
            Self::I16 => f32::from(i16::from_le_bytes(bytes.try_into().unwrap())) / 32768.0,
            Self::I32 => i32::from_le_bytes(bytes.try_into().unwrap()) as f32 / 2147483648.0,
            Self::Float => {
                let value = f32::from_le_bytes(bytes.try_into().unwrap());
                if value.is_finite() {
                    value.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            }
        }
    }
}

pub(super) enum Audio {
    Plain(Plain),
    /// Every packet is a frame, and the TV decodes it. This is the code, if an encrypted frame could
    /// be taken as well. The heads of all others say it.
    Frames(Option<Code>),
}

impl Audio {
    /// The receiver can decode AAC in stereo as well. In a 4K film with 60 pictures per second that took
    /// it a quarter to a half of a processor, so it does so only if `by_itself` says it has to, or
    /// if the `description` in the file names a kind that the TV does not take.
    ///
    /// The older browser describes the sound of a protected film as encrypted and still brings every
    /// packet through `decryptor`. The newer one of the receiver describes it as clear.
    pub fn open(c: &Config, description: &[u8], by_itself: bool) -> Option<Self> {
        let opens_sealed = cfg!(chrome_72) && protected::licensed(c.encryption);
        Self::choose(c, description, by_itself, opens_sealed)
    }

    /// `opens_sealed` is whether frames that are encrypted the way `c` says can be opened.
    fn choose(c: &Config, description: &[u8], by_itself: bool, opens_sealed: bool) -> Option<Self> {
        // Nobody else can decode encrypted frames, whatever `by_itself` says.
        let by_itself = by_itself && c.encryption == 0;
        let is_for_the_tv = match (c.codec, c.channels) {
            (PCM, _) => return Plain::open(c).map(Self::Plain),
            #[cfg(chrome_72)]
            (MP3, _) => return Plain::open_mp3(c).map(Self::Plain),
            (AAC, 1 | 2) if !BROWSER_DECODES => {
                ANY_AAC.contains(&c.rate) && is_usual_aac(description)
            }
            (AAC, 2) => FILMS.contains(&c.rate) && is_usual_aac(description) && !by_itself,
            (AAC, 3..=8) | (DOLBY_DIGITAL | DOLBY_DIGITAL_PLUS, _) => true,
            _ => false,
        };
        let is_usual = c.rate == SEALED_DOLBY as i32;
        let code = match c.codec {
            AAC => Some(Code::Aac),
            DOLBY_DIGITAL => is_usual.then_some(Code::DolbyDigital),
            DOLBY_DIGITAL_PLUS => is_usual.then_some(Code::DolbyDigitalPlus),
            _ => None,
        };
        let is_taken = c.encryption == 0 || (opens_sealed && code.is_some());
        (is_for_the_tv && is_taken).then_some(Self::Frames(code))
    }

    /// Whose work it is, for the log.
    pub fn decoder(&self) -> &'static str {
        match self {
            #[cfg(chrome_72)]
            Self::Plain(plain) if plain.mp3.is_some() => "Lumo",
            Self::Plain(_) => "the receiver",
            Self::Frames(_) => "the TV",
        }
    }

    /// The receiver describes the sound anew in the middle of a film, for example when a page
    /// changes the quality. If the rate stays, plain sound goes on without a gap.
    pub fn after(self, before: Option<Self>) -> Self {
        match (self, before) {
            (Self::Plain(plain), Some(Self::Plain(before))) => Self::Plain(plain.after(before)),
            (new, _) => new,
        }
    }

    /// Another stream begins, so nothing of the one before may be heard in it.
    pub fn reset(&mut self) {
        if let Self::Plain(plain) = self {
            plain.reset();
        }
    }
}

/// Whether a file has the plain kind of AAC, or one of the two kinds of HE-AAC. Its description begins
/// with the number in five bits (ISO/IEC 14496-3, 1.6.2.1). For the parts of a film that a page
/// sends itself, the receiver gives none.
fn is_usual_aac(description: &[u8]) -> bool {
    let kind = description.first().map(|first| first >> 3);
    matches!(kind, None | Some(2 | 5 | 29))
}

pub(super) struct Plain {
    /// Makes the samples of what the browser brings, if that is MP3.
    #[cfg(chrome_72)]
    mp3: Option<Box<Mp3>>,
    sample: Sample,
    /// Each channel has its samples in one piece.
    planar: bool,
    mix: Mix,
    /// Nothing if the sound already has the player's rate.
    rate: Option<Rate>,
    /// Nothing if there is only one channel for each side.
    peaks: Option<Peaks>,
    /// The volume of the last pair. Before the first one there is nothing to glide from.
    volume: Option<f32>,
}

impl Plain {
    #[cfg(chrome_72)]
    fn open_mp3(c: &Config) -> Option<Self> {
        let samples = Config {
            codec: PCM,
            format: 4,
            width: 4,
            extra: Bytes::default(),
            ..*c
        };
        let mp3 = Mp3::open(c.rate.try_into().ok()?, c.channels.try_into().ok()?)?;
        let mut plain = Self::open(&samples).filter(|_| c.channels <= 2)?;
        plain.mp3 = Some(Box::new(mp3));
        Some(plain)
    }

    fn open(c: &Config) -> Option<Self> {
        if c.encryption != 0 || !(8_000..=192_000).contains(&c.rate) {
            return None;
        }
        // ChannelLayout in the same file has a number for each of these, but none for eight.
        let mix = match (c.layout(), c.channels) {
            (1, 1) => MONO,
            (2, 2) => STEREO,
            (3, 6) => FIVE,
            (0, 8) => SEVEN,
            _ => return None,
        };
        // The numbers belong to SampleFormat in chromecast/public/media/decoder_config.h.
        let sample = match c.format {
            1 => Sample::U8,
            2 | 5 => Sample::I16,
            3 | 7 => Sample::I32,
            4 | 6 => Sample::Float,
            _ => return None,
        };
        // Cast 1.50's software decoder changes WebM Opus from float to
        // interleaved S16 but leaves the input width at four. Its 20 ms
        // stereo packets at 48 kHz contain 3,840 bytes. Read the format.
        let converted_opus = c.format == 2 && c.width == 4;
        (c.width == sample.width() as i32 || converted_opus).then(|| Self {
            #[cfg(chrome_72)]
            mp3: None,
            sample,
            planar: c.format >= 5,
            mix,
            rate: (c.rate != RATE).then(|| Rate::new(c.rate as u32)),
            peaks: (mix.len() > 2).then(Peaks::new),
            volume: None,
        })
    }

    fn reset(&mut self) {
        #[cfg(chrome_72)]
        if let Some(mp3) = &mut self.mp3 {
            mp3.reset();
        }
        if let Some(rate) = &mut self.rate {
            rate.reset();
        }
        if let Some(peaks) = &mut self.peaks {
            *peaks = Peaks::new();
        }
        self.volume = None;
    }

    fn after(mut self, before: Self) -> Self {
        if let Some(rate) = &mut self.rate
            && let Some(before) = before.rate
            && before.is_like(rate)
        {
            *rate = before;
        }
        if self.peaks.is_some() && before.peaks.is_some() {
            self.peaks = before.peaks;
        }
        self.volume = before.volume;
        self
    }

    pub fn convert(&mut self, data: &[u8], volume: f32) -> Option<Vec<u8>> {
        #[cfg(chrome_72)]
        let decoded;
        #[cfg(chrome_72)]
        let data = match &mut self.mp3 {
            Some(mp3) => {
                decoded = mp3.decode(data)?;
                &decoded[..]
            }
            None => data,
        };
        let (sample, mix) = (self.sample, self.mix);
        let frame = mix.len() * sample.width();
        let count = data.len() / frame;
        if count == 0 || count > LONGEST || !data.len().is_multiple_of(frame) {
            return None;
        }
        let (to_channel, to_next) = if self.planar {
            (count, 1)
        } else {
            (1, mix.len())
        };
        let pairs = (0..count).map(|i| {
            let mut pair = [0.0; 2];
            for (channel, [left, right]) in mix.iter().enumerate() {
                let value = sample.read(data, channel * to_channel + i * to_next);
                pair[0] += value * left;
                pair[1] += value * right;
            }
            pair
        });
        let mut mixed = Vec::with_capacity(count);
        match &mut self.rate {
            None => mixed.extend(pairs),
            Some(rate) => rate.convert(pairs, |pair| mixed.push(pair)),
        }
        if let Some(peaks) = &mut self.peaks {
            peaks.lower(&mut mixed);
        }
        let mut out = Vec::with_capacity(mixed.len() * 4);
        let goal = volume.clamp(0.0, 1.0);
        let mut volume = self.volume.unwrap_or(goal);
        for pair in mixed {
            volume += (goal - volume).clamp(-GLIDE, GLIDE);
            for value in pair {
                let value = (value * volume * 32768.0).round() as i16;
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        self.volume = Some(volume);
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        Config {
            codec: PCM,
            id: 0,
            #[cfg(not(chrome_72))]
            layout: 2,
            channels: 2,
            rate: 48_000,
            format: 6,
            width: 4,
            extra: Bytes::default(),
            encryption: 0,
        }
    }
    fn samples(bytes: &[u8]) -> Vec<i16> {
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes)
            .collect()
    }
    #[test]
    fn planar_floats_are_interleaved_and_limited_before_volume() {
        let mut audio = Plain::open(&config()).unwrap();
        let bytes = [1.5, -1.0, f32::NAN, 0.5, f32::INFINITY, -0.25].map(f32::to_le_bytes);
        let data = bytes.as_flattened();
        assert_eq!(
            samples(&audio.convert(data, 0.5).unwrap()),
            [16384, 8192, -16384, 0, 0, -4096]
        );
        audio.reset();
        assert_eq!(samples(&audio.convert(data, 0.0).unwrap()), [0; 6]);
        audio.reset();
        assert_eq!(samples(&audio.convert(data, 1.0).unwrap())[0], i16::MAX);
        assert!(audio.convert(&data[1..], 1.0).is_none());
    }
    #[test]
    fn a_new_volume_comes_without_a_jump_and_a_new_stream_begins_with_its_own() {
        // Packets of 2.5 ms.
        let play = |audio: &mut Plain, volume| {
            let packet = 0.5f32.to_le_bytes().repeat(2 * 120);
            samples(&audio.convert(&packet, volume).unwrap())
        };
        let mut audio = Plain::open(&config()).unwrap();
        assert_eq!(play(&mut audio, 0.5), [8192; 240]);
        let half: Vec<_> = (0..5).flat_map(|_| play(&mut audio, 1.0)).collect();
        // The receiver describes the same sound anew.
        let mut audio = Plain::open(&config()).unwrap().after(audio);
        let rest: Vec<_> = (0..6).flat_map(|_| play(&mut audio, 1.0)).collect();
        let all = [half, rest].concat();
        let (pairs, _) = all.as_chunks::<2>();
        let steps = pairs.windows(2).map(|two| two[1][0] - two[0][0]);
        assert!(steps.take(1198).all(|step| (6..=7).contains(&step)));
        assert!(pairs[1201..].iter().all(|pair| *pair == [16_384; 2]));
        audio.reset();
        assert_eq!(play(&mut audio, 0.0), [0; 240]);
    }
    #[test]
    fn mono_keeps_its_pitch_across_an_odd_sized_split_and_a_seek() {
        let c = Config {
            #[cfg(not(chrome_72))]
            layout: 1,
            channels: 1,
            rate: 44_100,
            format: 2,
            width: 2,
            ..config()
        };
        let mut audio = Plain::open(&c).unwrap();
        let data: Vec<_> = (0..441i16).flat_map(i16::to_le_bytes).collect();
        let whole = audio.convert(&data, 1.0).unwrap();
        assert_eq!(whole.len(), 480 * 4);
        audio.reset();
        let mut split = audio.convert(&data[..82], 1.0).unwrap();
        split.extend(audio.convert(&data[82..], 1.0).unwrap());
        assert_eq!(whole, split);
        assert!(
            samples(&whole)
                .as_chunks::<2>()
                .0
                .iter()
                .all(|p| p[0] == p[1])
        );
    }
    fn surround([_layout, channels]: [i32; 2], format: i32) -> Config {
        Config {
            #[cfg(not(chrome_72))]
            layout: _layout,
            channels,
            format,
            // As it comes from the receiver's decoder for Opus.
            width: if format == 2 { 4 } else { 2 },
            ..config()
        }
    }
    const FIVE_ONE: [i32; 2] = [3, 6];
    const SEVEN_ONE: [i32; 2] = [0, 8];
    #[test]
    fn surround_sound_keeps_its_sides_and_the_voices() {
        // One channel after the other at full level, and what the two speakers get of it.
        let mixed = |form: [i32; 2]| {
            let n = form[1] as usize;
            let data: Vec<_> = (0..n * n)
                .flat_map(|i| i16::to_le_bytes(if i % n == i / n { i16::MIN } else { 0 }))
                .collect();
            let mut audio = Plain::open(&surround(form, 2)).unwrap();
            let out = samples(&audio.convert(&data, 1.0).unwrap());
            out.as_chunks::<2>().0.to_vec()
        };
        let (front, rest) = (-32768, -23170);
        let five = [
            [front, 0],
            [0, front],
            [rest, rest],
            [0, 0],
            [rest, 0],
            [0, rest],
        ];
        assert_eq!(mixed(FIVE_ONE), five);
        let seven = mixed(SEVEN_ONE);
        assert_eq!(seven[..3], [[front, 0], [0, front], [rest, rest]]);
        assert_eq!(seven[4..], [[rest, 0], [0, rest], [rest, 0], [0, rest]]);
    }
    #[test]
    fn all_channels_at_full_level_fit_into_the_two() {
        for form in [FIVE_ONE, SEVEN_ONE] {
            for format in [2, 5] {
                let mut audio = Plain::open(&surround(form, format)).unwrap();
                let data = i16::MIN.to_le_bytes().repeat(form[1] as usize);
                let out = samples(&audio.convert(&data, 1.0).unwrap());
                assert!(out.iter().all(|v| (-32768..-32765).contains(v)), "{out:?}");
            }
            #[cfg(not(chrome_72))]
            assert!(Plain::open(&surround([2, form[1]], 2)).is_none());
        }
    }
    #[test]
    fn channels_in_pieces_of_their_own_are_found() {
        // Two moments of each channel. Only the right side speaks, in the second one.
        let mut channels = [[0i16; 2]; 6];
        channels[5][1] = i16::MIN;
        let data = channels.as_flattened().iter().map(|v| v.to_le_bytes());
        let data: Vec<_> = data.flatten().collect();
        let mut audio = Plain::open(&surround(FIVE_ONE, 5)).unwrap();
        let out = audio.convert(&data, 1.0).unwrap();
        assert_eq!(samples(&out), [0, 0, 0, -23170]);
    }
    #[test]
    fn a_new_description_of_the_same_sound_leaves_no_gap() {
        let music = |rate, format| Config {
            rate,
            format,
            width: 2,
            ..config()
        };
        let loud = i16::MAX.to_le_bytes().repeat(2 * 441);
        let mut before = Plain::open(&music(44_100, 2)).unwrap();
        before.convert(&loud, 1.0).unwrap();
        // The other form of the same samples, as from another decoder.
        let mut audio = Plain::open(&music(44_100, 5)).unwrap().after(before);
        let out = samples(&audio.convert(&loud, 1.0).unwrap());
        assert!(out.iter().all(|v| *v > 32_760), "{out:?}");
        // Another rate starts from silence.
        let mut other = Plain::open(&music(32_000, 2)).unwrap().after(audio);
        assert_eq!(other.convert(&loud, 1.0).unwrap().len(), 662 * 4);
        let mut plain = Plain::open(&music(48_000, 2)).unwrap().after(other);
        assert_eq!(plain.convert(&loud, 1.0).unwrap(), loud);
    }
    #[test]
    fn music_in_high_quality_and_slow_speech_in_long_packets_are_taken() {
        for (rate, count, pairs) in [(192_000, 16_384, 4096), (8_000, 4096, 24_576)] {
            let c = Config {
                rate,
                format: 2,
                width: 2,
                ..config()
            };
            let out = Plain::open(&c).unwrap().convert(&vec![0; count * 4], 1.0);
            assert_eq!(out.unwrap().len(), pairs * 4);
        }
        let mut audio = Plain::open(&config()).unwrap();
        assert!(audio.convert(&vec![0; 65_535 * 8], 1.0).is_some());
        assert!(audio.convert(&vec![0; 65_536 * 8], 1.0).is_none());
    }
    #[test]
    fn the_webm_software_decoder_keeps_the_width_of_the_input() {
        let c = Config {
            format: 2,
            width: 4,
            ..config()
        };
        let mut audio = Plain::open(&c).unwrap();
        let data = [0x34, 0x12, 0x78, 0x89].repeat(960);
        assert_eq!(audio.convert(&data, 1.0).unwrap(), data);
        assert!(Plain::open(&Config { width: 1, ..c }).is_none());
    }
    #[test]
    fn decline_compressed_opus_and_protected_or_malformed_pcm() {
        for c in [
            Config {
                codec: 6,
                ..config()
            },
            Config {
                encryption: 1,
                ..config()
            },
            Config {
                channels: -1,
                ..config()
            },
            Config {
                width: 2,
                ..config()
            },
            Config {
                rate: 0,
                ..config()
            },
            Config {
                rate: 192_001,
                ..config()
            },
        ] {
            assert!(Audio::open(&c, &[], false).is_none());
        }
    }
    #[test]
    fn encrypted_frames_are_only_taken_where_they_can_be_opened() {
        let takes = |codec, rate, by_itself, opens_sealed| {
            let c = Config {
                codec,
                rate,
                encryption: 1,
                ..config()
            };
            Audio::choose(&c, &[], by_itself, opens_sealed).is_some()
        };
        assert!(takes(AAC, 48_000, false, true));
        assert!(takes(AAC, 48_000, true, true));
        assert!(!takes(AAC, 48_000, false, false));
        // Without a code for the head of an encrypted frame, the base could not read it.
        assert!(!takes(DOLBY_DIGITAL_PLUS, 44_100, false, true));
        assert!(!takes(PCM, 48_000, false, true));
    }
    #[test]
    fn what_the_receiver_cannot_decode_and_the_aac_of_films_go_to_the_tv() {
        // The numbers of the codes, and how many channels the receiver finds.
        let opens = |codec, channels| {
            let c = Config {
                codec,
                channels,
                ..config()
            };
            Audio::open(&c, &[], false)
        };
        let frames = [
            (1, 6),
            (1, 5),
            (1, 3),
            (1, 2),
            (7, 6),
            (7, 2),
            (8, 6),
            (8, 1),
        ];
        for (codec, channels) in frames {
            let audio = opens(codec, channels);
            assert!(
                matches!(audio, Some(Audio::Frames(_))),
                "{codec}, {channels}"
            );
            let c = Config {
                codec,
                channels,
                encryption: 1,
                ..config()
            };
            assert!(Audio::open(&c, &[], false).is_none());
        }
        // Speech and radio in AAC, and films if the receiver has to decode them itself.
        let described = |rate, description: &[u8], by_itself| {
            let c = Config {
                codec: AAC,
                rate,
                ..config()
            };
            Audio::open(&c, description, by_itself).is_some()
        };
        let stereo = |rate, by_itself| described(rate, &[], by_itself);
        let rates = [16_000, 24_000, 32_000, 44_100, 48_000, 96_000];
        let films = [false, false, true, true, true, false];
        assert_eq!(
            rates.map(|rate| stereo(rate, false)),
            if BROWSER_DECODES { films } else { [true; 6] }
        );
        assert_eq!(stereo(48_000, true), !BROWSER_DECODES);
        // As files describe the plain kind, both kinds of HE-AAC, the main one and the newest one.
        let kinds = [
            [0x11, 0x90],
            [0x2b, 0x11],
            [0xeb, 0x09],
            [0x09, 0x90],
            [0xf9, 0x46],
        ];
        assert_eq!(
            kinds.map(|kind| described(48_000, &kind, false)),
            [true, true, true, false, false]
        );
        // Mono in AAC, for the TV only if nobody else can.
        assert_eq!(opens(1, 1).is_none(), BROWSER_DECODES);
        assert_eq!(opens(2, 2).is_none(), BROWSER_DECODES);
        // MP3 with more channels, Vorbis, Opus, DTS, FLAC and MPEG-H.
        for (codec, channels) in [(2, 6), (5, 2), (6, 6), (9, 6), (10, 2), (11, 6)] {
            assert!(opens(codec, channels).is_none(), "{codec}, {channels}");
        }
        assert!(matches!(opens(PCM, 2), Some(Audio::Plain(_))));
        // Nothing of plain sound can stay in the filter for frames, and nothing of them for it.
        let after = Audio::Frames(None).after(opens(PCM, 2));
        assert!(matches!(after, Audio::Frames(_)));
        assert!(matches!(
            opens(PCM, 2).unwrap().after(Some(after)),
            Audio::Plain(_)
        ));
    }
}
