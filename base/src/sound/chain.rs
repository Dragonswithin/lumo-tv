// SPDX-License-Identifier: GPL-2.0-or-later
//! The HDMI sound chain in the main processor. The Cast player has a
//! separate chain and shares the controls for the output effects.
//!
//! It takes the sound of the chosen socket from the audio processor and gives it back
//! twice: with the effects for the speakers, and without them. The parts of the chain are
//! programs of the chip's own firmware, and Lumo says which ones and in which order.
//!
//! The chains and the effects stay as they are even after this program has ended. So `open`
//! closes what an earlier start has left, also the player's chain, and sets all effects again.
//! Without the one of `high_pass` the speakers must not play, and the effects forget it whenever
//! they are told another sampling rate. So `prepare` tells them the rate of what comes and then
//! sets it. Compressed sound from HDMI has a decoder that tells them by itself, at any time. Then
//! `protect` has to follow with every look.
//!
//! `restart` chooses what the chain takes: plain sound or one of Dolby's formats. The decoder
//! for these mixes up to six channels into two. Plain sound and DTS that come to it stay
//! silent. Dolby Digital can go past the decoder. A Plus stream can supply
//! a conversion only while it carries the required metadata. Output selection
//! keeps the stereo fallback while format::CONVERTS_PLUS is off.
//!
//! `lower_player` is the volume of Cast for sound that only the player's chain can decode.
use super::{ask, high_pass, keep, report, share};
use crate::chip::{Call, Chip};
use crate::format::Format;
use crate::memory::Shared;
use crate::tone::Effect;
use std::io::{Error, Result};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

const INIT: Call = Call::sound("Thal_Audio_Init");
const OPEN: Call = Call::sound("Thal_Audio_Open");
/// Takes the number of a setting of the chain and the address of its value.
const CONFIG: Call = Call::sound("Thal_Audio_Config");
const START: Call = Call::sound("Thal_Audio_Start");
const STOP: Call = Call::sound("Thal_Audio_Stop");
/// Also stops the chain.
const CLOSE: Call = Call::sound("Thal_Audio_Close");
/// These take the address of a request. `SET` reads the value in it, and `GET` writes it there.
const SET: Call = Call::sound("Thal_Audio_Set");
const GET: Call = Call::sound("Thal_Audio_Get");

/// The number of the Cast player's chain, see `media::audio`.
pub(crate) const PLAYER: u32 = 4;
/// The number of the chain for sound from HDMI, its parts with their kinds and names,
/// and which pin leads to which.
const CHAIN: u32 = 3;
const PARTS: [[&str; 2]; 7] = [
    ["OSTREAM2", "arriving"],
    ["AudioDecoder", "decoder"],
    ["PostProcess", "effects"],
    ["OutputSwitch", "sender"],
    ["ISTREAM1", "speakers"],
    ["ISTREAM2", "sockets"],
    ["ISTREAM4", "untouched"],
];
const LINKS: [[&str; 4]; 8] = [
    ["arriving", "ReadBufferOpt", "decoder", "RAW_ES"],
    ["decoder", "PCMOUT", "effects", "ProcessIn"],
    ["effects", "ProcessOut", "sender", "OutputPCM"],
    ["effects", "BypassOut", "sender", "BypassPCM"],
    ["sender", "I2SOut", "speakers", "PCMIN"],
    ["sender", "BypassPCMOut", "sockets", "PCMIN"],
    ["decoder", "RAWOUT", "sender", "OutputRAW"],
    ["sender", "SPDIFRAWOut", "untouched", "RAWIN"],
];
/// The number of the chain's setting for the stream that feeds it: 0 for plain and 1 for
/// compressed sound.
const STREAM: u32 = 0xdc93_0735;
/// The firmware's numbers for plain sound, two sides with 16 bits at 48 kHz, and for its
/// decoder of Dolby Digital and Dolby Digital Plus from HDMI.
const PLAIN: u32 = 10;
const DOLBY: u32 = 6;
/// The number of the chain's setting for that decoder, and what Lumo wants from it. The Cast
/// player's decoder for Dolby's formats takes the same one.
pub(crate) const DECODER: u32 = 0x2896_f26a;
pub(crate) const MIX: [u32; 8] = [
    // As after the start of the TV: one stream, any program in it, and only the main one.
    0,
    0,
    u32::MAX,
    1,
    // The level. With 2, speech has the loudness that the format is made for, 31 dB below the
    // loudest sound. The other three are 11 to 15 dB quieter. Then 100 percent of that.
    2 | 100 << 16,
    // 2 mixes everything on the left into the left speaker and the same on the right. The usual
    // 0 puts the back channels into both, for a device that takes them out again. The TV has
    // none behind its speakers.
    2,
    // Whoever made the sound can note in it how to even out its loud and its quiet parts. 100
    // percent of both.
    100 | 100 << 16,
    // The form of Dolby Digital Plus for the devices: 0 is Dolby Digital. The firmware writes its
    // own choice here with every piece, and that is the same one.
    0,
];
/// Words in which the chain leaves notes. Each note is a number, its length in bytes and its
/// words.
const NOTES: usize = 0x100;
/// The number of the note about the sound that the decoder gives out. Its second word is the
/// sampling rate, which is 0 while there is none.
const DECODED: u32 = 0x4038_dd34;

