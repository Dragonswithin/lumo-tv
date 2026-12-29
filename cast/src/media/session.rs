// SPDX-License-Identifier: GPL-2.0-or-later
//! One connection on the media thread. A new movie or a seek takes the place
//! of the old one. Completions are posted on that same thread. No worker and
//! no sleeping inside the receiver's PushBuffer.
use super::audio::Audio;
use super::lead::{self, REFERENCES, Sent};
use super::output::{self, Shared};
use super::video::{Pieces, Video};
use super::waits::Waits;
use super::{Delay, FAILED, PENDING, SUCCESS, This};
use crate::directfb::HEAVY;
use crate::say;
use lumo_line::cast::media::{FIRST_PICTURES, IN_FLIGHT, Kind, Link, Message, SOUND};
use lumo_line::cast::seal::{KeyName, Seal};
use lumo_line::cast::sound::{self, Frame, SILENT};
use lumo_line::cast::video::Code;
use std::borrow::Cow;
use std::cell::RefMut;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// How long the base may say nothing. It ends a movie by itself when its chips are late for two
/// seconds, and says so.
const TIMEOUT: Duration = Duration::from_secs(4);
/// While root has this file in the receiver's home folder, see `Session::by_itself`. The folder is new
/// at each start of the receiver, and `/proc/PID/root` leads to it from outside.
const BY_ITSELF: &str = "/data/chrome/aac-by-itself";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Track {
    Sound,
    Picture,
}
const TRACKS: [Track; 2] = [Track::Sound, Track::Picture];

pub(super) enum Notice {
    Complete(i32),
    End,
    Error,
    Size([i32; 2]),
    /// The time of this key is over.
    Expired(KeyName),
}

#[derive(Default)]
struct Stream {
    delegate: This,
    bytes: u64,
    frames: u64,
    /// Those that nobody has seen, as far as the TV's own decoder has them.
    left_out: u64,
    /// The latest pictures. Sound does not need this.
    sent: Sent,
    next_sound: i64,
    /// Until a decoded packet arrives, next_sound is just the requested seek position.
    received_pcm: bool,
    sixths: u64,
    until: i64,
    pending: bool,
    /// The TV's own decoder has it. The socket alone limits the pictures.
    outside: bool,
    /// It had this stream and left it to the player.
    returned: bool,
    /// It keeps the stream, so the player needs no bytes of the pictures.
    settled: bool,
    granted: u64,
    credit_since: Option<Instant>,
    ending: bool,
    drained: bool,
    waiting: Option<Instant>,
    ended: bool,
}

impl Stream {
    /// The decoder can start before a seek and leave later packets unmarked.
    /// Advance through every pair, even if none reach the playback queue.
    /// Return the time of the first retained pair and the byte count to skip.
    fn sound_span(&mut self, pts: i64, pairs: usize, origin: i64) -> (i64, usize) {
        let (start, carry) = if pts == i64::MIN {
            (self.next_sound, self.sixths)
        } else {
            (pts, 0)
        };
        // At 48 kHz each pair spans 125 sixths of a microsecond. Use that
        // same precision at the cut to avoid losing a pair between packets.
        self.received_pcm = true;
        let ticks = pairs as u64 * 125 + carry;
        self.next_sound = start.saturating_add((ticks / 6) as i64);
        self.sixths = ticks % 6;
        let skip = if start < origin {
            let before = origin.abs_diff(start).saturating_mul(6) - carry;
            before.div_ceil(125).min(pairs as u64)
        } else {
            0
        };
        let first = start.saturating_add(((skip * 125 + carry) / 6) as i64);
        (first, skip as usize * 4)
    }

    /// The time of a frame of compressed sound. It cannot be cut where a movie begins.
    fn frame_start(&mut self, pts: i64, frame: Frame) -> i64 {
        let start = if pts == i64::MIN {
            self.next_sound
        } else {
            pts
        };
        self.next_sound = start.saturating_add(frame.span());
        self.sixths = 0;
        start
    }

    /// The receiver gives presentation times without durations and can
    /// submit B-pictures out of order. Use the median display interval so
    /// one gap near the end does not add another gap to the movie. Fewer
    /// than three intervals cannot identify an outlier, so use the latest.
    fn picture_end(&self, origin: i64) -> i64 {
        let mut times = [0; REFERENCES];
        let mut count = 0;
        for (to, time) in times.iter_mut().zip(self.sent.times()) {
            *to = time;
            count += 1;
        }
        times[..count].sort_unstable();
        let mut intervals = [0; REFERENCES];
        let mut used = 0;
        let mut newer = self.until;
        for &older in times[..count].iter().rev() {
            if older >= origin && older < newer {
                intervals[used] = newer.saturating_sub(older);
                used += 1;
                newer = older;
            }
        }
        let interval = match used {
            0 => 16_667, // One refresh for a single new picture after a seek.
            1 | 2 => intervals[0],
            _ => {
                intervals[..used].sort_unstable();
                intervals[used / 2]
            }
        };
        self.until.saturating_add(interval)
    }

    /// Whether these are enough pictures for now, see `lead`.
    fn are_ahead(&self, origin: i64, clock: i64) -> bool {
        if self.outside {
            self.sent.is_enough_outside(self.until, clock)
        } else {
            self.sent.is_enough(self.until, clock, clock <= origin)
        }
    }

    /// The player waits for another count before the next picture.
    fn is_out_of_credit(&self) -> bool {
        !self.outside && self.frames >= self.granted
    }

    /// The TV's own decoder has taken the stream, or it has left it to the player. That has all
    /// pictures so far then, and counts them from the first one again.
    fn route(&mut self, outside: bool) -> Result<()> {
        if self.frames == 0 || self.returned || self.settled || self.outside && outside {
            return Err(ErrorKind::InvalidData.into());
        }
        self.outside = outside;
        self.returned = !outside;
        if self.returned {
            self.granted = self.granted.max(self.frames);
        }
        self.credit_since = None;
        Ok(())
    }

