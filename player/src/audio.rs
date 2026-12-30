// SPDX-License-Identifier: GPL-2.0-or-later
//! The same reader for a USB file and an original on a music server.
//! Keep AAC on the TV's decoder. Only recognized audio files become stereo here.
mod input;
mod opus;
#[cfg(test)]
mod tests;
// Use the same low-pass filter as our Cast receiver. Only the receiver
// needs to carry a filter across a change to another stream.
#[path = "../../cast/src/media/rate.rs"]
#[allow(dead_code)]
mod rate;
use crate::library::File;
use crate::library::{PATIENCE, Song};
use crate::wire::Client;
use rate::Rate;
use std::io::{Cursor, Error, ErrorKind, Read, Result, Seek, SeekFrom};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use symphonia::core::codecs::audio::{AudioDecoder, well_known::CODEC_ID_FLAC};
use symphonia::core::errors::Error as Decode;
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::units::{TimeBase, Timestamp};
use symphonia::default::{
    formats::{FlacReader, MpaReader, WavReader},
    get_codecs,
};

fn bad() -> Error {
    ErrorKind::InvalidData.into()
}

// A decoder may turn a failed range request into a format error, or
// even treat it as EOF. Remember the first failure at the actual read.
// A short, completely received file instead ends with an ordinary Ok(0).
struct Original {
    file: crate::wire::File,
    failure: Weak<OnceLock<Error>>,
}

impl Read for Original {
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        self.file.read(out).map_err(|error| {
            let Some(failure) = self.failure.upgrade() else {
                return error;
            };
            let kind = error.kind();
            let _ = failure.set(error);
            kind.into()
        })
    }
}

impl Seek for Original {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
        // wire::File performs the range request on the next read.
        self.file.seek(to)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Music {
    Adts,
    M4a,
    Mp3,
    Flac,
    Opus,
    Wave,
}

impl Music {
    pub(super) fn kind(ext: &str) -> Option<Self> {
        match ext {
            "aac" | "adts" => Some(Self::Adts),
            "m4a" => Some(Self::M4a),
            "mp3" => Some(Self::Mp3),
            "flac" => Some(Self::Flac),
            "ogg" | "oga" | "opus" => Some(Self::Opus),
            "wav" | "wave" => Some(Self::Wave),
            _ => None,
        }
    }

    pub(crate) fn server(ext: &str) -> Option<Self> {
        Self::kind(&ext.to_ascii_lowercase()).filter(|kind| !matches!(kind, Self::Wave))
    }

    /// The server may know how to play a file our reader rejected.
    /// Never retry a failed request or extend the opening deadline.
    pub(crate) fn original(
        self,
        client: &Client,
        path: &str,
        until: Instant,
        from: Duration,
    ) -> Result<Option<Song>> {
        // Accurate Layer III seeks read every preceding frame. Even a
        // 320 kb/s file costs only 1.2 MB up to 30 s. Beyond that ask
        // the server for the exact time instead of guessing a byte offset.
        if matches!(self, Self::Mp3) && from > Duration::from_secs(30) {
            return Ok(None);
        }
        let input = client.file(path, until)?;
        let song = input.index(until, |file, length| {
            let failure = Arc::new(OnceLock::new());
            let original = Original {
                file,
                failure: Arc::downgrade(&failure),
            };
            let result = self.open(original, length, from);
            if let Some(error) = Arc::into_inner(failure).ok_or_else(bad)?.into_inner() {
                return Err(error);
            }
            match result {
                Ok(song) => Ok(Some(song)),
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::InvalidData
                            | ErrorKind::InvalidInput
                            | ErrorKind::Unsupported
                            | ErrorKind::UnexpectedEof
                    ) =>
                {
                    Ok(None)
                }
                Err(e) => Err(e),
            }
        })?;
        if song.is_some() {
            // The queue may open its next song before the previous one ends.
            let codec = match self {
                Self::Flac => "FLAC",
                Self::Opus => "Opus",
                Self::Mp3 => "MP3",
                Self::Adts | Self::M4a => "AAC",
                Self::Wave => "WAV",
            };
            eprintln!("song opened: original {codec}");
        }
        Ok(song)
    }

