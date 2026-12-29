// SPDX-License-Identifier: GPL-2.0-or-later
//! The sound of a movie on its way to the two existing output paths. Both this chain and HDMI go
//! through the speaker effects and the normal output gates.
//!
//! The player sends plain stereo, or frames of compressed sound for a decoder of the firmware. Each
//! `Form` has its own decoder and setting. The one for plain sound plays every byte at full level,
//! and a frame would be a noise there, so `Audio::put` takes only the form for which the chain is
//! open. The other decoders stay silent with anything that is not theirs.
//!
//! The way to the outputs takes time, and so do the outputs themselves. `Movie` lets both begin while
//! the display is still busy with the first picture: `Audio::open` wakes the outputs, and `start`
//! sends the first sound to them. Nobody hears it before the movie's clock runs, see `play`.
use super::clock::Clock;
use super::filler::{fill, silence};
use super::movie::START;
use super::packets::{Cutter, packet};
use super::ring::Ring;
use super::unheard::Piece;
use super::{Turn, call, expect};
use crate::chip::Chip;
use crate::format::Format;
use crate::memory::Shared;
use crate::note;
use crate::sound::{DECODER, MIX, PLAIN_RATE, PLAYER, Sound, share, texts};
use lumo_line::cast::sound::{BLOCK, Code, Frame};
use std::borrow::Cow;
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