/// The number of the effects' setting for the sampling rate. With another one than before they
/// set themselves up anew and forget the list of `high_pass`. The first time they also take
/// back a part of their quiet start, see `tone::ROOM`. All other settings stay.
///
/// They work with 32000, 44100 and 48000. No decoder tells them any other rate, and such sound
/// passes them by.
const RATE: u32 = 0x1001_5141;
/// The audio processor brings all plain sound from HDMI to this rate, and its decoder does not
/// tell the effects. The Cast player sends the same one.
pub(crate) const PLAIN_RATE: u32 = 48000;

/// The effects work on 256 samples at a time, which are 5.3 milliseconds, and take new
/// values only in between. Steps that follow faster would become one.
const PIECE: Duration = Duration::from_millis(6);

/// A request about an effect: which kind it is, the number of the setting, the address of
/// its value and, in the same piece of memory, the value itself. A value in the place of the
/// address stops the main processor until the TV starts again.
const KIND: usize = 2;
const EFFECTS: u32 = 2;
const NUMBER: usize = 3;
const ADDRESS: usize = 4;
const VALUE: usize = 8;

/// The number of a chain's setting for the level of its plain sound. Both outputs follow it sample
/// by sample, behind the effects. The volume of the audio processor knows nothing but a step, which
/// clicks. It takes the level, the milliseconds until then, and 0 for a straight line. The
/// firmware brings the player's chain back to the full level at each start and after each pause.
const LEVEL: u32 = 0x6037_9b02;
const FULL: f32 = 65536.0;
/// So slow that nobody hears a step, and so fast that a finger on the volume of a phone never
/// waits for it.
const FADE: u32 = 20;

pub struct Chain {
    chip: Arc<Chip>,
    notes: &'static Shared,
    /// The values of `STREAM` and `DECODER`.
    stream: Shared,
    mix: Shared,
    request: Shared,
    /// The values of `LEVEL`.
    level: Shared,
}