    pub(super) fn open(
        self,
        file: impl File + Sync + 'static,
        length: u64,
        from: Duration,
    ) -> Result<Song> {
        match self {
            // The ADTS reader counts from the beginning on a jump.
            Self::Adts => return input::adts(file, length),
            Self::M4a => return crate::mp4::song::open(Box::new(file), length, from),
            _ => (),
        }
        let input = input::Input::open(file, length, self)?;
        let until = input.until.clone();
        let file = MediaSourceStream::new(Box::new(input), Default::default());
        let options = Default::default();
        if matches!(self, Self::Opus) {
            let ogg = symphonia::default::formats::OggReader::try_new(file, options)
                .map_err(|_| bad())?;
            return opus::song(Box::new(ogg), from, until);
        }
        let format: Box<dyn FormatReader> = match self {
            Self::Mp3 => Box::new(MpaReader::try_new(file, options).map_err(|_| bad())?),
            Self::Flac => Box::new(FlacReader::try_new(file, options).map_err(|_| bad())?),
            Self::Wave => Box::new(WavReader::try_new(file, options).map_err(|_| bad())?),
            _ => return Err(bad()),
        };
        // Validate and keep the first decoded samples while a server
        // can still supply a converted copy. Later reads cannot switch.
        let mut stream = Stereo::open(format, from, until)?;
        if !stream.fill()? {
            return Err(bad());
        }
        Ok(Song {
            stream: Box::new(stream),
            from,
            decoded: true,
        })
    }
}

impl Song {
    pub(crate) fn converted(stream: Box<dyn Read + Send>, from: Duration) -> Self {
        eprintln!("song opened: converted AAC");
        Self::aac(stream, from)
    }
}

// The centre of the sinc window in rate.rs trails a live stream
// by 24 source pairs, widened at rates above 48 kHz. With a file we
// can remove that delay and finish the last pairs after reaching EOF.
struct Filter {
    rate: Rate,
    skip: usize,
    tail: usize,
}

fn put(bytes: &mut Vec<u8>, pair: [f32; 2]) {
    for sample in pair {
        let value = (sample * 32768.).round() as i16;
        bytes.extend(value.to_le_bytes());
    }
}

impl Filter {
    fn new(rate: u32) -> Self {
        let half = (24 * rate.max(48_000)).div_ceil(48_000);
        // Start on a whole 48 kHz pair. For the 44.1 kHz family
        // there is an exact meeting every 147 input pairs. Without
        // this alignment, rounding a 24.49 pair delay at 88.2 kHz
        // leaves the last input much nearer the first absent output.
        // For an unusual rate fall back to the nearest output pair.
        let span = (half..half + 147)
            .find(|n| (n * 48_000).is_multiple_of(rate))
            .unwrap_or(half);
        let mut skip = (span * 48_000 + rate / 2) / rate;
        let mut filter = Rate::new(rate);
        filter.convert(std::iter::repeat_n([0.; 2], (span - half) as usize), |_| {
            skip -= 1
        });
        Self {
            rate: filter,
            skip: skip as usize,
            tail: half as usize,
        }
    }

    fn convert(&mut self, pairs: impl Iterator<Item = [f32; 2]>, bytes: &mut Vec<u8>) {
        self.rate.convert(pairs, |pair| {
            if self.skip == 0 {
                put(bytes, pair);
            } else {
                self.skip -= 1;
            }
        });
    }

    fn finish(mut self, bytes: &mut Vec<u8>) {
        self.convert(std::iter::repeat_n([0.; 2], self.tail), bytes);
    }
}

struct Stereo {
    format: Box<dyn FormatReader>,
    until: Arc<Mutex<Instant>>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    channels: usize,
    rate: u32,
    filter: Option<Filter>,
    start: i64,
    // Count missing source samples, before conversion. None until the
    // first usable sound, when the server can still offer another copy.
    missing: Option<u64>,
    next_flac: Option<i64>,
    scratch: Vec<f32>,
    ready: Cursor<Vec<u8>>,
}

impl Stereo {
    fn open(
        mut format: Box<dyn FormatReader>,
        from: Duration,
        until: Arc<Mutex<Instant>>,
    ) -> Result<Self> {
        let track = format.default_track(TrackType::Audio).ok_or_else(bad)?;
        let id = track.id;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(bad)?;
        let rate = params.sample_rate.ok_or_else(bad)?;
        let channels = params.channels.as_ref().ok_or_else(bad)?.count();
        // A time unit must be one sample. At most a full FLAC block
        // of two channels in memory, even while opening the next song.
        if !(8_000..=96_000).contains(&rate) || !(1..=2).contains(&channels) {
            return Err(ErrorKind::Unsupported.into());
        }
        if track.time_base != TimeBase::try_from_recip(rate)
            || params.max_frames_per_packet.is_some_and(|n| n > 65_535)
        {
            return Err(bad());
        }
        let flac = params.codec == CODEC_ID_FLAC;
        let decoder = get_codecs()
            .make_audio_decoder(params, &Default::default())
            .map_err(|_| bad())?;
        let start =
            i64::try_from(from.as_nanos() * u128::from(rate) / 1_000_000_000).map_err(|_| bad())?;
        // Give a Layer III decoder several complete frames for its bit
        // reservoir and overlap before the requested sample.
        if start > 8192 {
            let to = SeekTo::Timestamp {
                ts: Timestamp::new(start - 8192),
                track_id: id,
            };
            let found = format.seek(SeekMode::Accurate, to).map_err(|_| bad())?;
            if found.track_id != id || found.actual_ts.get() > start {
                return Err(bad());
            }
        }
        Ok(Self {
            format,
            until,
            decoder,
            track: id,
            channels,
            rate,
            start,
            missing: None,
            next_flac: flac.then_some(start),
            filter: (rate != 48_000).then(|| Filter::new(rate)),
            scratch: Vec::new(),
            ready: Cursor::default(),
        })
    }