/// The first sound of an AAC timeline, before real samples reach
/// the queue. A seek leaves the output receiver warm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lead {
    Title,
    Seek,
}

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
    fn check(self, piece: &Piece) -> Result<()> {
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

/// The AAC decoder reads ahead by as much as three frame lengths.
/// Remember only the last header and timing while playing. On an
/// explicit end, four filled silent blocks cover the lookahead even
/// when each is only seven eighths of the last real frame. This never
/// changes the duration or sends padding into a format change.
struct Tail {
    head: [u8; 7],
    at: u64,
    rate: u32,
    size: usize,
}

impl Tail {
    fn after(frame: Option<Frame>, data: &[u8], at: u64) -> Option<Self> {
        let frame = frame?;
        if frame.code != Code::Aac || frame.samples != 1024 || frame.rate == 0 {
            return None;
        }
        Some(Self {
            head: *data.first_chunk()?,
            at,
            rate: frame.rate,
            size: data.len(),
        })
    }

    /// The first sound out of a cold optical receiver can disappear.
    /// On the TV 750 ms of silence before speech preserved the first
    /// word. Round up to whole blocks, with the last one adjacent to
    /// the first real sample. The movie still begins at START.
    fn prefix(&self, lead: Lead) -> Option<(u32, Vec<u8>)> {
        let zero = u64::from(START) * 90;
        if !matches!(self.rate, 44_100 | 48_000) || !(zero..=zero + 90 * 24).contains(&self.at) {
            return None;
        }
        let quiet = silence(self.head)?;
        let silent = fill(&quiet, 0);
        let rate = u64::from(self.rate);
        // The first 200 ms of a word were weak after a seek on
        // optical. A warm start kept the word with 208 ms. Allow
        // two more AAC blocks for a seek landing between packets.
        let minimum = match lead {
            Lead::Title => 750,
            Lead::Seek => 250,
        };
        let blocks = (rate * minimum).div_ceil(1024 * 1000);
        let time = |count| self.at.checked_sub(count * 1024 * 90_000 / rate);
        let begin = u32::try_from(time(blocks)? / 90).ok()?;
        let mut data = Vec::new();
        for i in (1..=blocks).rev() {
            data.extend(packet(&silent, time(i)?));
        }
        Some((begin, data))
    }

    fn padding(&self) -> Option<Vec<u8>> {
        let frame = silence(self.head)?;
        let silent = fill(&frame, self.size);
        let mut data = Vec::new();
        for i in 1..=4 {
            let ticks = self
                .at
                .checked_add(i * 1024 * 90_000 / u64::from(self.rate))?;
            if ticks >= 1 << 33 {
                return None;
            }
            data.extend(packet(&silent, ticks));
        }
        Some(data)
    }

    /// Try one atomic write per turn. A full queue can still drain while
    /// the movie runs. The tail belongs only to this decoder instance.
    fn finish(
        pending: &mut Option<Self>,
        complete: bool,
        send: impl FnOnce(&[u8]) -> Result<bool>,
    ) -> Result<()> {
        if !complete {
            return Ok(());
        }
        if let Some(data) = pending.as_ref().and_then(Self::padding)
            && !send(&data)?
        {
            return Ok(());
        }
        *pending = None;
        Ok(())
    }
}

pub(super) struct Audio {
    chip: Arc<Chip>,
    pub form: Form,
    // Keep the whole description alive as long as the processor can refer to it.
    description: Vec<Shared>,
    descriptor: Option<u32>,
    ring: Option<Ring>,
    /// How many bytes of sound the last packet in the queue has, for `fill`.
    last: usize,
    tail: Option<Tail>,
    /// Earlier than START only until the decoder starts for the first time.
    begins: Option<u32>,
    /// Plain sound that is not in the queue yet.
    cutter: Cutter,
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
            ring: None,
            last: 0,
            tail: None,
            begins: None,
            cutter: Cutter::default(),
            state: State::New,
        };
        let chip = &audio.chip;
        let answer = turn.call(chip, "Thal_AVStream_AudioNew", &[PLAYER, 0, 0])?;
        let &[at, 0] = answer.values() else {
            return Err(ErrorKind::InvalidData.into());
        };
        let head = chip.audio_descriptor(at)?;
        audio.descriptor = Some(at);
        audio.ring = Some(turn.run("mapping the queue for sound", || Ring::audio(head))?);
        turn.expect(chip, "Thal_Audio_Config", &setting, 0)?;
        turn.run("applying speaker protection", || {
            sound.prepare_player(form.format(), form.rate(), quieter);
            Ok(())
        })?;
        turn.check()?;
        sound.wake_player();
        Ok(audio)
    }

    /// Take the next piece, with its time on the movie's clock. No if the queue is full.
    pub fn put(&mut self, piece: &Piece, ticks: u64, lead: Option<Lead>) -> Result<bool> {
        self.form.check(piece)?;
        let Form::Coded(code, _) = self.form else {
            let (packets, left) = self.cutter.cut(&piece.data, ticks);
            let has_room = self.send(&packets)?;
            if has_room {
                self.cutter = left;
            }
            return Ok(has_room);
        };
        let sound = match code {
            Code::Aac => fill(&piece.data, self.last),
            _ => Cow::Borrowed(&piece.data[..]),
        };
        let tail = Tail::after(piece.frame, &sound, ticks);
        // The prefix and first real packet must both fit or neither
        // may enter the queue. Retry without changing the clock.
        let prefix = if self.last == 0 && self.state == State::New {
            lead.and_then(|lead| tail.as_ref()?.prefix(lead))
        } else {
            None
        };
        let mut data = packet(&sound, ticks);
        let start = prefix.map(|(start, mut quiet)| {
            quiet.append(&mut data);
            data = quiet;
            start
        });
        let has_room = self.send(&data)?;
        if has_room {
            if start.is_some() {
                self.begins = start;
            }
            self.last = sound.len();
            self.tail = tail;
        }
        Ok(has_room)
    }

    /// Flush partial PCM during a gap too. Only a finished track can
    /// supply lookahead for the last AAC block. Retry on the next turn.
    pub fn end(&mut self, complete: bool) -> Result<()> {
        Tail::finish(&mut self.tail, complete, |bytes| {
            self.ring
                .as_ref()
                .ok_or(ErrorKind::NotConnected)?
                .put(bytes)
        })?;
        if let Some(packet) = self.cutter.end()
            && self.send(&packet)?
        {
            self.cutter = Cutter::default();
        }
        Ok(())
    }

    fn send(&self, packets: &[u8]) -> Result<bool> {
        let ring = self.ring.as_ref().ok_or(ErrorKind::NotConnected)?;
        Ok(packets.is_empty() || ring.put(packets)?)
    }

    /// How many bytes of sound the processor has not played yet, and what it has skipped.
    pub fn waiting(&self) -> u32 {
        self.ring.as_ref().map_or(0, Ring::waiting)
    }

    /// Leave out what waits here for more sound and has a time before this one.
    pub fn forget(&mut self, ticks: u64) {
        self.cutter.forget(ticks);
    }

    /// The decoder checks timestamps as soon as it starts. The first
    /// picture is already held. Leave the clock at the first silent
    /// block, once, before starting the decoder. Never rewind on resume.
    pub fn prepare_clock(&mut self, clock: &Clock, turn: Turn) -> Result<()> {
        if let Some(at) = self.begins {
            clock.set(at, turn)?;
            self.begins = None;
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
    fn aac_lookahead_retries_once_per_turn_until_the_queue_has_room() {
        let frame = silence([0xff, 0xf1, 0x50, 0x80, 0, 0x1f, 0xfc]).unwrap();
        let tail = || Tail::after(Frame::read(&frame), &frame, 9000);
        let mut pending = tail();
        Tail::finish(&mut pending, false, |_| panic!("gap")).unwrap();
        let mut attempts = Vec::new();
        for has_room in [false, false, true] {
            Tail::finish(&mut pending, true, |data| {
                attempts.push(data.to_vec());
                Ok(has_room)
            })
            .unwrap();
            assert_eq!(pending.is_none(), has_room);
        }
        assert_eq!(attempts.len(), 3);
        assert!(!attempts[0].is_empty());
        assert!(attempts.windows(2).all(|x| x[0] == x[1]));
        Tail::finish(&mut pending, true, |_| panic!("duplicate")).unwrap();
        // Reopening the decoder feeds unheard frames into a fresh queue.
        let mut reopened = tail();
        Tail::finish(&mut reopened, true, |data| {
            assert_eq!(data, attempts[0]);
            Ok(true)
        })
        .unwrap();
        assert!(reopened.is_none());
    }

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
    fn aac_opening_joins_the_first_packet_without_moving_it() {
        for (form, rate, blocks) in [(0x4c, 48_000, 36), (0x50, 44_100, 33)] {
            let head = [0xff, 0xf1, form, 0x80, 0, 0x1f, 0xfc];
            let data = silence(head).unwrap();
            let frame = Frame::read(&data).unwrap();
            let first = u64::from(START) * 90;
            let mut tail = Tail::after(Some(frame), &data, first).unwrap();
            let (at, packets) = tail.prefix(Lead::Title).unwrap();
            assert!((750..=774).contains(&(START - at)));
            let mut rest = &packets[..];
            for i in (1..=blocks).rev() {
                let n = 6 + usize::from(u16::from_be_bytes([rest[4], rest[5]]));
                let sound = &rest[9 + usize::from(rest[8])..n];
                assert_eq!(Frame::read(sound), Some(frame));
                let time = first - i * 1024 * 90_000 / rate;
                assert_eq!(packet(sound, time), &rest[..n]);
                if i == blocks {
                    assert_eq!(u64::from(at), time / 90);
                }
                rest = &rest[n..];
            }
            assert!(rest.is_empty());
            assert!(packets.len() < 6 * 1024);
            let (warm, after_seek) = tail.prefix(Lead::Seek).unwrap();
            assert!((250..=274).contains(&(START - warm)));
            assert!(packets.ends_with(&after_seek));
            assert!(after_seek.len() < packets.len());
            tail.at += 1920;
            assert!(tail.prefix(Lead::Title).is_some());
            tail.at += 1920;
            assert!(tail.prefix(Lead::Title).is_none());
            tail.at = first;
            tail.rate = 24_000;
            assert!(tail.prefix(Lead::Title).is_none());
            tail.rate = 48_000;
            tail.head[1] &= !1;
            assert!(tail.prefix(Lead::Title).is_none());
        }
    }

    #[test]
    fn aac_lookahead_has_later_times_and_never_wraps() {
        let head = [0xff, 0xf1, 0x4c, 0x80, 0, 0x1f, 0xfc];
        let data = silence(head).unwrap();
        let frame = Frame::read(&data).unwrap();
        let mut tail = Tail::after(Some(frame), &data, 90_000).unwrap();
        tail.size = 1024;
        let data = tail.padding().unwrap();
        let mut rest = &data[..];
        for i in 1..=4 {
            let n = 6 + usize::from(u16::from_be_bytes([rest[4], rest[5]]));
            let sound = &rest[9 + usize::from(rest[8])..n];
            assert_eq!(Frame::read(sound), Some(frame));
            assert!(sound.len() >= 896);
            assert_eq!(packet(sound, 90_000 + i * 1920), &rest[..n]);
            rest = &rest[n..];
        }
        assert!(rest.is_empty());
        tail.at = (1 << 33) - 3 * 1920;
        assert!(tail.padding().is_none());
        assert!(Tail::after(None, &data, 0).is_none());
        for code in [Code::DolbyDigital, Code::DolbyDigitalPlus] {
            assert!(Tail::after(Some(Frame { code, ..frame }), &data, 0).is_none());
        }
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