    /// Whether the next picture has to wait.
    fn is_full(&self, origin: i64, clock: i64) -> bool {
        self.is_out_of_credit() || self.are_ahead(origin, clock)
    }

    fn credit(&mut self, count: i64) -> Result<()> {
        let count = u64::try_from(count).map_err(|_| ErrorKind::InvalidData)?;
        if self.returned && count <= self.granted {
            return Ok(());
        }
        if self.outside
            || count <= self.granted
            || count > self.frames.saturating_add(IN_FLIGHT)
            || self.drained
        {
            return Err(ErrorKind::InvalidData.into());
        }
        self.granted = count;
        self.credit_since = None;
        Ok(())
    }

    /// Neither new sound nor a ticking clock proves the video worker is
    /// alive. Count only time when another picture would otherwise fit.
    fn check_credit(&mut self, held: bool, origin: i64, clock: Option<i64>) -> Result<()> {
        if held
            || !self.pending
            || !self.is_out_of_credit()
            || clock.is_some_and(|pts| self.are_ahead(origin, pts))
        {
            self.credit_since = None;
        } else if self.credit_since.get_or_insert_with(Instant::now).elapsed() > TIMEOUT {
            let error = "the player takes no picture";
            return Err(Error::new(ErrorKind::TimedOut, error));
        }
        Ok(())
    }
}

/// How far below full level this is, in quarter decibels.
fn quieter(gain: f32) -> i64 {
    let quarters = -80.0 * gain.max(0.0).log10();
    quarters.round().clamp(0.0, SILENT as f32) as i64
}

// The fields are 32 bits on the TV and 64 on the host.
fn microseconds(seconds: impl Into<i64>, nanos: impl Into<i64>) -> i64 {
    seconds.into() * 1_000_000 + nanos.into() / 1000
}

pub(super) struct Session {
    output: Option<Shared>,
    pub runner: This,
    pub number: u32,
    /// The number of its latest stream, also after the end of that.
    last: u32,
    /// The number of its first one, or 0. All later ones are the same movie after a seek.
    first: u32,
    pub scheduled: bool,
    pub audio: Option<Audio>,
    pub video: Option<Video>,
    content: i32,
    volume: f32,
    /// What the base has last heard of it for this stream, see `Kind::Volume`.
    told: i64,
    streams: [Stream; 2],
    clock: Option<i64>,
    origin: i64,
    paused: bool,
    // Only an explicit pause or input change suspends the drain deadline.
    held: bool,
    failed: bool,
    /// After one sealed frame the decoder cannot infer that a
    /// subsequent packet without a seal is clear. It may be a retry.
    pub expects_checked_sound: bool,
    size: Option<[u16; 2]>,
    resized: bool,
    /// The key of a protected movie whose time is over, until the receiver has heard of it.
    expired: Option<KeyName>,
    /// The receiver has stopped its stream and not started another one yet.
    has_let_go: bool,
    /// The time of the sound that it may still have been decoding then, see `is_late`.
    late: Option<i64>,
    reply: Instant,
    waits: Waits,
}

impl Session {
    pub fn new(runner: This, content: i32) -> Self {
        Self {
            output: if cfg!(test) { None } else { output::shared() },
            runner,
            number: 0,
            last: 0,
            first: 0,
            scheduled: false,
            audio: None,
            video: None,
            content,
            volume: 1.0,
            told: 0,
            streams: Default::default(),
            clock: None,
            origin: 0,
            paused: false,
            held: false,
            failed: false,
            expects_checked_sound: false,
            size: None,
            resized: false,
            expired: None,
            has_let_go: false,
            late: None,
            reply: Instant::now(),
            waits: Waits::default(),
        }
    }

    #[cfg(test)]
    pub fn connect(&mut self, link: Link) -> Shared {
        self.output.insert(output::Output::new(link)).clone()
    }

    pub fn available(&self) -> bool {
        self.output.is_some() && !self.runner.is_null()
    }

    pub fn delegate(&self, track: Track) -> This {
        self.streams[track as usize].delegate
    }

    pub fn listen(&mut self, track: Track, delegate: This) {
        self.streams[track as usize].delegate = delegate;
    }

    pub fn volume(&mut self, level: f32) -> bool {
        if !(0.0..=1.0).contains(&level) {
            return false;
        }
        self.volume = level;
        true
    }

    /// Whether the pictures come encrypted.
    pub fn is_protected(&self) -> bool {
        self.video.as_ref().is_some_and(Video::is_protected)
    }

    /// What the next pictures are. The base opens its decoder once for the code of a stream, and the
    /// way through the sealed part, so another code or a protected movie needs another stream. One
    /// that began without any word about pictures can only get H.264 in the clear, as the base
    /// expects it then.
    pub fn describe(&mut self, video: Video) -> bool {
        let code = self.video.as_ref().map_or(Code::H264, Video::code);
        let is_other = video.code() != code || video.is_protected() != self.is_protected();
        if self.number != 0 && is_other {
            return false;
        }
        self.video = Some(video);
        true
    }