impl Chain {
    /// Open the chain with these effects. It takes sound only after `restart`.
    pub fn open(chip: Arc<Chip>, effects: &[Effect]) -> Result<Self> {
        // An address of names that Lumo does not use. There is no answer after the first
        // time.
        chip.call(INIT, &[1, keep(share(&chip, &[0; 16])?).address()])?;
        // An open chain would keep the parts and the notes of an earlier start. That of the player
        // would keep its queue as well, and then the first movie fails. The answer is 1 if there is
        // none.
        for chain in [CHAIN, PLAYER] {
            chip.call(CLOSE, &[chain])?;
        }
        let mut parts = texts(PARTS.as_flattened());
        parts.extend([0; 8]);
        let mut links = texts(LINKS.as_flattened());
        links.extend([0; 16]);
        let [parts, links, notes] =
            [&parts[..], &links, &[0; NOTES]].map(|list| share(&chip, list).map(keep));
        let notes = notes?;
        let [parts, links] = [parts?.address(), links?.address()];
        let open = [CHAIN, 0, parts, links, notes.address(), NOTES as u32 * 4];
        let [code, _] = ask(&chip, OPEN, &open)?;
        if code != 0 {
            return Err(Error::other(format!("the chain is refused with {code:#x}")));
        }
        let request = chip.shared(VALUE + high_pass::WORDS)?;
        request.set(KIND, EFFECTS);
        request.set(ADDRESS, request.address() + VALUE as u32 * 4);
        let level = share(&chip, &[0, FADE, 0])?;
        let stream = chip.shared(1)?;
        let mix = share(&chip, &MIX)?;
        let chain = Self {
            chip,
            notes,
            stream,
            mix,
            request,
            level,
        };
        // Before the others, because it changes how loud everything is.
        chain.set(&[(RATE, PLAIN_RATE)]);
        chain.set(effects);
        Ok(chain)
    }

    /// Make the effects ready for sound with this rate before it comes. Without an error, the
    /// speakers get it without its deep bass.
    pub fn prepare(&self, rate: u32) -> Result<()> {
        if self.effect(RATE)? != rate {
            self.send(RATE, &[rate])?;
        }
        self.filter(rate)
    }

    /// The same for compressed sound from HDMI while it plays. This makes no click.
    pub fn protect(&self) -> Result<()> {
        let playing = rate(&self.notes.read::<NOTES>()).unwrap_or(0);
        let effects = self.effect(RATE)?;
        if effects != playing {
            // They have not heard of it yet, or it passes them by.
            return Err(Error::other(format!(
                "{playing} Hz arrive, and the effects work with {effects}"
            )));
        }
        self.filter(playing)
    }

    /// Take deep bass away from the speakers, see `high_pass`. The effects have to work with this
    /// rate already.
    fn filter(&self, rate: u32) -> Result<()> {
        self.send(high_pass::LIST, &high_pass::list(rate))?;
        self.send(high_pass::ON, &[1])
    }

    /// Start the chain anew for this format, so that nothing from before is left in it.
    pub fn restart(&self, format: Format) {
        report("chain", self.stop());
        self.stream.set(0, format.is_compressed().into());
        for (setting, value) in [(STREAM, &self.stream), (DECODER, &self.mix)] {
            let order = [CHAIN, setting, value.address()];
            report("chain", self.chip.call(CONFIG, &order));
        }
        let decoder = if format.is_compressed() { DOLBY } else { PLAIN };
        report("start", self.call(START, &[CHAIN, decoder, 0]));
    }

    /// Both players feed the same outputs. Stop HDMI before opening the other one.
    pub fn stop(&self) -> Result<()> {
        match ask(&self.chip, STOP, &[CHAIN])? {
            // 1 if it was already stopped.
            [0 | 1, _] => Ok(()),
            [code, _] => Err(Error::other(format!("stop refused with {code:#x}"))),
        }
    }

    /// Change effects. What is on its way to the outputs already stays as it is.
    pub fn set(&self, effects: &[Effect]) {
        for &(number, value) in effects {
            report(&format!("effect {number:x}"), self.send(number, &[value]));
        }
    }

    /// Change effects step by step, so that each step is heard.
    pub fn glide(&self, steps: impl Iterator<Item = Vec<Effect>>) {
        for effects in steps {
            let start = Instant::now();
            self.set(&effects);
            sleep(PIECE.saturating_sub(start.elapsed()));
        }
    }

    /// Bring the player's chain to so many quarter decibels below its full level, without a step. It
    /// has to be open. After a start and after a pause this has to be said again.
    pub fn lower_player(&self, quarters: u32) {
        self.level.set(0, level(quarters));
        let order = [PLAYER, LEVEL, self.level.address()];
        report("player's level", self.call(CONFIG, &order));
    }