    fn fill(&mut self) -> Result<bool> {
        let until = Instant::now() + PATIENCE;
        *self.until.lock().map_err(|_| bad())? = until;
        while Instant::now() < until {
            self.ready.set_position(0);
            let bytes = self.ready.get_mut();
            bytes.clear();
            let Some(packet) = self.format.next_packet().map_err(|_| bad())? else {
                if let Some(filter) = self.filter.take() {
                    filter.finish(bytes);
                }
                return Ok(!bytes.is_empty());
            };
            if packet.track_id != self.track || packet.data.len() > 1 << 20 {
                return Err(bad());
            }
            // Gapless MP3 decoding removes negative time and end padding.
            // Skip only the remaining samples before a seek.
            let first = packet.pts.get().max(0);
            let skip = self.start.saturating_sub(first).max(0) as u64;
            let (frames, rejected) = match self.decoder.decode(&packet) {
                Ok(audio) => {
                    if audio.spec().rate() != self.rate
                        || audio.spec().channels().count() != self.channels
                        || audio.frames() > 65_535
                    {
                        return Err(bad());
                    }
                    if skip >= audio.frames() as u64 {
                        continue;
                    }
                    self.scratch.resize(audio.samples_interleaved(), 0.0);
                    audio.copy_to_slice_interleaved(&mut self.scratch);
                    if !self.scratch.iter().all(|value| value.is_finite()) {
                        return Err(bad());
                    }
                    (audio.frames() as u64, false)
                }
                // Only a malformed packet is recoverable. Never hide a
                // read failure, a demuxer error or a change of format.
                Err(Decode::DecodeError(_)) if self.missing.is_some() => {
                    // In Symphonia 0.6.1 the MP3 packet duration includes
                    // the last frame's padding. Negative time is past.
                    let frames = packet.dur.get().saturating_sub(packet.trim_end.get());
                    if !(1..=65_535).contains(&frames) || skip != 0 {
                        return Err(bad());
                    }
                    // A damaged Layer III frame may have left old bits
                    // in the reservoir. Start the next frame cleanly.
                    self.decoder.reset();
                    self.scratch.clear();
                    (frames, true)
                }
                Err(_) => return Err(bad()),
            };
            let mut silence = if rejected { frames } else { 0 };
            if let Some(next) = &mut self.next_flac {
                // The FLAC parser silently skips frames with a bad CRC.
                // Only a following timestamp can establish such a gap.
                silence += first.saturating_sub(*next).max(0) as u64;
                *next = first.checked_add(frames as i64).ok_or_else(bad)?;
            }
            if silence > 0 {
                let missing = self.missing.as_mut().ok_or_else(bad)?;
                *missing += silence;
                if *missing >= u64::from(self.rate) {
                    return Err(bad());
                }
            }
            let samples = self
                .scratch
                .chunks_exact(self.channels)
                .skip(skip as usize)
                .map(|frame| [frame[0], frame[self.channels - 1]]);
            let pairs = std::iter::repeat_n([0.; 2], silence as usize).chain(samples);
            if let Some(filter) = &mut self.filter {
                filter.convert(pairs, bytes);
            } else {
                pairs.for_each(|p| put(bytes, p));
            }
            if !bytes.is_empty() {
                if !rejected {
                    self.missing = Some(0);
                }
                return Ok(true);
            }
        }
        Err(ErrorKind::TimedOut.into())
    }
}

impl Read for Stereo {
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        if !out.is_empty()
            && self.ready.position() == self.ready.get_ref().len() as u64
            && !self.fill()?
        {
            return Ok(0);
        }
        self.ready.read(out)
    }
}