    pub fn start(&mut self, pts: i64) -> bool {
        if self.number != 0 || !self.available() || pts == i64::MIN {
            return false;
        }
        let mut out = self.output.as_ref().unwrap().borrow_mut();
        let number = out.number.wrapping_add(1).max(1);
        if out.link.start(number, pts).is_err() {
            return false;
        }
        let first = if self.first == 0 { number } else { self.first };
        if let Some(video) = &self.video {
            // A sound that comes first can wait for them.
            let expect = Message::of_code_since(number, first, video.code());
            let expect = match video.is_protected() {
                true => expect.sealed(),
                false => expect,
            };
            let place = out.area.map(|area| Message::of_area(number, area));
            let mut messages = [Some(expect), place].into_iter().flatten();
            if messages.any(|message| out.link.send(&message).is_err()) {
                return false;
            }
        }
        out.number = number;
        self.number = number;
        self.last = number;
        self.told = 0;
        self.first = first;
        self.origin = pts;
        self.paused = false;
        self.held = false;
        self.failed = false;
        self.expects_checked_sound = false;
        self.size = None;
        self.resized = false;
        self.expired = None;
        self.has_let_go = false;
        self.clock = None;
        self.reply = Instant::now();
        if let Some(audio) = &mut self.audio {
            audio.reset();
        }
        if let Some(video) = &mut self.video {
            video.reset();
        }
        for stream in &mut self.streams {
            *stream = Stream {
                delegate: stream.delegate,
                granted: FIRST_PICTURES,
                next_sound: pts,
                until: pts,
                ..Stream::default()
            };
        }
        true
    }

