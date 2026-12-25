// SPDX-License-Identifier: GPL-2.0-or-later
//! The chain in the main processor that all sound passes through.
//!
//! It takes the sound of the chosen socket from the audio processor and gives it back
//! twice: with the effects for the speakers, and without them. The parts of the chain are
//! programs of the chip's own firmware, and Lumo says which ones and in which order.
//!
//! The chain is opened once after the TV was switched on. It and the effects stay as they
//! are even after this program has ended, so `open` sets all effects again. `protect` sets
//! the one that the speakers need. They must not play without it.
//!
//! `restart` chooses what the chain takes: plain sound or one of Dolby's formats. The decoder
//! for these mixes up to six channels into two. Plain sound and DTS that come to it stay
//! silent. Dolby Digital also goes past the decoder and leaves the chain as it arrived. With
//! the other formats nothing leaves there.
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
/// Takes the address of a request, see `Chain::set`.
const SET: Call = Call::sound("Thal_Audio_Set");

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
/// The number of the chain's setting for that decoder, and what Lumo wants from it.
const DECODER: u32 = 0x2896_f26a;
const MIX: [u32; 8] = [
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
    // It does not turn Dolby Digital Plus into Dolby Digital.
    0,
];
/// Words in which the chain leaves notes.
const NOTES: usize = 0x100;

/// The effects work on 256 samples at a time, which are 5.3 milliseconds, and take new
/// values only in between. Steps that follow faster would become one.
const PIECE: Duration = Duration::from_millis(6);

/// A request for an effect: which kind it is, the number of the setting, the address of
/// its value and, in the same piece of memory, the value itself.
const KIND: usize = 2;
const EFFECTS: u32 = 2;
const NUMBER: usize = 3;
const ADDRESS: usize = 4;
const VALUE: usize = 8;

pub struct Chain {
    chip: Arc<Chip>,
    /// The values of `STREAM` and `DECODER`.
    stream: Shared,
    mix: Shared,
    request: Shared,
}

impl Chain {
    /// Open the chain with these effects. It takes sound only after `restart`.
    pub fn open(chip: Arc<Chip>, effects: &[Effect]) -> Result<Self> {
        // An address of names that Lumo does not use. There is no answer after the first
        // time.
        chip.call(INIT, &[1, keep(share(&chip, &[0; 16])?)])?;
        let mut parts = texts(PARTS.as_flattened());
        parts.extend([0; 8]);
        let mut links = texts(LINKS.as_flattened());
        links.extend([0; 16]);
        let [parts, links, notes] =
            [&parts[..], &links, &[0; NOTES]].map(|list| share(&chip, list).map(keep));
        // It does nothing if the chain is open already.
        let open = [CHAIN, 0, parts?, links?, notes?, NOTES as u32 * 4];
        let [code, _] = ask(&chip, OPEN, &open)?;
        if code != 0 {
            return Err(Error::other(format!("the chain is refused with {code:#x}")));
        }
        let request = chip.shared(VALUE + high_pass::WORDS)?;
        request.set(KIND, EFFECTS);
        request.set(ADDRESS, request.address() + VALUE as u32 * 4);
        let stream = chip.shared(1)?;
        let mix = share(&chip, &MIX)?;
        let chain = Self {
            chip,
            stream,
            mix,
            request,
        };
        chain.set(effects);
        Ok(chain)
    }

    /// Take deep bass away from the speakers, see `high_pass`.
    pub fn protect(&self) -> Result<()> {
        self.send(high_pass::LIST, &high_pass::list())?;
        self.send(high_pass::ON, &[1])
    }

    /// Start the chain anew for this format, so that nothing from before is left in it.
    pub fn restart(&self, format: Format) {
        // It answers 1 if it was not running.
        report("chain", self.chip.call(STOP, &[CHAIN]));
        self.stream.set(0, format.is_compressed().into());
        for (setting, value) in [(STREAM, &self.stream), (DECODER, &self.mix)] {
            let order = [CHAIN, setting, value.address()];
            report("chain", self.chip.call(CONFIG, &order));
        }
        let decoder = if format.is_compressed() { DOLBY } else { PLAIN };
        report("start", self.call(START, &[CHAIN, decoder, 0]));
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

    /// Give a setting of the effects its value, one word or a list.
    fn send(&self, number: u32, value: &[u32]) -> Result<()> {
        self.request.set(NUMBER, number);
        for (i, word) in value.iter().enumerate() {
            self.request.set(VALUE + i, *word);
        }
        self.call(SET, &[self.request.address()])
    }

    fn call(&self, function: Call, values: &[u32]) -> Result<()> {
        match ask(&self.chip, function, values)? {
            [0, _] => Ok(()),
            [code, _] => Err(Error::other(format!("refused with {code:#x}"))),
        }
    }
}

/// Names of 16 bytes each.
fn texts(names: &[&str]) -> Vec<u32> {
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
}
