// SPDX-License-Identifier: GPL-2.0-or-later
//! The sound of a movie on its way to the two existing output paths. Both this chain and HDMI go
//! through the speaker effects and the normal output gates.
//!
//! The player sends plain stereo, or frames of compressed sound for a decoder of the firmware. Each
//! `Form` has its own decoder and setting. The one for plain sound plays every byte at full level,
//! and a frame would be a noise there, so only the form for which the chain is open may go into its
//! queue. The other decoders stay silent with anything that is not theirs. `sound_queue` has that
//! queue.
//!
//! The way to the outputs takes time, and so do the outputs themselves. `Movie` lets both begin while
//! the display is still busy with the first picture: `Audio::open` wakes the outputs, and `start`
//! sends the first sound to them. Nobody hears it before the movie's clock runs, see `play`.
use super::clock::Clock;
use super::movie::START;
use super::ring::Ring;
use super::sound_queue::{Lead, SoundQueue};
use super::unheard::Piece;
use super::{Turn, call, expect};
use crate::chip::Chip;
use crate::format::Format;
use crate::memory::Shared;
use crate::note;
use crate::sound::{DECODER, MIX, PLAIN_RATE, PLAYER, Sound, share, texts};
use lumo_line::cast::sound::{BLOCK, Code, Frame};
use std::io::{ErrorKind, Result};
use std::sync::Arc;
use std::time::{Duration, Instant};

const PARTS: [[&str; 2]; 7] = [
    ["PesParser", "packets"],
    ["AudioDecoder", "reader"],
    ["PostProcess", "effects"],
    ["OutputSwitch", "sender"],
    ["ISTREAM1", "speakers"],
    ["ISTREAM2", "sockets"],
    ["ISTREAM4", "untouched"],
];
/// Only a decoder has something to hand on as it arrived, see `Sound::route`.
const UNTOUCHED: usize = 1;
const LINKS: [[&str; 4]; 9] = [
    ["packets", "ReadBufferOpt", "reader", "RAW_ES"],
    ["packets", "GetPTS", "reader", "APTS"],
    ["reader", "PCMOUT", "effects", "ProcessIn"],
    ["effects", "ProcessOut", "sender", "OutputPCM"],
    ["effects", "BypassOut", "sender", "BypassPCM"],
    ["sender", "I2SOut", "speakers", "PCMIN"],
    ["sender", "BypassPCMOut", "sockets", "PCMIN"],
    ["reader", "RAWOUT", "sender", "OutputRAW"],
    ["sender", "SPDIFRAWOut", "untouched", "RAWIN"],
];
/// The links to and from that part.
const TO_UNTOUCHED: usize = 2;

/// From the start of the chain, the first sound needs up to 79 ms to the last output, in the emulator
/// with the TV's own firmware. If the movie's clock runs before that, so much of the sound is lost.
const ON_ITS_WAY: Duration = Duration::from_millis(80);

/// What the player gets, and so which decoder of the firmware it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Plain,
    /// With the samples per second that leave the decoder. The filter for the speakers depends on
    /// them, so another number is another form.
    Coded(Code, u32),
}

/// The firmware's number of a decoder, the number of its setting, and what Lumo wants from it.
struct Decoder {
    number: u32,
    setting: u32,
    values: [u32; 8],
}

impl Form {
    pub fn of(piece: &Piece) -> Self {
        piece.frame.map_or(Self::Plain, |frame| match frame.code {
            // This decoder brings everything to one rate, from 24 to 96 kHz in the emulator.
            Code::Aac => Self::Coded(frame.code, PLAIN_RATE),
            _ => Self::Coded(frame.code, frame.rate),
        })
    }

    fn rate(self) -> u32 {
        match self {
            Self::Plain => PLAIN_RATE,
            Self::Coded(_, rate) => rate,
        }
    }

    /// Nothing may reach a decoder that is meant for another one.
    pub fn check(self, piece: &Piece) -> Result<()> {
        match Self::of(piece) == self {
            true => Ok(()),
            false => Err(ErrorKind::InvalidInput.into()),
        }
    }