    /// The connection, as long as no other movie has taken it.
    fn link(&self) -> Result<RefMut<'_, Link>> {
        let out = self.output.as_ref().ok_or(ErrorKind::NotConnected)?;
        let out = out.borrow_mut();
        if self.number == 0 || out.number != self.number {
            return Err(ErrorKind::NotConnected.into());
        }
        Ok(RefMut::map(out, |out| &mut out.link))
    }

    fn send(&self, message: Message) -> Result<bool> {
        self.link()?.send(&message)
    }

    fn message(&self, kind: Kind, pts: i64, data: Vec<u8>) -> Message {
        Message {
            data,
            ..Message::new(self.number, kind, pts)
        }
    }

    /// Most pictures go through the memory. But the player needs the bytes of H.264: it keeps them for
    /// FFmpeg until the first picture has come out of the TV's decoder. FFmpeg never gets a protected
    /// movie.
    fn send_picture(
        &self,
        mut message: Message,
        [sets, picture]: &Pieces,
        seal: Option<Seal>,
    ) -> Result<bool> {
        message.is_sealed = seal.is_some();
        let seal = seal.map_or_else(Vec::new, |mut seal| {
            seal.add_before(sets.len());
            seal.to_bytes()
        });
        let pieces = [&sets[..], picture, &seal];
        let code = self.video.as_ref().map(Video::code);
        let is_settled = self.streams[Track::Picture as usize].settled || self.is_protected();
        if is_settled || code.is_some_and(|code| code != Code::H264) {
            return self.link()?.send_parts(message, &pieces);
        }
        self.send(Message {
            data: pieces.concat(),
            ..message
        })
    }

    /// Sound of any length. A message has room for a quarter of a second, but slow speech and FLAC
    /// can come in longer packets.
    fn send_sound(&self, pts: i64, bytes: &[u8]) -> Result<bool> {
        let mut written = true;
        for (quarter, part) in (0..).zip(bytes.chunks(SOUND)) {
            let pts = pts.saturating_add(quarter * 250_000);
            written = self.send(self.message(Kind::Sound, pts, part.to_vec()))?;
        }
        Ok(written)
    }

    /// Plain samples go out with Cast's volume in them. The level of a frame cannot be changed here.
    fn tell_volume(&mut self) -> Result<()> {
        let level = quieter(self.volume * crate::gain(self.content));
        if level != self.told {
            self.send(Message::new(self.number, Kind::Volume, level))?;
            self.told = level;
        }
        Ok(())
    }

    /// Whether the receiver has to decode stereo in AAC itself. Root can want that, to compare the two
    /// ways. Or there was a rare kind of AAC that the TV does not take. That is not to be seen before
    /// the first frame, and it ends the film, but at the next try it plays.
    pub fn by_itself(&self) -> bool {
        let output = self.output.as_ref();
        Path::new(BY_ITSELF).exists() || output.is_some_and(|out| out.borrow().has_refused_aac)
    }

    /// The receiver has decoded the sound of a protected film itself, which only gives a noise. The film
    /// ends. At the next try, its sound goes to the TV if a rare kind of AAC was all that kept it away.
    pub fn lost_sound(&mut self) {
        self.failed = true;
        say("the sound of a protected film was not for the TV");
        if let Some(output) = &self.output {
            output.borrow_mut().has_refused_aac = false;
        }
    }

    /// The receiver has no use for this backend anymore. Another one can already play.
    pub fn leave(&mut self) {
        self.stop();
        if let Some(output) = &self.output {
            let mut out = output.borrow_mut();
            // It can also be from before the last seek.
            if (self.first..=self.last).contains(&out.composed) {
                out.set_composed(0);
            }
            if out.number == self.last {
                HEAVY.store(false, Relaxed);
            }
        }
    }

    pub fn stop(&mut self) {
        if self.number != 0 {
            // Only the current backend can end this stream. A late destruction
            // of an older backend must leave the new movie alone.
            if let Some(output) = &self.output {
                let mut out = output.borrow_mut();
                if out.number == self.number {
                    out.link.finish(self.number);
                }
            }
            self.number = 0;
            self.scheduled = false;
            self.clock = None;
        }
    }

    /// The receiver stops the stream, for a seek or for good.
    pub fn let_go(&mut self) {
        let sound = &self.streams[Track::Sound as usize];
        if self.number != 0 {
            if !matches!(self.audio, Some(Audio::Plain(_))) || sound.pending || sound.ending {
                self.late = None;
            } else if sound.received_pcm {
                self.late = Some(sound.next_sound);
            }
            // A second seek with no intermediate samples can still have the
            // first seek's packet on its way. Keep its timestamp until delivery.
        }
        self.stop();
        self.has_let_go = true;
    }

    /// Even a decoder result without samples accounts for one delivery.
    /// While stopped there is nobody waiting for a completion.
    pub fn empty_sound(&mut self) -> i32 {
        if self.is_late(Track::Sound, None) {
            PENDING
        } else {
            SUCCESS
        }
    }

    /// The receiver decodes sound on another thread. When it stops a stream, one packet can still be
    /// on its way from there, and comes before the next start or even after it. Nobody waits for
    /// this one: an error would end the playback, and an answer would count for the packet behind
    /// it.
    fn is_late(&mut self, track: Track, pts: Option<i64>) -> bool {
        if track != Track::Sound {
            return false;
        }
        let late = self.late.take();
        if self.number == 0 {
            return self.has_let_go;
        }
        // It follows the last one without a gap, and files round their times to a millisecond. In a
        // file, the sound of a new stream can begin some seconds before its place, and close to the
        // last one after a short jump forward. The receiver does wait for that.
        late.zip(pts).is_some_and(|(late, pts)| {
            pts.abs_diff(late) < 10_000 && pts.abs_diff(self.origin) >= 100_000
        })
    }

    pub fn pause(&mut self, paused: bool) -> bool {
        let kind = if paused { Kind::Pause } else { Kind::Resume };
        if self.number == 0 || self.paused == paused {
            return false;
        }
        // The next frame follows only when the movie already runs. Until then it would still have the
        // volume from before the pause.
        let has_frames = matches!(self.audio, Some(Audio::Frames(_)));
        if !paused && has_frames && self.tell_volume().is_err()
            || self.send(Message::new(self.number, kind, 0)).is_err()
        {
            return false;
        }
        self.paused = paused;
        HEAVY.store(!paused && self.is_heavy() == Some(true), Relaxed);
        self.streams[Track::Picture as usize].credit_since = None;
        self.reply = Instant::now();
        true
    }

    /// Read only the base's clock. A receiver that fills the socket before the
    /// first frame has no playback time yet.
    fn update(&mut self) -> Result<bool> {
        if self.failed {
            return Err(ErrorKind::NotConnected.into());
        }
        let result = self.feedback();
        // A time query and the task runner read the same replies. Remember
        // a failure even if a time query happened to consume it first.
        self.failed = result.is_err();
        // The receiver also asks for the time of a movie that has ended or was replaced.
        if let Err(error) = &result
            && error.kind() != ErrorKind::NotConnected
        {
            say(&format!("the movie ends early: {error}"));
        }
        result
    }

    fn feedback(&mut self) -> Result<bool> {
        let mut out = self
            .output
            .as_ref()
            .ok_or(ErrorKind::NotConnected)?
            .borrow_mut();
        if self.number == 0 || out.number != self.number {
            return Err(ErrorKind::NotConnected.into());
        }
        let late = |what| Error::new(ErrorKind::TimedOut, what);
        while let Some(message) = out.link.take()? {
            if message.number != self.number {
                continue;
            }
            // Failed, or something that makes no sense at this place.
            let wrong = || Error::other(format!("the player says {:?}", message.kind));
            if message.kind == Kind::Held {
                self.streams[Track::Picture as usize].credit_since = None;
            }
            if message.kind == Kind::VideoCredit {
                let video = &mut self.streams[Track::Picture as usize];
                video.credit(message.pts).map_err(|_| wrong())?;
                continue;
            }
            if matches!(message.kind, Kind::VideoTaken | Kind::VideoRefused) {
                let outside = message.kind == Kind::VideoTaken;
                let video = &mut self.streams[Track::Picture as usize];
                video.route(outside).map_err(|_| wrong())?;
                out.set_composed(if outside { 0 } else { self.number });
                continue;
            }
            if message.kind == Kind::LeftOut {
                let video = &mut self.streams[Track::Picture as usize];
                let count = u64::try_from(message.pts).map_err(|_| wrong())?;
                // The receiver subtracts the one before without a sign, so it never gets smaller.
                video.left_out = video.left_out.max(count);
                continue;
            }
            if message.kind == Kind::KeyExpired {
                self.expired = message.key();
                continue;
            }
            if message.kind == Kind::VideoReady {
                let video = &mut self.streams[Track::Picture as usize];
                if !video.outside {
                    return Err(wrong());
                }
                video.settled = true;
                continue;
            }
            if message.kind == Kind::VideoDrained {
                let video = &mut self.streams[Track::Picture as usize];
                if !video.ending || video.frames == 0 || video.drained {
                    return Err(wrong());
                }
                video.drained = true;
                video.waiting = None;
                continue;
            }
            if !matches!(message.kind, Kind::Clock | Kind::Held) || message.pts == i64::MIN {
                return Err(wrong());
            }
            self.held = message.kind == Kind::Held;
            self.clock = Some(message.pts);
            self.reply = Instant::now();
        }
        if !self.paused
            && self.reply.elapsed() > TIMEOUT
            && self.streams.iter().any(|s| s.frames != 0)
        {
            return Err(late("no clock"));
        }
        // The clock can outrun the decoder. At the end of a movie require
        // the last screen acknowledgement, independently of socket writes.
        // Count only active time after the picture was due.
        let video = &mut self.streams[Track::Picture as usize];
        video.check_credit(self.paused || self.held, self.origin, self.clock)?;
        if video.ending
            && video.frames != 0
            && !video.drained
            && !self.paused
            && !self.held
            && self.clock.is_some_and(|now| now >= video.until)
        {
            if video.waiting.get_or_insert_with(Instant::now).elapsed() > TIMEOUT {
                return Err(late("the last picture was not shown"));
            }
        } else {
            video.waiting = None;
        }
        out.link.flush()
    }

    pub fn now(&mut self) -> i64 {
        if self.update().is_err() {
            return i64::MIN;
        }
        self.clock.unwrap_or(i64::MIN)
    }

    pub fn delay(&mut self) -> Delay {
        let pts = self.now();
        let mut stamp = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: stamp has room for the kernel's answer.
        if pts == i64::MIN
            || unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC_RAW, &mut stamp) } != 0
        {
            return Delay {
                delay: 0,
                at: i64::MIN,
            };
        }
        Delay {
            delay: self.streams[Track::Sound as usize]
                .until
                .saturating_sub(pts)
                .max(0),
            at: microseconds(stamp.tv_sec, stamp.tv_nsec),
        }
    }

    /// The bytes, the pictures and those of them that nobody has seen, since the start of the stream.
    pub fn statistics(&self, track: Track) -> [u64; 3] {
        let stream = &self.streams[track as usize];
        [stream.bytes, stream.frames, stream.left_out]
    }

    #[cfg(test)]
    pub(super) fn expire_credit(&mut self) {
        let wait = &mut self.streams[Track::Picture as usize].credit_since;
        *wait.as_mut().expect("waiting for a picture credit") =
            Instant::now() - TIMEOUT - Duration::from_millis(1);
    }

    /// A picture refused here never reaches the other decoder.
    /// Send one terminal report before the ordinary Stop. The link
    /// checks the stream number even if a new backend has replaced us.
    fn reject_picture(&mut self) {
        self.failed = true;
        let _ = self.send(Message::new(self.number, Kind::Failed, 0));
    }

    /// The next packet of a track, or its end, and the seal of an encrypted one. The answer is a number
    /// of the receiver.
    pub fn push(&mut self, track: Track, data: Option<(i64, &[u8])>, seal: Option<Seal>) -> i32 {
        self.waits.push(track);
        if self.is_late(track, data.map(|(pts, _)| pts)) {
            return PENDING;
        }
        let sealed_sound = track == Track::Sound && seal.is_some();
        match self.accept(track, data, seal) {
            Ok(true) => {
                self.waits.free(track);
                SUCCESS
            }
            Ok(false) => PENDING,
            Err(error) => {
                // The caller has already given up the seal. Another
                // push of those bytes must never reach a plain decoder.
                self.failed |= sealed_sound;
                say(&format!("{track:?} not taken: {error}"));
                FAILED
            }
        }
    }

    /// Whether another packet can follow at once.
    fn accept(
        &mut self,
        track: Track,
        data: Option<(i64, &[u8])>,
        seal: Option<Seal>,
    ) -> Result<bool> {
        let stream = &self.streams[track as usize];
        let reasons = [
            ("the movie has failed", self.failed),
            ("there is no movie", self.number == 0),
            ("the one before still waits", stream.pending),
            ("it came after the end", stream.ending || stream.ended),
            ("nobody listens", stream.delegate.is_null()),
        ];
        if let Some((reason, _)) = reasons.into_iter().find(|(_, applies)| *applies) {
            return Err(Error::other(reason));
        }
        let end = stream.until;
        let frames = stream.frames;
        let Some((pts, data)) = data else {
            // Flush delayed pictures explicitly. A short silent tail
            // lets the PCM parser release the last pair.
            if frames != 0 {
                let end = match track {
                    Track::Sound => end,
                    Track::Picture => stream.picture_end(self.origin),
                };
                if track == Track::Picture {
                    self.send(self.message(Kind::VideoEnd, end, vec![]))?;
                } else {
                    // The decoder has a frame as soon as it is complete.
                    if !matches!(self.audio, Some(Audio::Frames(_))) {
                        self.send(self.message(Kind::Sound, end, vec![0; 3840]))?;
                    }
                    self.send(self.message(Kind::SoundEnd, end, vec![]))?;
                }
                self.streams[track as usize].until = end;
            }
            self.streams[track as usize].ending = true;
            return Ok(true);
        };
        let unknown = || Error::other(format!("{} unknown bytes", data.len()));
        let (kind, pts, pieces, until) = match track {
            Track::Sound if let Some(seal) = &seal => {
                let Some(Audio::Frames(Some(code))) = self.audio else {
                    self.lost_sound();
                    return Err(Error::other("only the TV can decode protected sound"));
                };
                let frame = Frame::sealed(code, data, seal.head()).ok_or_else(unknown)?;
                let packed = sound::pack(code, data, seal).ok_or_else(unknown)?;
                let sound = &mut self.streams[track as usize];
                let pts = sound.frame_start(pts, frame);
                let until = sound.next_sound;
                if until <= self.origin {
                    return Ok(true);
                }
                self.tell_volume()?;
                let pieces = [Cow::Owned(packed), Cow::Borrowed(&[][..])];
                (Kind::Frame, pts, pieces, until)
            }
            Track::Sound if matches!(self.audio, Some(Audio::Frames(_))) => {
                let Some(frame) = Frame::read(data) else {
                    // The first byte of every frame of AAC.
                    if let (Some(output), [0xff, ..]) = (&self.output, data) {
                        output.borrow_mut().has_refused_aac = true;
                    }
                    return Err(unknown());
                };
                let sound = &mut self.streams[track as usize];
                let pts = sound.frame_start(pts, frame);
                let until = sound.next_sound;
                if until <= self.origin {
                    return Ok(true);
                }
                self.tell_volume()?;
                (Kind::Frame, pts, [data, &[]].map(Cow::Borrowed), until)
            }
            Track::Sound => {
                let gain = self.volume * crate::gain(self.content);
                let Some(Audio::Plain(audio)) = &mut self.audio else {
                    return Err(unknown());
                };
                let mut bytes = audio.convert(data, gain).ok_or_else(unknown)?;
                let sound = &mut self.streams[track as usize];
                let (pts, before) = sound.sound_span(pts, bytes.len() / 4, self.origin);
                if before == bytes.len() {
                    return Ok(true);
                }
                if before != 0 {
                    bytes.drain(..before);
                }
                let pieces = [Cow::Owned(bytes), Cow::Borrowed(&[][..])];
                (Kind::Sound, pts, pieces, sound.next_sound)
            }
            Track::Picture => {
                let pts = match pts {
                    i64::MIN if frames != 0 => stream.picture_end(self.origin),
                    i64::MIN => end,
                    pts => pts,
                };
                // A seal counts the bytes as they came. Lengths of four bytes make room for a start code.
                let picture = self.video.as_ref().and_then(|v| v.convert(data));
                let picture =
                    picture.filter(|[_, units]| seal.is_none() || units.len() == data.len());
                let Some(picture) = picture else {
                    self.reject_picture();
                    return Err(unknown());
                };
                // The maximum presentation timestamp stays in until. Add
                // the final display interval only when the stream ends.
                (Kind::Picture, pts, picture, pts)
            }
        };
        if kind == Kind::Picture
            && let Some(video) = &self.video
            && let Some(size) = video.size(&pieces, seal.as_ref())
            && self.size != Some(size)
        {
            // The TV's decoder does not tell anybody the shape of its pictures. The base ends a
            // movie with an impossible one, and shows it in the usual one without any. Only the
            // player could decode that, and it only has H.264.
            let shape = Message::of_shape(self.number, size);
            let is_possible = shape.shape().is_some();
            if !is_possible && video.code() != Code::H264 {
                self.reject_picture();
                return Err(Error::other(format!("{size:?} dots")));
            }
            self.size = Some(size);
            self.resized = true;
            if is_possible {
                self.send(shape)?;
            }
        }
        let length = pieces.iter().map(|piece| piece.len()).sum();
        let mut message = self.message(kind, pts, vec![]);
        message.way = Some(self.waits.way(track));
        let written = match (track, pieces) {
            (Track::Picture, pieces) => self.send_picture(message, &pieces, seal)?,
            (Track::Sound, [bytes, _]) if kind == Kind::Sound && length > SOUND => {
                self.send_sound(pts, &bytes)?
            }
            (Track::Sound, [bytes, _]) => {
                message.data = bytes.into_owned();
                message.is_sealed = seal.is_some();
                self.send(message)?
            }
        };
        if track == Track::Picture
            && let Some(video) = &mut self.video
        {
            video.has_begun();
        }
        if self.streams.iter().all(|s| s.frames == 0) {
            // Start may be followed by a long wait for the first media data.
            self.reply = Instant::now();
        }
        let stream = &mut self.streams[track as usize];
        stream.bytes = stream.bytes.saturating_add(data.len() as u64);
        if track == Track::Picture {
            stream.sent.note(pts, length);
        }
        stream.frames += 1;
        stream.until = end.max(until);
        let is_full = self.is_full(track);
        let stream = &mut self.streams[track as usize];
        stream.pending = !written || is_full;
        if track == Track::Picture && stream.is_out_of_credit() {
            stream.credit_since = Some(Instant::now());
        }
        let can_follow = !stream.pending;
        if track == Track::Picture
            && let Some(is_heavy) = self.is_heavy()
        {
            HEAVY.store(is_heavy && !self.paused, Relaxed);
        }
        Ok(can_follow)
    }

    /// Whether this track has enough ahead of the clock.
    fn is_full(&self, track: Track) -> bool {
        let stream = &self.streams[track as usize];
        let clock = self.clock.unwrap_or(self.origin);
        match track {
            Track::Sound => stream.until.saturating_sub(clock) > self.most_sound(clock),
            Track::Picture => stream.is_full(self.origin, clock),
        }
    }

    /// How far the sound may be ahead of the clock now.
    fn most_sound(&self, clock: i64) -> i64 {
        if !matches!(self.audio, Some(Audio::Frames(_))) {
            return lead::of_sound(self.size);
        }
        let pictures = &self.streams[Track::Picture as usize];
        let are_to_come = self.video.is_some() && !pictures.ending && !pictures.ended;
        let ahead = are_to_come.then(|| pictures.until.saturating_sub(clock));
        lead::of_frames(self.size, ahead)
    }

    /// Whether a page over this movie has to do with less of the TV: with pictures as large as 1440p or
    /// larger, and more than 30 of them per second. In 1440p with 60, the decoder for VP9 only just
    /// keeps up when nothing else uses the memory. 30 larger ones are even more work for it. With 24
    /// it has some time left, but needs that to catch up after each seek. So all larger VP9 counts.
    /// Nothing if the size or the rate is not known yet. After a seek the answer from before counts
    /// until then.
    fn is_heavy(&self) -> Option<bool> {
        const QHD: u32 = 2560 * 1440;
        let [width, height] = self.size?.map(u32::from);
        let step = self.streams[Track::Picture as usize].sent.step()?;
        let is_vp9 = self.video.as_ref().map(Video::code) == Some(Code::Vp9);
        let dots = width * height;
        Some(dots >= QHD && step < 1_000_000 / 36 || dots > QHD && is_vp9)
    }

    /// Look twice per 60 Hz frame while bytes wait for the socket, and while the player lets one
    /// picture follow the other. A push that has enough ahead only waits for the clock, and the base
    /// tells that every 30 ms. Once the sender or the TV has paused the movie, it does so only every
    /// tenth of a second.
    pub fn interval_ms(&self) -> u64 {
        let video = &self.streams[Track::Picture as usize];
        if self.writing() {
            8
        } else if self.paused || self.held {
            100
        } else if self.resized || video.pending && video.is_out_of_credit() {
            8
        } else {
            20
        }
    }

    fn writing(&self) -> bool {
        !self.failed
            && self.output.as_ref().is_some_and(|conn| {
                let out = conn.borrow();
                out.number == self.number && out.link.has_pending()
            })
    }

    pub fn needs_task(&self) -> bool {
        self.number != 0
            && (self.resized
                || self.expired.is_some()
                || self.writing()
                || self.streams.iter().any(|s| s.pending || s.ending))
    }

    /// Take the notices out before invoking C++. A completion can immediately
    /// push another buffer, stop, or destroy the backend.
    pub fn poll(&mut self) -> Vec<(Track, Notice)> {
        let mut notices = Vec::new();
        let written = self.update();
        if std::mem::take(&mut self.resized)
            && written.is_ok()
            && let Some(size) = self.size
        {
            notices.push((Track::Picture, Notice::Size(size.map(i32::from))));
        }
        if let Some(key) = self.expired.take() {
            // Only a side that has sent something encrypted is sure to have a licence. The receiver
            // does not look before it uses that. Both sides have the same one.
            let track = match self.is_protected() {
                true => Track::Picture,
                false => Track::Sound,
            };
            notices.push((track, Notice::Expired(key)));
        }
        for track in TRACKS {
            let is_full = self.is_full(track);
            let stream = &mut self.streams[track as usize];
            if stream.delegate.is_null() || stream.ended {
                continue;
            }
            let ready = match &written {
                Ok(ready) => *ready,
                Err(_) => {
                    let notice = if stream.pending {
                        Notice::Complete(FAILED)
                    } else {
                        Notice::Error
                    };
                    notices.push((track, notice));
                    stream.ended = true;
                    stream.pending = false;
                    stream.ending = false;
                    continue;
                }
            };
            if !ready {
                continue;
            }
            let ahead = stream
                .until
                .saturating_sub(self.clock.unwrap_or(self.origin));
            if stream.pending && !is_full {
                stream.pending = false;
                self.waits.free(track);
                notices.push((track, Notice::Complete(SUCCESS)));
            }
            // The base cannot advance an empty track. In particular, a
            // pause before the first packet may leave a final Held reply.
            let played = !self.held && ahead <= 0 && (track == Track::Sound || stream.drained);
            if stream.ending && !self.paused && (stream.frames == 0 || played) {
                stream.ending = false;
                stream.ended = true;
                notices.push((track, Notice::End));
                if track == Track::Picture {
                    HEAVY.store(false, Relaxed);
                }
            }
        }
        notices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::cast::memory::Memory;
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;

    fn pictures(times: &[i64]) -> Stream {
        let mut stream = Stream {
            until: *times.iter().max().unwrap(),
            granted: FIRST_PICTURES,
            ..Stream::default()
        };
        for &time in times {
            stream.sent.note(time, 100);
            stream.frames += 1;
        }
        stream
    }

    #[test]
    fn the_tvs_decoder_gets_more_pictures_ahead_and_no_credits() {
        let times: Vec<_> = (0..20).map(|i| i * 40_000).collect();
        let mut stream = pictures(&times[..15]);
        assert!(stream.is_full(0, 0) && stream.credit(16).is_ok());
        assert!(stream.are_ahead(0, 0));
        stream.route(true).unwrap();
        // 560 ms are enough for FFmpeg, and 760 ms still too few for the other one.
        assert!(!stream.is_full(0, 0) && stream.credit(17).is_err());
        let long: Vec<_> = (0..27).map(|i| i * 40_000).collect();
        let mut stream = pictures(&long);
        stream.route(true).unwrap();
        assert!(stream.is_full(0, 40_000) && !stream.is_full(0, 80_000));
        // Two pictures per second. A second is not enough here, and nine seconds are.
        let slow: Vec<_> = (0..18).map(|i| i * 500_000).collect();
        let mut stream = pictures(&slow);
        stream.route(true).unwrap();
        assert!(stream.is_full(0, 0) && !stream.is_full(0, 1));
        assert!(stream.route(true).is_err());
    }

    #[test]
    fn only_large_pictures_that_are_much_work_take_some_from_the_page() {
        let mut session = Session::new(std::ptr::null_mut(), 0);
        assert_eq!(session.is_heavy(), None);
        for (code, size, rate, expected) in [
            (Code::Hevc, [3840, 2160], 60, true),
            (Code::Hevc, [3840, 1600], 48, true),
            (Code::Hevc, [3840, 2160], 30, false),
            (Code::Hevc, [3840, 2160], 24, false),
            (Code::Vp9, [3840, 2160], 30, true),
            (Code::Vp9, [3840, 1600], 24, true),
            (Code::Vp9, [2560, 1440], 60, true),
            (Code::Vp9, [2560, 1440], 30, false),
            (Code::Vp9, [1920, 1080], 60, false),
        ] {
            session.video = Video::open(code, &[]);
            let times: Vec<_> = (0..9).map(|i| i * 1_000_000 / rate).collect();
            session.streams[Track::Picture as usize] = pictures(&times);
            session.size = None;
            assert_eq!(session.is_heavy(), None, "the size is still missing");
            session.size = Some(size);
            assert_eq!(
                session.is_heavy(),
                Some(expected),
                "{code:?} {size:?} {rate}"
            );
        }
    }

    #[test]
    fn a_refused_stream_waits_until_the_player_has_caught_up() {
        let times: Vec<_> = (0..20).map(|i| i * 40_000).collect();
        let mut stream = pictures(&times);
        stream.route(true).unwrap();
        stream.route(false).unwrap();
        assert!(stream.is_out_of_credit() && stream.route(false).is_err());
        for count in [8, 9, 20] {
            stream.credit(count).unwrap();
            assert!(stream.is_out_of_credit());
        }
        stream.credit(21).unwrap();
        assert!(!stream.is_out_of_credit() && stream.credit(23).is_err());
        // Nobody can have an opinion before there was a picture.
        assert!(Stream::default().route(true).is_err());
    }

    #[test]
    fn last_interval_uses_display_order_and_ignores_seek_preroll() {
        let mut stream = pictures(&[
            0, 1_000_000, 2_000_000, 3_000_000, 4_000_000, 5_000_000, 6_000_000, 7_000_000,
            9_000_000, 8_000_000,
        ]);
        assert_eq!(stream.picture_end(0), 10_000_000);
        assert_eq!(stream.picture_end(8_500_000), 9_016_667);
        stream = pictures(&[0, 125_000, 41_667, 83_333]);
        assert_eq!(stream.picture_end(0), 166_667);
        stream.until = i64::MAX;
        assert_eq!(stream.picture_end(0), i64::MAX);
    }

    #[test]
    fn a_gap_does_not_repeat_at_a_missing_timestamp_and_again_at_the_end() {
        let mut stream = pictures(&[0, 80_000, 40_000, 4_000_000]);
        assert_eq!(stream.picture_end(0), 4_040_000);
        stream.until = stream.picture_end(0);
        stream.sent.note(stream.until, 100);
        stream.frames += 1;
        assert_eq!(stream.picture_end(0), 4_080_000);
    }

    #[test]
    fn unmarked_audio_packets_keep_fractional_microseconds_for_ten_minutes() {
        let mut stream = Stream::default();
        for _ in 0..225_000 {
            stream.sound_span(i64::MIN, 128, 0);
        }
        assert_eq!(stream.next_sound, 600_000_000);
        stream.sound_span(i64::MIN, 128, 0);
        assert_eq!(stream.next_sound, 600_002_666);
        stream.sound_span(0, 128, 0);
        assert_eq!(stream.next_sound, 2_666);
        stream.sound_span(i64::MIN, 128, 0);
        assert_eq!(stream.next_sound, 5_333);
    }

    #[test]
    fn a_fractional_pair_survives_a_seek_across_unmarked_packets() {
        let mut stream = Stream::default();
        assert_eq!(stream.sound_span(0, 128, 2_687).1, 128 * 4);
        // The next two pairs begin at 2666 2/3 and 2687 1/2 microseconds.
        assert_eq!(stream.sound_span(i64::MIN, 128, 2_687), (2_687, 4));
        assert_eq!(stream.sound_span(i64::MIN, 128, 2_687), (5_333, 0));
        assert_eq!(stream.next_sound, 8_000);
    }

    #[test]
    fn only_a_picture_that_ffmpeg_could_get_goes_through_the_socket() {
        let units = [0, 0, 0, 1, 2, 1, 7, 8, 9];
        let packet = [0x82, 0x49, 0x83, 0x42, 5];
        for (code, bytes, is_settled, is_shared) in [
            (Code::H264, &units[..], false, false),
            (Code::H264, &units, true, true),
            (Code::Hevc, &units, false, true),
            (Code::Vp9, &packet, false, true),
        ] {
            let (base, file) = Memory::new().unwrap();
            let memory = Memory::open(file.as_fd()).unwrap();
            let (a, b) = UnixStream::pair().unwrap();
            let someone = std::ptr::dangling_mut::<u8>().cast();
            let mut session = Session::new(someone, 0);
            session.connect(Link::new(a).unwrap().sharing(memory));
            session.listen(Track::Picture, someone);
            assert!(session.describe(Video::open(code, &[]).unwrap()));
            assert!(session.start(0));
            let mut player = Link::new(b).unwrap().passing();
            let mut push = |player: &mut Link, pts| {
                session.update().unwrap();
                assert_eq!(
                    session.push(Track::Picture, Some((pts, bytes)), None),
                    SUCCESS
                );
                let mut sent = std::iter::from_fn(|| player.take().unwrap());
                sent.find(|m| m.kind == Kind::Picture).unwrap()
            };
            let mut sent = push(&mut player, 0);
            if is_settled {
                assert!(sent.place.is_none());
                for kind in [Kind::VideoTaken, Kind::VideoReady] {
                    player.send(&Message::new(1, kind, 0)).unwrap();
                }
                sent = push(&mut player, 33_333);
            }
            assert_eq!(sent.place.is_some(), is_shared);
            let data = match sent.place {
                Some((place, length)) => base.take(place, length).unwrap(),
                None => sent.data,
            };
            assert_eq!(data, bytes);
        }
    }

    #[test]
    fn a_frozen_running_clock_cannot_hide_a_missing_screen_reply() {
        let (a, b) = UnixStream::pair().unwrap();
        let mut session = Session::new(std::ptr::dangling_mut::<u8>().cast(), 0);
        session.connect(Link::new(a).unwrap());
        assert!(session.start(0));
        let mut player = Link::new(b).unwrap();
        let index = Track::Picture as usize;
        let video = &mut session.streams[index];
        video.frames = 1;
        video.ending = true;
        video.until = 17_000;
        for kind in [Kind::Held, Kind::Clock, Kind::Clock] {
            player.send(&Message::new(1, kind, 17_000)).unwrap();
            session.feedback().unwrap();
            assert_eq!(session.streams[index].waiting.is_none(), kind == Kind::Held);
        }
        let past = Instant::now() - TIMEOUT - Duration::from_millis(1);
        session.streams[index].waiting = Some(past);
        player.send(&Message::new(1, Kind::Clock, 17_000)).unwrap();
        assert_eq!(session.feedback().unwrap_err().kind(), ErrorKind::TimedOut);
    }
}