    /// Give a setting of the effects its value, one word or a list.
    fn send(&self, number: u32, value: &[u32]) -> Result<()> {
        self.request.set(NUMBER, number);
        for (i, word) in value.iter().enumerate() {
            self.request.set(VALUE + i, *word);
        }
        self.call(SET, &[self.request.address()])
    }

    /// What a setting of the effects is now.
    fn effect(&self, number: u32) -> Result<u32> {
        self.request.set(NUMBER, number);
        self.request.set(VALUE, u32::MAX);
        self.call(GET, &[self.request.address()])?;
        Ok(self.request.get(VALUE))
    }

    fn call(&self, function: Call, values: &[u32]) -> Result<()> {
        match ask(&self.chip, function, values)? {
            [0, _] => Ok(()),
            [code, _] => Err(Error::other(format!("refused with {code:#x}"))),
        }
    }
}

/// The level of a chain that is so many quarter decibels below the full one.
fn level(quarters: u32) -> u32 {
    if i64::from(quarters) >= lumo_line::cast::sound::SILENT {
        return 0;
    }
    (FULL * 10f32.powf(quarters as f32 / -80.0)).round() as u32
}

/// The sampling rate in the notes of the chain.
fn rate(mut notes: &[u32]) -> Option<u32> {
    while let [number, bytes, words @ ..] = notes {
        if *number == DECODED {
            return words.get(1).copied();
        }
        notes = words.get((*bytes as usize).div_ceil(4)..)?;
    }
    None
}

/// Names of 16 bytes each.
pub(crate) fn texts(names: &[&str]) -> Vec<u32> {
    let mut words = Vec::new();
    for name in names {
        let mut letters = [0; 16];
        letters[..name.len()].copy_from_slice(name.as_bytes());
        let four = |four: &[u8]| u32::from_le_bytes([four[0], four[1], four[2], four[3]]);
        words.extend(letters.chunks(4).map(four));
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_level_is_never_above_the_full_one_and_the_lowest_is_silent() {
        // 0, 6, 20 and 59.75 dB below it, and then silence.
        let quarters = [0, 24, 80, 239, 240, u32::MAX];
        assert_eq!(quarters.map(level), [65536, 32846, 6554, 67, 0, 0]);
        assert!((0..239).all(|quarters| level(quarters) > level(quarters + 1)));
    }

    #[test]
    fn names_fill_16_bytes_each() {
        let words = texts(&["ISTREAM1", "I2SOut"]);
        assert_eq!(words.len(), 8);
        assert_eq!(words[..4], [0x5254_5349, 0x314d_4145, 0, 0]);
        assert_eq!(words[5], u32::from_le_bytes(*b"ut\0\0"));
    }

    #[test]
    fn every_link_names_parts_of_the_chain() {
        let part = |name: &str| PARTS.iter().any(|part| part[1] == name);
        assert!(LINKS.iter().all(|[from, _, to, _]| part(from) && part(to)));
        // Each input has one source.
        let mut inputs = LINKS.map(|[_, _, to, pin]| (to, pin)).to_vec();
        inputs.sort_unstable();
        inputs.dedup();
        assert_eq!(inputs.len(), LINKS.len());
    }

    #[test]
    fn the_rate_is_found_behind_other_notes() {
        let mut notes = vec![7, 4, 1, 8, 5, 1, 2, DECODED, 32, 6, 44100, 0];
        assert_eq!(rate(&notes), Some(44100));
        notes.truncate(7);
        assert_eq!(rate(&notes), None);
        assert_eq!(rate(&[0; NOTES]), None);
    }

    #[test]
    fn a_note_that_is_not_complete_says_nothing() {
        assert_eq!(rate(&[DECODED, 32, 6]), None);
        assert_eq!(rate(&[7, u32::MAX, 1, 2, 3]), None);
        assert_eq!(rate(&[7]), None);
    }
}