    fn decoder(self) -> Decoder {
        match self {
            // Channels, bits, samples per second and no special packing. Without them the processor
            // would wait for them until the TV starts again.
            Self::Plain => Decoder {
                number: 5,
                setting: 0xae03_aa58,
                values: [2, 16, PLAIN_RATE, 0, 0, 0, 0, 0],
            },
            Self::Coded(Code::Aac, _) => Decoder {
                number: 2,
                setting: 0xb387_ebb4,
                values: [
                    // The upper half: 1 mixes everything on the left into the left speaker and the
                    // same on the right, like the 2 in `MIX`.
                    1 | 1 << 16,
                    // The usual loudness for a room, and both sides of two languages.
                    0,
                    // What the sound says about evening out its quiet and loud parts, 100 percent
                    // of both.
                    100 | 100 << 16,
                    // No second program, and nothing but the first.
                    0,
                    0,
                    0,
                    0,
                    0,
                ],
            },
            Self::Coded(Code::DolbyDigital | Code::DolbyDigitalPlus, _) => Decoder {
                number: 0,
                setting: DECODER,
                values: MIX,
            },
        }
    }

    /// How much quieter this has to be if frames have to be so much quieter. Plain samples have the
    /// volume of Cast in them already.
    pub fn volume(self, quieter: u32) -> u32 {
        match self {
            Self::Plain => 0,
            Self::Coded(..) => quieter,
        }
    }

    /// The parts of the chain and the links between them.
    fn chain(self) -> (&'static [[&'static str; 2]], &'static [[&'static str; 4]]) {
        match self {
            Self::Plain => (
                &PARTS[..PARTS.len() - UNTOUCHED],
                &LINKS[..LINKS.len() - TO_UNTOUCHED],
            ),
            Self::Coded(..) => (&PARTS, &LINKS),
        }
    }

    /// What `Sound` calls it. Nothing that comes through a socket is AAC, and it always leaves as
    /// stereo.
    fn format(self) -> Format {
        match self {
            Self::Plain | Self::Coded(Code::Aac, _) => Format::Stereo,
            Self::Coded(Code::DolbyDigital, _) => Format::DolbyDigital,
            Self::Coded(Code::DolbyDigitalPlus, _) => Format::DolbyDigitalPlus,
        }
    }
}

/// The microseconds by which the firmware plays such a frame before its time. It was always the
/// same number of blocks, in the emulator with the TV's own firmware.
pub(super) fn early(frame: Option<Frame>) -> i64 {
    frame.map_or(0, |frame| match frame.code {
        Code::Aac => 0,
        Code::DolbyDigital => frame.time_of(5 * BLOCK),
        Code::DolbyDigitalPlus => frame.time_of(7 * BLOCK),
    })
}

pub(super) struct Audio {
    chip: Arc<Chip>,
    pub form: Form,
    // Keep the whole description alive as long as the processor can refer to it.
    description: Vec<Shared>,
    descriptor: Option<u32>,
    queue: SoundQueue,
    state: State,
}

/// What the chain does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Nothing so far.
    New,
    /// It runs, and its sound is at the last output from this time on. The outputs are still closed.
    Started(Instant),
    /// The same with open outputs.
    Heard(Instant),
    /// Time still owed to the chain when the pause was requested.
    Paused(Duration),
}

impl State {
    fn paused(self, now: Instant) -> Option<Self> {
        match self {
            Self::Started(ready) | Self::Heard(ready) => {
                Some(Self::Paused(ready.saturating_duration_since(now)))
            }
            Self::New | Self::Paused(_) => None,
        }
    }

    fn started(self, now: Instant) -> Self {
        let wait = match self {
            Self::Paused(left) => left,
            Self::New => ON_ITS_WAY,
            _ => return self,
        };
        Self::Started(now + wait)
    }
}

impl Audio {
    /// Take the outputs from HDMI, for sound of this form with so many quarter decibels less than its
    /// own level. The movie's clock has to be held.
    pub fn open(sound: &mut Sound, form: Form, quieter: u32, turn: Turn) -> Result<Self> {
        let chip = sound.player_chip()?;
        let (parts, links) = form.chain();
        let mut parts = texts(parts.as_flattened());
        let mut links = texts(links.as_flattened());
        // An empty part and an empty link mark the two ends.
        parts.extend([0; 8]);
        links.extend([0; 16]);
        let decoder = form.decoder();
        let (parts, links, notes, settings) = turn.run("allocating audio descriptions", || {
            Ok((
                share(&chip, &parts)?,
                share(&chip, &links)?,
                chip.shared(256)?,
                share(&chip, &decoder.values)?,
            ))
        })?;
        let open = [
            PLAYER,
            0,
            parts.address(),
            links.address(),
            notes.address(),
            1024,
        ];
        turn.expect(&chip, "Thal_Audio_Open", &open, 0)?;
        let setting = [PLAYER, decoder.setting, settings.address()];
        // A successful open, even a late one, must first acquire its
        // owner. Then any following deadline error goes through Drop.
        let mut audio = Self {
            chip,
            form,
            description: vec![parts, links, notes, settings],
            descriptor: None,
            queue: SoundQueue::new(form),
            state: State::New,
        };
        let chip = &audio.chip;
        let answer = turn.call(chip, "Thal_AVStream_AudioNew", &[PLAYER, 0, 0])?;
        let &[at, 0] = answer.values() else {
            return Err(ErrorKind::InvalidData.into());
        };
        let head = chip.audio_descriptor(at)?;
        audio.descriptor = Some(at);
        let ring = turn.run("mapping the queue for sound", || Ring::audio(head))?;
        audio.queue.open(ring);
        turn.expect(chip, "Thal_Audio_Config", &setting, 0)?;
        turn.run("applying speaker protection", || {
            sound.prepare_player(form.format(), form.rate(), quieter);
            Ok(())
        })?;
        turn.check()?;
        sound.wake_player();
        Ok(audio)
    }

    /// The queue, and `lead` as long as nothing of this sound has begun.
    pub fn queue(&mut self, lead: Option<Lead>) -> (&mut SoundQueue, Option<Lead>) {
        (&mut self.queue, lead.filter(|_| self.state == State::New))
    }

    /// See `SoundQueue::is_shut`.
    pub fn is_shut(&self) -> bool {
        self.queue.is_shut()
    }

    /// How many bytes of sound the processor has not played yet, and what it has skipped.
    pub fn waiting(&self) -> u32 {
        self.queue.waiting()
    }

    /// The decoder checks timestamps as soon as it starts. The first
    /// picture is already held. Leave the clock at the first silent
    /// block, once, before starting the decoder. Never rewind on resume.
    pub fn prepare_clock(&mut self, clock: &Clock, turn: Turn) -> Result<()> {
        if let Some(at) = self.queue.begins {
            clock.set(at, turn)?;
            self.queue.begins = None;
            note!("media: starting with {} ms of silence", START - at);
        }
        Ok(())
    }

    /// Send the first sound on its way to the outputs. The clock has to be held. The outputs keep the
    /// sound until it runs and are silent, so this can come long before `play`.
    pub fn start(&mut self, sound: &mut Sound, with_picture: bool, turn: Turn) -> Result<()> {
        if matches!(self.state, State::Heard(_) | State::Started(_)) {
            return Ok(());
        }
        turn.run("setting playback delay", || {
            sound.sync_player(with_picture);
            Ok(())
        })?;
        if matches!(self.state, State::Paused(_)) {
            turn.expect(&self.chip, "Thal_Audio_Resume", &[PLAYER], 0)?;
        } else {
            let start = [PLAYER, self.form.decoder().number, 0];
            turn.expect(&self.chip, "Thal_Audio_Start", &start, 0)?;
        }
        self.state = self.state.started(Instant::now());
        Ok(())
    }

    /// The clock starts after both the outputs and the first samples are ready.
    pub fn play(&mut self, sound: &mut Sound, with_picture: bool, turn: Turn) -> Result<()> {
        if matches!(self.state, State::Heard(_)) {
            return Ok(());
        }
        self.start(sound, with_picture, turn)?;
        // Keep outputs closed after a stale Start or Resume reply.
        turn.run("opening playback outputs", || {
            sound.player(true);
            Ok(())
        })?;
        if let State::Started(there) = self.state {
            self.state = State::Heard(there);
        }
        turn.check()
    }

    /// How long the first sound still needs to the outputs.
    pub fn takes(&self) -> Duration {
        match self.state {
            State::Started(there) | State::Heard(there) => {
                there.saturating_duration_since(Instant::now())
            }
            State::New | State::Paused(_) => Duration::ZERO,
        }
    }

    /// The clock has to be held already.
    pub fn pause(&mut self, turn: Turn) -> Result<()> {
        if let Some(paused) = self.state.paused(Instant::now()) {
            turn.expect(&self.chip, "Thal_Audio_Pause", &[PLAYER], 0)?;
            self.state = paused;
        }
        Ok(())
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        // These requests must still run when the triggering turn expired.
        if self.state != State::New {
            let _ = call(&self.chip, "Thal_Audio_Stop", &[PLAYER]);
        }
        if let Err(error) = expect(&self.chip, "Thal_Audio_Close", &[PLAYER], 0) {
            // The firmware could still have the addresses.
            for part in self.description.drain(..) {
                part.retain();
            }
            note!("media: sound close: {error}");
        } else if let Some(at) = self.descriptor
            && let Err(error) = expect(&self.chip, "Thal_AVStream_AudioFree", &[at, 0], 1)
        {
            note!("media: release sound: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::unheard::tests::{dolby, plain};
    use super::*;

    #[test]
    fn time_paused_cannot_pay_the_startup_delay() {
        let start = Instant::now();
        let resume = start + Duration::from_secs(20);
        let half = ON_ITS_WAY / 2;
        let opening = State::New.started(start);
        assert_eq!(opening, State::Started(start + ON_ITS_WAY));
        assert_eq!(State::New.paused(start), None);
        let paused = opening.paused(start + half).unwrap();
        assert_eq!(paused.paused(resume), None);
        let again = paused.started(resume);
        assert_eq!(again, State::Started(resume + half));
        assert_eq!(
            again.paused(resume + half / 2),
            Some(State::Paused(half / 2))
        );
        let audible = State::Heard(start + ON_ITS_WAY);
        assert_eq!(audible.paused(start), Some(State::Paused(ON_ITS_WAY)));
        let ready = audible.paused(resume).unwrap();
        assert_eq!(ready.started(resume), State::Started(resume));
    }

    #[test]
    fn only_plain_samples_get_to_the_decoder_that_plays_everything() {
        let (plain, dolby) = (plain(0, vec![1; 8]), dolby(0));
        assert_eq!(Form::of(&plain), Form::Plain);
        assert!(Form::Plain.check(&plain).is_ok() && Form::Plain.check(&dolby).is_err());
        let coded = Form::of(&dolby);
        assert!(coded.check(&dolby).is_ok() && coded.check(&plain).is_err());
        let aac = Form::Coded(Code::Aac, PLAIN_RATE);
        assert!(aac.check(&dolby).is_err());
        let numbers = |form: Form| (form.decoder().number, form.format());
        assert_eq!(numbers(Form::Plain), (5, Format::Stereo));
        assert_eq!(numbers(aac), (2, Format::Stereo));
        assert_eq!(numbers(coded), (0, Format::DolbyDigital));
        assert_eq!((early(None), early(dolby.frame)), (0, 26_666));
    }

    #[test]
    fn dolby_s_sound_with_another_rate_needs_another_filter_and_aac_never_does() {
        let form = |code, rate| {
            let samples = 1024;
            Form::of(&Piece {
                frame: Some(Frame {
                    code,
                    rate,
                    samples,
                }),
                ..plain(0, vec![1; 8])
            })
        };
        let rates = [24_000, 44_100, 48_000];
        assert_eq!(rates.map(|rate| form(Code::Aac, rate).rate()), [48_000; 3]);
        assert_eq!(form(Code::Aac, 44_100), form(Code::Aac, 48_000));
        for code in [Code::DolbyDigital, Code::DolbyDigitalPlus] {
            assert_eq!(form(code, 44_100).rate(), 44_100);
            assert_ne!(form(code, 44_100), form(code, 48_000));
        }
    }

    #[test]
    fn every_link_names_parts_of_the_chain() {
        let aac = Form::Coded(Code::Aac, PLAIN_RATE);
        for (form, untouched) in [(Form::Plain, false), (aac, true)] {
            let (parts, links) = form.chain();
            let part = |name: &str| parts.iter().any(|part| part[1] == name);
            assert!(links.iter().all(|[from, _, to, _]| part(from) && part(to)));
            assert!(parts.iter().all(|[_, name]| {
                let mut ends = links.iter().flat_map(|[from, _, to, _]| [from, to]);
                ends.any(|end| end == name)
            }));
            assert_eq!(part("untouched"), untouched);
        }
    }
}
