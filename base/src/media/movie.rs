// SPDX-License-Identifier: GPL-2.0-or-later
//! One movie from its start or a seek to its end, on one timeline.
//!
//! The TV's decoder shows the pictures and the sound processor plays the samples or decodes the
//! frames, both by the chip's clock, which the movie owns. Only a movie that the player decodes
//! itself, without any sound, goes by this computer's clock. The position on that timeline goes to
//! the receiver all the time, and never back.
//!
//! `Opening` brings the first picture to the screen before sound and picture begin together, also
//! when the pictures only come while the sound plays already. The sound gets to its outputs
//! meanwhile. If the decoder has none, the player decodes an H.264 movie after all: it keeps every
//! picture until this says with `Kind::VideoReady` that the first one has come out. The player has no
//! decoder for any other code, so such a movie ends with the same `Kind::VideoRefused`.
//!
//! The clock also waits whenever the movie comes slower than it plays, see `supply`. After such a wait
//! the decoder has a moment for its first picture. The clock does not wait for a decoder that is slower
//! than the movie. `backlog` says what to leave out then.
//!
//! A seek begins with the last key picture before the chosen place. The decoder gets what it needs of
//! that and shows nothing of it. The movie before leaves it the decoder, see `Movie::leave`.
//!
//! `protected` has what is different for a movie with encrypted pictures, and `protected_sound` the same
//! for its sound. `turned` has it for a film from Player that a phone has filmed upright.
#[cfg(feature = "avc-timestamps")]
mod presentations;
mod protected;
mod protected_sound;
mod turned;

use super::audio::{self, Audio};
use super::backlog::{Backlog, Pulse};
use super::clock::{Clock, ticks};
use super::description;
use super::hevc::Entry;
use super::losses::Losses;
use super::opening::{Beginning, Opening, Progress};
use super::pace::{Avc, Pace};
use super::pictures::STEP;
use super::place::Place;
use super::sealed::Due;
use super::shapes::{Shapes, Size};
use super::sound_queue::Lead;
use super::supply::Supply;
use super::unheard::{Piece, Unheard};
use super::video::{Decoder, Form, Video};
use super::watch::{Counts, Watch};
use super::{HELD, STALLED, Turn, Work, observe, turn};
use crate::fit::Frame;
use crate::sound::Sound;
use crate::{dolby, note};
use lumo_line::cast::h264::{Sequence, is_needed, sequences};
use lumo_line::cast::media::{Kind, Link, Message};
use lumo_line::cast::seal::Seal;
use lumo_line::cast::sound::SILENT;
use lumo_line::cast::video::Code;
use std::io::{Error, ErrorKind, Result};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Allow both tracks to queue data before advancing either one.
const PREROLL: Duration = Duration::from_millis(120);
/// Report about once per frame, even while waiting for room in the sound queue.
const REPORT: Duration = Duration::from_millis(30);
/// How long sound waits for the pictures that will come with it.
const PATIENCE: Duration = Duration::from_secs(2);
/// How long the decoder waits after that for enough pictures to know how fast they follow each
/// other. A slide show does not tell.
const ENOUGH: Duration = Duration::from_millis(400);
/// A decoder that has pictures whose time is over, and finishes none for so long, will not come back.
/// To go on with it can take the TV down.
const STANDING: Duration = Duration::from_secs(1);
/// What the chip's clock shows at the start, in milliseconds. A seek begins with older pictures
/// that later ones need. They all get the time zero, so that nobody waits for them.
pub(super) const START: u32 = 1_000;
/// The decoder shows a picture as soon as its time is nearer than one picture: 42 ms with 24 per
/// second, 34 with 30 and 20 with 60. It leaves out a first one with less than 30 ms to go. So every
/// picture gets a time that is so many microseconds later than its own. The first one of a film
/// then comes out while the clock still stands, and no rate is more than 30 ms from its sound.
pub(super) const EARLY: i64 = 32_000;

/// New sound gets no time that is less than so many microseconds after the clock, if the clock runs
/// or has just run past the end of the sound. In this time the sound processor has to see it.
const IN_TIME: i64 = 20_000;

/// So many waits for a slow receiver get into the log, and so many gaps for a slow decoder.
const WAITS: u32 = 8;
const GAPS: u32 = 8;
/// So many bytes of the pictures that waited for a slow decoder go to it in one look, and of a large
/// one only the next step. The sound has to get its turn.
const BATCH: usize = STEP;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Empty,
    Filling(Instant),
    /// The first picture is on its way from the TV's decoder to the screen.
    Opening(Opening),
    /// It could play, but the receiver has not sent enough of it. The clock waits since then.
    Short(Instant),
    Playing {
        since: Instant,
        from: i64,
    },
}

/// Both the TV's decoder and a Cast software picture need lip sync.
/// Only a stream without a video track can ignore the display delay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VideoTrack {
    Absent,
    Expected,
    Present,
}

pub(super) struct Movie {
    pub number: u32,
    /// The stream with which the movie began: this one, or an earlier one if there was a seek.
    first: u32,
    origin: i64,
    position: i64,
    // At the end the clock stops first, then the two that follow it.
    clock: Option<Clock>,
    audio: Option<Audio>,
    video: Option<Video>,
    /// The way of a film's pictures to the screen if they have to be turned.
    turned: Option<Box<super::plain::Stream>>,
    /// Since when the end of such a film waits for its last picture.
    show_until: Option<Instant>,
    #[cfg(test)]
    output: Option<tests::TestOutput>,
    unheard: Unheard,
    /// Quarter decibels by which frames of sound have to be quieter than they are.
    quieter: u32,
    /// The last observed playback position with PCM still queued, and
    /// when it was first reported. Repeated replies are not progress.
    pcm_progress: Option<(i64, Instant)>,
    /// As many pictures as the TV's decoder had handed on when it was last seen to be late.
    video_progress: Option<(u32, Instant)>,
    stage: Stage,
    /// Whether the display shows the pictures of the TV's decoder now.
    pub on_display: bool,
    /// Where they belong there.
    pub place: Place,
    /// What they are, what came before the first one, what they were made for, and how fast they
    /// follow each other.
    code: Code,
    entry: Entry,
    shapes: Shapes,
    pace: Pace,
    avc: Avc,
    #[cfg(feature = "avc-timestamps")]
    presentations: presentations::Presentations,
    cover: Cover,
    vision_rate: description::Rate,
    /// The picture at the front of its lane may wait for room. Its
    /// description can already be in the other queue on the next try.
    hevc_checked: bool,
    preroll: Preroll,
    track: VideoTrack,
    /// The display has had time to hear about the pictures.
    is_announced: bool,
    /// What the player has to know about its pictures, see `Kind::VideoTaken`.
    answer: Option<Kind>,
    /// A picture has come out of the TV's decoder.
    is_ready: bool,
    /// The TV's decoder did not take this movie. The player shows the pictures itself.
    refused: bool,
    /// Its pictures come encrypted, so only the chip can show them.
    is_protected: bool,
    /// The time of the first picture and of the first sound that are written, but not clear yet.
    locked: Due,
    /// What has come with the next picture, if that one is encrypted.
    seal: Option<Seal>,
    /// The decoder has accepted the end marker, including any queued pictures before it.
    is_complete: bool,
    end: Option<Ending>,
    /// A pause requested by the sender persists across input changes.
    paused: bool,
    pub away: bool,
    // Two progress readings per timeline. No sender timestamps or content.
    progress: i64,
    samples_sent: u32,
    supply: Supply,
    /// How many pictures the decoder had got before the first one that came too late.
    on_time: u32,
    /// How often the clock had to wait for that, and how long until it went on.
    waits: u32,
    waited: Duration,
    /// How often its sender has held it.
    pauses: u32,
    watch: Watch,
    /// Pictures that the decoder is too slow for, how often some of them were left out, and the
    /// first one that anybody sees if it begins with a later one.
    backlog: Backlog,
    gaps: u32,
    begins_at: Option<i64>,
    /// Only for a sender that wants to know, and as long as the TV's decoder has the movie.
    pub losses: Option<Losses>,
    /// The receiver has a local software decoder when hardware refuses AVC.
    pub from_cast: bool,
    report: Instant,
    /// When `position` was read from the clock.
    measured: Instant,
}

/// A title replacement can cover the last picture as soon as we report
/// completion. The media clock keeps running even when the decoder is late.
#[derive(Default)]
struct Ending {
    until: i64,
    submitted: bool,
    progress: Option<(u32, Instant)>,
    handed: Option<Instant>,
}

/// The processor can temporarily cover an already visible AVC
/// picture when the converter changes rate. Let the decoder keep
/// working with its clock held. A steady false reading must never
/// keep the clock stopped. The longest observed rate switch was
/// just over 400 ms, so allow half a second including the next poll.
#[derive(Default)]
struct Cover {
    seen: bool,
    since: Option<Instant>,
}

impl Cover {
    fn waits(&mut self, active: bool, visible: bool, now: Instant) -> bool {
        if !active || visible {
            self.seen = active && visible;
            self.since = None;
            return false;
        }
        if !self.seen {
            return false;
        }
        let since = *self.since.get_or_insert(now);
        if now.saturating_duration_since(since) < Duration::from_millis(500) {
            return true;
        }
        // Require a fresh visible edge before another wait.
        self.seen = false;
        self.since = None;
        false
    }
}

/// Input order can put a reference for an earlier time after the
/// picture that should appear when a seek finishes.
#[derive(Default)]
struct Preroll {
    written: u32,
    last_old: u32,
    has_picture: bool,
}

impl Preroll {
    fn note(&mut self, written: u32, old: bool) {
        if written == self.written {
            return;
        }
        self.written = written;
        if old {
            self.last_old = written;
        } else {
            self.has_picture = true;
        }
    }

    /// The decoder must get strictly past this count. At end of input
    /// the last decode can release a picture submitted earlier. Only
    /// a sequence made entirely of preroll can skip that wait.
    fn before_first(&self, complete: bool) -> Option<u32> {
        if !complete {
            return Some(self.last_old);
        }
        self.has_picture
            .then(|| self.last_old.min(self.written.saturating_sub(1)))
    }
}

impl Ending {
    fn reset(&mut self) {
        self.progress = None;
        self.handed = None;
    }

    /// Wait for the last handoff, then give the picture its way through
    /// the processor and converter. Never sleep in the playback worker.
    fn finished(
        &mut self,
        now: Instant,
        complete: bool,
        [written, done]: [u32; 2],
        delay: Duration,
    ) -> Result<bool> {
        // A full input queue and a decoder that has accepted the end
        // marker are different waits. Start the latter at submission.
        if self.submitted != complete {
            self.submitted = complete;
            self.reset();
        }
        if !complete || done < written {
            self.handed = None;
            if !stands_still(&mut self.progress, Some(done), now) {
                return Ok(false);
            }
            // The chip can leave the last one or two inputs uncounted,
            // especially with hidden VP8 pictures. The clock is past
            // the last timestamp and a full second since the last
            // progress covers the display delay as well. Report the
            // actual short count without failing the whole playlist.
            // A larger gap has no such evidence. In particular a
            // stationary counter alone cannot prove a submitted end.
            if complete && done != 0 && written - done <= 2 {
                note!("media: end settled at {done} of {written} pictures");
                return Ok(true);
            }
            return Err(Error::new(
                ErrorKind::TimedOut,
                "video stopped before the end",
            ));
        }
        let left = *self.handed.get_or_insert(now);
        Ok(now.saturating_duration_since(left) >= delay + Duration::from_micros(EARLY as u64))
    }
}

/// Whether a decoder that is late has finished no picture for `STANDING`. `finished` is how many it
/// has, or nothing if it is not late, and `progress` when that was new.
fn stands_still(
    progress: &mut Option<(u32, Instant)>,
    finished: Option<u32>,
    now: Instant,
) -> bool {
    match (finished, *progress) {
        (Some(finished), Some((before, since))) if finished == before => {
            now.saturating_duration_since(since) >= STANDING
        }
        _ => {
            *progress = finished.map(|finished| (finished, now));
            false
        }
    }
}

fn unavailable() -> Error {
    Error::other("audio is unavailable")
}

impl Movie {
    pub fn new(number: u32, origin: i64, away: bool) -> Self {
        Self {
            number,
            first: number,
            origin,
            position: origin,
            clock: None,
            audio: None,
            video: None,
            turned: None,
            show_until: None,
            #[cfg(test)]
            output: None,
            unheard: Unheard::default(),
            quieter: 0,
            pcm_progress: None,
            video_progress: None,
            stage: Stage::Empty,
            on_display: false,
            place: Place::default(),
            code: Code::default(),
            entry: Entry::default(),
            shapes: Shapes::default(),
            pace: Pace::default(),
            avc: Avc::default(),
            #[cfg(feature = "avc-timestamps")]
            presentations: presentations::Presentations::default(),
            cover: Cover::default(),
            vision_rate: description::Rate::default(),
            hevc_checked: false,
            preroll: Preroll::default(),
            track: VideoTrack::Absent,
            is_announced: false,
            answer: None,
            is_ready: false,
            refused: false,
            is_protected: false,
            locked: Due::default(),
            seal: None,
            is_complete: false,
            end: None,
            paused: false,
            away,
            progress: 1_000,
            samples_sent: 0,
            supply: Supply::default(),
            on_time: 0,
            waits: 0,
            waited: Duration::ZERO,
            pauses: 0,
            watch: Watch::new(Instant::now()),
            backlog: Backlog::default(),
            gaps: 0,
            begins_at: None,
            losses: None,
            from_cast: false,
            report: Instant::now(),
            measured: Instant::now(),
        }
    }

    pub fn held(&self) -> bool {
        self.paused || self.away
    }

    /// A paused seek still runs the clock until the first picture comes out.
    /// A long wait here can let two more go by at 24 pictures per second.
    pub fn can_rest(&self) -> bool {
        self.away
            || (self.paused
                && !matches!(self.stage, Stage::Opening(opening) if opening.runs_clock()))
    }

    /// The sender has announced pictures of the movie that began with the stream `first`. Do not
    /// begin without them. If it does not say which stream that was, the movie begins with this one.
    /// A decoder that waits for another movie closes now.
    pub fn expect_pictures(&mut self, code: Code, first: Option<u32>, decoder: &mut Decoder) {
        if self.video.is_none() {
            self.track = VideoTrack::Expected;
            self.code = code;
            self.first = first.unwrap_or(self.number);
            decoder.expect(self.first);
        }
    }

    /// The width and height for which the next pictures were made.
    pub fn announce_shape(&mut self, shape: [u16; 2]) {
        self.shapes.announce(shape);
    }

    /// Only the first dimensions of an AVC file may declare a rate.
    /// The normal timestamp and hardware admission checks still apply.
    pub fn file_shape(&mut self, message: &Message) -> Result<()> {
        if self.track != VideoTrack::Expected
            || self.code != Code::H264
            || self.shapes.incoming().is_some()
            || self.video.is_some()
        {
            return Err(ErrorKind::InvalidData.into());
        }
        let (rate, size) =
            lumo_line::player::FilmRate::read(message).ok_or(ErrorKind::InvalidData)?;
        self.avc.file(rate);
        self.announce_shape(size);
        Ok(())
    }

    /// Where the picture on the screen belongs, if the TV's decoder has the movie. That can be one of
    /// the movie before until the first one is out. The position can be as old as the last report. `last`
    /// is the answer before this one, also of another movie.
    pub fn frame(&mut self, last: Option<Frame>, now: Instant) -> Option<Frame> {
        let position = self.position.saturating_add(REPORT.as_micros() as i64);
        let is_out = self.is_ready;
        let video = self.video.as_ref();
        video.filter(|video| is_out || !video.had_another())?;
        Some(self.place.frame(self.shapes.at(position), last, now))
    }

    /// Whether the TV's decoder has this movie now.
    pub fn is_open(&self) -> bool {
        self.video.is_some()
    }

    /// Whether the last picture is only partly in its queue. It can go on at once.
    pub fn is_writing(&self) -> bool {
        self.video.as_ref().is_some_and(Video::is_writing)
    }

    /// The same for a picture in VP9 or VP8, of which the movie itself has the rest. `follow` brings that
    /// into the queue, also while another input is on the screen.
    pub fn has_rest(&self) -> bool {
        self.is_writing() && self.backlog.has_begun()
    }

    /// What the TV's decoder has to do for this movie, once that is known.
    pub fn work(&mut self) -> Option<Work> {
        self.video.as_ref()?;
        Some(Work {
            code: self.code,
            size: self.shapes.size_at(self.position),
            rate: self.pace.highest()?,
        })
    }

    /// Whether the TV's decoder has this movie, or can get it.
    pub fn is_for_decoder(&self) -> bool {
        !self.refused
    }

    /// Whether the first picture has to wait for the next look. The line to the panel needs more
    /// time for a movie than the decoder, so the display hears about it first. It hears nothing about
    /// one that the decoder cannot take. The headers in front of that picture say how large it is.
    pub fn announce(&mut self, first: &[u8]) -> bool {
        if !self.is_announced {
            self.read_sizes(first);
        }
        !self.refused
            && self.check_limits().is_ok()
            && !std::mem::replace(&mut self.is_announced, true)
    }

    /// Whether the sender has promised pictures and none has come.
    pub fn awaits_picture(&self) -> bool {
        self.track == VideoTrack::Expected
    }

    pub fn is_announced(&self) -> bool {
        self.is_announced
    }

    /// This stream is over. After a seek the movie goes on in its decoder.
    pub fn leave(mut self, decoder: &mut Decoder) {
        // The clock stops first, as always.
        self.clock = None;
        self.turned = None;
        self.drop_sound(decoder);
        match self.backlog.left_out() {
            0 => {}
            count => note!("media: {count} pictures left out for a slow decoder"),
        }
        if let Some(video) = self.video.take() {
            #[cfg(feature = "avc-timestamps")]
            if self.code == Code::H264 {
                self.presentations.look(&video, Instant::now());
                self.presentations.report();
            }
            let size = self.shapes.size_at(self.position);
            decoder.keep(video, size, Some(self.first));
        } else {
            // With audio alone or pictures decoded in Cast, no video
            // passes through keep to retire this stream's orders.
            decoder.finish_orders();
        }
    }

    /// Microseconds of the movie on the chip's clock.
    fn on_clock(&self, pts: i64) -> i64 {
        (pts.saturating_sub(self.origin)).saturating_add(i64::from(START) * 1000)
    }

    /// What the chip's clock shows at the present position, in milliseconds.
    fn clock_now(&self) -> Result<u32> {
        let ms = u32::try_from(self.on_clock(self.position) / 1000);
        ms.map_err(|_| ErrorKind::InvalidData.into())
    }

    /// The first position for which new sound still reaches the sound processor in time. The clock may
    /// have gone on since the last look at it, or go on before the processor looks at the sound.
    fn soonest(&self) -> i64 {
        let since = match self.stage {
            Stage::Playing { .. } if !self.held() => self.measured.elapsed(),
            Stage::Short(_) => Duration::ZERO,
            // The clock is held with sound for the time after it, or at the place where it begins.
            _ => return self.position,
        };
        let us = i64::try_from(since.as_micros()).unwrap_or(i64::MAX);
        self.position.saturating_add(us).saturating_add(IN_TIME)
    }

    /// The time of a piece of sound for the sound processor.
    fn time_of_sound(&self, piece: &Piece) -> Result<u64> {
        let early = audio::early(piece.frame);
        ticks(self.on_clock(piece.pts).saturating_add(early))
    }

    /// The time of a picture for the TV's decoder.
    fn time_of_picture(&self, pts: i64) -> Result<u64> {
        if pts < self.origin {
            Ok(0)
        } else {
            ticks(self.on_clock(pts).saturating_add(EARLY))
        }
    }

    /// The chip's clock, held at the present position if the movie did without it until now.
    fn take_clock(
        &mut self,
        decoder: &Decoder,
        sound: Option<&Sound>,
        turn: Turn,
    ) -> Result<&mut Clock> {
        if self.clock.is_none() {
            // HDMI must have given back the outputs.
            let chip = match sound {
                Some(sound) => sound.player_chip()?,
                None => decoder.chip()?,
            };
            self.clock = Some(Clock::open(chip, self.clock_now()?, turn)?);
        }
        Ok(self.clock.as_mut().unwrap())
    }

    fn accepts_avc(&self, set: Sequence) -> bool {
        // These exact headers reached the end on the M60-D1 with
        // more distinct pictures on the chip than in Cast's local
        // software decoder. A server can offer a smoother conversion.
        set.fits()
            || (self.from_cast
                && matches!(
                    (set.coded, set.references),
                    ([1440, 1088], 10)
                        | ([1552, 960], 15 | 16)
                        | ([1600, 960], 16)
                        | ([1664, 960], 14)
                        | ([1536, 1008], 16)
                ))
    }

    /// Check the incoming part independently of the display clock.
    /// Its first frame can arrive while the old part is still playing.
    /// The rate measured so far belongs to that old part. The size is the one in the headers: the
    /// shape of the dots can make a picture look wider or narrower than it is in the decoder.
    fn check_incoming_size(&mut self, head: &[u8]) -> Result<()> {
        let sizes = self.read_sizes(head);
        let mut all = sizes.into_iter().chain(self.shapes.pending());
        if let Some(size) = all.find(|size| !size.fits(self.code)) {
            let [width, height] = size.coded;
            let why = format!("incoming {width} x {height}, {:?}", self.code);
            return Err(Error::new(ErrorKind::Unsupported, why));
        }
        Ok(())
    }

    /// Remember how large the picture behind these headers is in the decoder. The answer has all of
    /// them.
    fn read_sizes(&mut self, head: &[u8]) -> Vec<Size> {
        // The rest of a picture that is partly in the queue has nothing new to say.
        if self.refused || self.is_writing() {
            return Vec::new();
        }
        let sizes = Size::all(self.code, head);
        if let Some(&size) = sizes.first() {
            self.shapes.measure(size);
        }
        sizes
    }

    pub fn put(
        &mut self,
        m: &mut Message,
        decoder: &mut Decoder,
        sound: Option<&mut Sound>,
        turn: Turn,
    ) -> Result<bool> {
        // The seal is behind the picture. Nothing below may take it for a part of that.
        if m.is_sealed && m.kind == Kind::Picture {
            self.take_seal(m)?;
        }
        // The headers and the kind of a picture are in front of its first encrypted byte. Whatever
        // looks like one behind that says nothing.
        let head = self.clear_head(&m.data);
        // Both the backlog and the chip take ownership of picture
        // bytes below. Reject impossible dimensions before either one.
        if m.kind == Kind::Picture
            && !self.refused
            && let Err(error) = self.check_incoming_size(head)
        {
            if self.is_ready {
                return Err(error);
            }
            self.refuse(&error, turn)?;
            return Ok(true);
        }
        // An adaptive stream can change its reference requirements without changing the
        // reported size. Inspect the compressed header before opening or feeding the decoder.
        if m.kind == Kind::Picture
            && self.code == Code::H264
            && !self.refused
            && !self.is_writing()
            && let Some(set) = sequences(head).find(|&set| {
                self.avc.header(set.timed);
                !self.accepts_avc(set)
            })
        {
            let [width, height] = set.coded;
            let why = format!(
                "H.264 {width} x {height}, {} reference pictures",
                set.references
            );
            let error = Error::new(ErrorKind::Unsupported, why);
            if self.is_ready {
                return Err(error);
            }
            self.refuse(&error, turn)?;
            return Ok(true);
        }
        let described = self.video.as_ref().map(Video::is_described);
        #[cfg(test)]
        let described = described.or_else(|| self.output.as_ref().map(|out| out.described));
        match m.kind {
            Kind::VideoReady => self.software_ready(m.pts),
            // The player has them, too.
            Kind::Picture | Kind::VideoEnd if self.refused => return Ok(true),
            Kind::Picture if described.is_none() => {
                match self.open_video(&m.data, decoder, sound.as_deref(), turn) {
                    Ok(video) => {
                        self.video = Some(video);
                        self.track = VideoTrack::Present;
                        self.answer = Some(Kind::VideoTaken);
                        self.wait_for_pictures(sound)?;
                        // That can have taken all the time of this look.
                        return Ok(false);
                    }
                    Err(error) => {
                        self.refuse(&error, Turn::start())?;
                        return Ok(true);
                    }
                }
            }
            Kind::Picture if m.pts < self.origin && self.code == Code::H264 && !is_needed(head) => {
                self.pace.note(m.pts);
                self.seal = None;
            }
            Kind::Picture
                if self.code == Code::Hevc && self.entry.misses(head, self.is_first()) =>
            {
                self.pace.note(m.pts);
                self.seal = None;
            }
            Kind::Picture if self.is_protected => {
                turn.check()?;
                if !self.write_protected((m.pts, &mut m.data), decoder, Instant::now())? {
                    return Ok(false);
                }
            }
            Kind::Picture => {
                turn.check()?;
                // Check before sending the picture to either chip queue.
                // The same packet may return if the decoder has no room.
                if self.code == Code::Hevc
                    && !self.hevc_checked
                    && !self.accepts_hevc_picture(
                        described.unwrap_or(false),
                        &m.data,
                        m.pts,
                        turn,
                    )?
                {
                    return Ok(true);
                }
                let bytes = m.data.len();
                if Backlog::is_for(self.code) {
                    if !self.backlog.has_room() {
                        return Ok(false);
                    }
                    // Behind others it waits for the next look.
                    let is_next = self.backlog.is_empty();
                    let data = std::mem::take(&mut m.data);
                    self.backlog.push(self.code, m.pts, data);
                    if is_next {
                        self.hand_over(Instant::now(), turn)?;
                    }
                } else if !self.give(m.pts, 0, &mut m.data, turn)? {
                    self.hevc_checked = self.code == Code::Hevc;
                    return Ok(false);
                }
                self.hevc_checked = false;
                self.supply
                    .picture(m.pts, bytes, self.position, Instant::now());
                self.shapes.note(m.pts);
                if self.runs()
                    && let Some(video) = &mut self.video
                {
                    video.play(turn)?;
                }
            }
            // The decoder would miss what is not clear yet.
            Kind::VideoEnd if self.locked.picture.is_some() => return Ok(false),
            Kind::VideoEnd => {
                if self.backlog.is_empty() {
                    let video = self.video.as_mut().ok_or(ErrorKind::InvalidData)?;
                    if !video.end(turn)? {
                        return Ok(false);
                    }
                    self.is_complete = true;
                }
                // Otherwise `hand_over` does that later.
                self.backlog.close();
                self.end = Some(Ending {
                    until: m.pts,
                    ..Ending::default()
                });
                self.supply.end_of_pictures();
            }
            Kind::SoundEnd => {
                self.supply.end_of_sound();
                return Ok(true);
            }
            Kind::Sound | Kind::Frame => {
                let piece = Piece::take(m)?;
                if let Some(piece) = self.put_sound(piece, decoder, sound, turn)? {
                    // The message comes again with the next look.
                    piece.give_back(m)?;
                    return Ok(false);
                }
                return Ok(true);
            }
            Kind::Volume => {
                let level = u32::try_from(m.pts).ok();
                let level = level.filter(|level| i64::from(*level) <= SILENT);
                self.quieter = level.ok_or(ErrorKind::InvalidData)?;
                if let Some(audio) = &self.audio
                    && let Some(sound) = sound
                {
                    sound.lower_player(audio.form.volume(self.quieter));
                }
                return Ok(true);
            }
            _ => return Err(ErrorKind::InvalidData.into()),
        }
        self.begin();
        Ok(true)
    }

    /// Whether no picture has gone into the queue yet.
    fn is_first(&self) -> bool {
        self.preroll.written == 0 && self.locked.picture.is_none()
    }

    /// Whether the clock runs.
    fn runs(&self) -> bool {
        matches!(self.stage, Stage::Playing { .. }) && !self.held()
    }

    /// Give a picture to the decoder, which shows it so much before its time. The answer is false if
    /// there is no room for it now.
    fn give(&mut self, pts: i64, early: i64, data: &mut Vec<u8>, turn: Turn) -> Result<bool> {
        let ticks = self.time_of_picture(pts - early)?;
        #[cfg(test)]
        if let Some(out) = &mut self.output {
            return Ok(out.put(data));
        }
        let video = self.video.as_mut().ok_or(ErrorKind::InvalidData)?;
        if !video.put(data, ticks)? {
            return Ok(false);
        }
        self.given(pts, turn)?;
        Ok(true)
    }

    /// The decoder has got another picture with this time.
    fn given(&mut self, pts: i64, turn: Turn) -> Result<()> {
        let video = self.video.as_mut().ok_or(ErrorKind::InvalidData)?;
        // A hidden one does not count. The decoder does not count it either.
        let [written, _] = video.counts();
        self.preroll.note(written, pts < self.position);
        // `supply` hears of this picture only after the decoder.
        if !self.supply.is_late() {
            self.on_time = written.saturating_sub(1);
        }
        self.pace.note(pts);
        if self.code == Code::H264 {
            if let Some(rate) = self.avc.note(pts)
                && matches!(
                    self.stage,
                    Stage::Playing { .. } | Stage::Short(_) | Stage::Opening(_)
                )
                && let Some(size) = self.shapes.incoming_size()
                && let Err(error) = video.raise((size, rate), turn)
            {
                turn.check()?;
                note!("media: AVC rate {rate}: {error}");
            }
        } else if let Some(rate) = self.pace.highest() {
            video.set_rate(rate);
        }
        Ok(())
    }

    /// How many pictures the decoder has got, with the hidden ones of VP8.
    fn work_so_far(&self) -> u32 {
        self.video.as_ref().map_or(0, |video| video.work()[0])
    }

    /// Give the decoder those of the pictures in the backlog that it may have now, and leave out what
    /// it is too slow for.
    fn hand_over(&mut self, now: Instant, turn: Turn) -> Result<()> {
        let Some(video) = &self.video else {
            return Ok(());
        };
        let pulse = match self.stage {
            Stage::Playing { .. } if !self.held() => Pulse::Runs,
            Stage::Filling(_) => Pulse::Waits,
            Stage::Opening(opening) if opening.waits_for_picture() => Pulse::Waits,
            _ => Pulse::Stands,
        };
        let gap = (self.backlog).look(video.work(), self.position, pulse, now);
        if let Some(gap) = gap {
            if pulse == Pulse::Waits {
                self.begins_at = self.backlog.first();
            }
            self.gaps += 1;
            if self.gaps <= GAPS {
                let ms = self.position.saturating_sub(self.origin) / 1000;
                let (count, late) = (gap.count, gap.late / 1000);
                note!("media: {count} pictures left out at {ms} ms, the decoder is {late} ms late");
            }
        }
        let mut bytes = 0;
        while bytes < BATCH
            && !turn.full()
            && let Some((mut picture, early)) = self.backlog.take()
        {
            let before = self.work_so_far();
            bytes += picture.data.len();
            if !self.give(picture.pts, early, &mut picture.data, turn)? {
                self.backlog.put_back(picture, self.is_writing());
                break;
            }
            let count = self.work_so_far().wrapping_sub(before);
            self.backlog.given(picture.pts, count);
        }
        if !self.is_complete
            && self.backlog.is_over()
            && let Some(video) = &mut self.video
        {
            self.is_complete = video.end(turn)?;
        }
        Ok(())
    }

    fn open_video(
        &mut self,
        picture: &[u8],
        decoder: &mut Decoder,
        sound: Option<&Sound>,
        turn: Turn,
    ) -> Result<Video> {
        decoder.check(self.first)?;
        self.check_limits()?;
        let form = self.form(picture)?;
        self.take_clock(decoder, sound, turn)?;
        decoder.open(form, Some(self.first))
    }

    /// What this movie sends into the decoder, by its first picture.
    fn form(&self, picture: &[u8]) -> Result<Form> {
        let is_described = self.code == Code::Hevc && self.is_described(picture);
        if self.is_protected && (is_described || Backlog::is_for(self.code)) {
            // Both would have to change bytes that are still encrypted, see `feed`.
            let what = "a protected movie can only be in plain H.264 or HEVC";
            return Err(Error::new(ErrorKind::Unsupported, what));
        }
        if is_described {
            description::check_headers(picture)?;
        }
        if is_described && !dolby::is_ready() {
            let what = "the picture processor is not ready for Dolby Vision";
            return Err(Error::new(ErrorKind::Unsupported, what));
        }
        Ok(Form {
            code: self.code,
            is_described,
        })
    }

    /// The sender can try another decoder until it has received
    /// VideoReady. After that, an unsupported change ends this title.
    fn accepts_hevc_picture(
        &mut self,
        described: bool,
        data: &[u8],
        pts: i64,
        turn: Turn,
    ) -> Result<bool> {
        // Only opening the decoder selects the color processing. An
        // adaptive stream can cross that boundary without changing size.
        let result = if description::is_needed(data) != described && super::hevc::has_slice(data) {
            Err(Error::new(
                ErrorKind::Unsupported,
                "the HEVC stream changed Dolby Vision requirements",
            ))
        } else if described {
            description::check_headers(data).and_then(|()| self.vision_rate.note(pts))
        } else {
            Ok(())
        };
        if let Err(error) = result {
            if self.is_ready {
                return Err(error);
            }
            self.refuse(&error, turn)?;
            return Ok(false);
        }
        Ok(true)
    }

    /// Whether the decoder takes pictures like these and is about fast enough for them, as far as they
    /// are known. No picture ever comes out if they are too large, and the player would wait for it.
    fn check_limits(&mut self) -> Result<()> {
        if self.video.as_ref().is_some_and(Video::is_described) {
            description::check_rate(self.pace.rate())?;
        }
        let Some([width, height]) = self.shapes.size_at(self.position) else {
            return Ok(());
        };
        let most = self.code.attempt([width, height]).unwrap_or(0);
        let rate = self.pace.rate().unwrap_or(1);
        if rate > most.into() {
            let what = format!("{width} x {height}, {rate} per second, {:?}", self.code);
            return Err(Error::new(ErrorKind::Unsupported, what));
        }
        Ok(())
    }

    /// The decoder is open for the first picture. Give it some time for the others, because that has
    /// taken longer than the wait that began with the sound. If the sound plays already, it stops
    /// here and goes on together with the picture.
    fn wait_for_pictures(&mut self, sound: Option<&mut Sound>) -> Result<()> {
        let now = Instant::now();
        if self.stage == Stage::Empty {
            return Ok(());
        }
        if matches!(self.stage, Stage::Playing { .. }) && !self.held() {
            self.hold(true, sound, now, Turn::start())?;
        }
        self.stage = Stage::Filling(now + PREROLL);
        Ok(())
    }

    /// Leave the pictures to the player, from the first one on. It still has all of them. Those of a
    /// protected movie are of no use to it.
    fn refuse(&mut self, error: &Error, turn: Turn) -> Result<()> {
        if self.is_protected {
            return Err(Error::other(format!("a protected movie: {error}")));
        }
        note!("media: not in the TV's decoder: {error}");
        self.video = None;
        self.backlog = Backlog::default();
        self.losses = None;
        self.refused = true;
        self.is_complete = false;
        self.end = None;
        self.supply.end_of_pictures();
        self.track = VideoTrack::Expected;
        self.answer = Some(Kind::VideoRefused);
        if matches!(self.stage, Stage::Opening(_)) {
            let at = self.clock_now()?;
            if let Some(clock) = &mut self.clock {
                clock.hold(turn)?;
                clock.set(at, turn)?;
            }
            self.stage = Stage::Filling(Instant::now());
        }
        Ok(())
    }

    /// Whether another form of the sound has to wait until the one before it has played to its end.
    fn plays_out(&mut self) -> bool {
        // Nothing more of that will come, so the clock must not wait for it.
        self.supply.changing_sound();
        let goes_on = match self.stage {
            Stage::Playing { .. } => true,
            // What the pictures lack is perhaps behind this sound.
            Stage::Short(_) => self.supply.goes_on(self.position, Instant::now()),
            _ => false,
        };
        // On a paused movie it would hold up everything behind it for as long as the pause.
        goes_on && !self.held() && !self.unheard.is_over(self.position)
    }

    /// Only at the held origin of a timeline. Track switches,
    /// presentation changes and resumes must not rewind the clock.
    fn sound_lead(&self) -> Option<Lead> {
        if self.position != self.origin
            || self.samples_sent != 0
            || !matches!(self.stage, Stage::Empty | Stage::Filling(_))
        {
            return None;
        }
        Some(if self.first == self.number && self.origin == 0 {
            Lead::Title
        } else {
            Lead::Seek
        })
    }

    /// Send this sound on. It comes back if it has to wait.
    fn put_sound(
        &mut self,
        mut piece: Piece,
        decoder: &mut Decoder,
        sound: Option<&mut Sound>,
        turn: Turn,
    ) -> Result<Option<Piece>> {
        let sound = sound.ok_or_else(unavailable)?;
        let running = matches!(self.stage, Stage::Playing { .. }) && !self.held();
        let form = audio::Form::of(&piece);
        if self.audio.as_ref().is_some_and(|audio| audio.form != form) {
            // Another language or another quality can need another decoder. The sound before it plays
            // to its end first, a third of a second at most.
            if self.plays_out() {
                return Ok(Some(piece));
            }
            self.close_sound(decoder, sound, turn)?;
        }
        self.supply.sound(piece.end(), Instant::now());
        // Sound that comes too late would cost its room in the queue, see `packets`.
        let soonest = self.soonest();
        let is_in_time =
            piece.cut(soonest) && self.time_of_sound(&piece)? >= ticks(self.on_clock(soonest))?;
        if !is_in_time {
            return Ok(None);
        }
        self.forget_old_sound(soonest)?;
        if self.audio.is_none() {
            // Sound can first arrive after video has started. Keep
            // the current position and skip what is over by then.
            if running {
                if let Some(clock) = &mut self.clock {
                    clock.hold(turn)?;
                }
                self.measure(Instant::now(), turn)?;
            }
            if !piece.cut(self.position) {
                if running && let Some(clock) = &mut self.clock {
                    clock.run(turn)?;
                }
                return Ok(None);
            }
            self.open_sound(form, decoder, sound, turn)?;
        }
        let ticks = self.time_of_sound(&piece)?;
        let lead = self.sound_lead();
        turn.check()?;
        if !self.feed_sound(&piece, ticks, lead, decoder)? {
            return Ok(Some(piece));
        }
        self.samples_sent = self.samples_sent.saturating_add(piece.samples());
        self.unheard.keep(piece);
        if running && self.is_sound_shut() {
            // The clock is held since the sound was opened, and goes on when its decoder has some.
            self.wait(Instant::now());
        } else if running && let Some(audio) = &mut self.audio {
            audio.play(sound, self.track != VideoTrack::Absent, turn)?;
            self.run_clock(turn)?;
        }
        self.begin();
        Ok(None)
    }

    fn open_sound(
        &mut self,
        form: audio::Form,
        decoder: &mut Decoder,
        sound: &mut Sound,
        turn: Turn,
    ) -> Result<()> {
        if !decoder.is_sound_free() {
            return Err(Error::other("the sealed side is still at the sound before"));
        }
        self.take_clock(decoder, Some(sound), turn)?;
        let quieter = form.volume(self.quieter);
        self.audio = Some(Audio::open(sound, form, quieter, turn)?);
        Ok(())
    }

    /// The same for what waits for more sound before it goes on.
    fn forget_old_sound(&mut self, soonest: i64) -> Result<()> {
        let ticks = ticks(self.on_clock(soonest))?;
        if let Some(audio) = &mut self.audio {
            audio.queue(None).0.forget(ticks);
        }
        Ok(())
    }

    /// Open the sound with all that nobody has heard yet, if there is some.
    fn open_sound_again(
        &mut self,
        decoder: &mut Decoder,
        mut sound: Option<&mut Sound>,
        turn: Turn,
    ) -> Result<()> {
        let left: Vec<_> = self.unheard.from(self.position).collect();
        for piece in left {
            if self.audio.is_none() {
                let output = sound.as_deref_mut().ok_or_else(unavailable)?;
                self.open_sound(audio::Form::of(&piece), decoder, output, turn)?;
            }
            turn.check()?;
            let ticks = self.time_of_sound(&piece)?;
            if !self.feed_sound(&piece, ticks, None, decoder)? {
                return Err(Error::other(
                    "the new player could not take the queued sound",
                ));
            }
        }
        Ok(())
    }

    /// Give the decoder of the sound back, silently. The next one goes on at the same place.
    fn close_sound(&mut self, decoder: &mut Decoder, sound: &mut Sound, turn: Turn) -> Result<()> {
        observe("pausing outputs", || sound.player(false));
        if let Some(clock) = &mut self.clock {
            clock.hold(turn)?;
        }
        self.drop_sound(decoder);
        // It has the form for which `audio` was open, always.
        self.unheard = Unheard::default();
        Ok(())
    }

    /// The player needs a position before it can send even frame zero to the
    /// screen. Let it paint that frame with the first page of controls before
    /// starting the common clock. On the TV that first paint took up to 241 ms.
    fn software_ready(&mut self, pts: i64) {
        let first = self.track == VideoTrack::Expected;
        self.track = VideoTrack::Present;
        if first
            && self.refused
            && self.code == Code::H264
            && self.first == self.number
            && self.origin == 0
            && pts == 0
            && self.position == 0
            && !self.held()
            && self.answer.is_none()
            && matches!(self.stage, Stage::Empty | Stage::Filling(_))
        {
            // This single Held(0) is the reply to VideoReady. The usual
            // Clock follows when play starts, even if no further frame comes.
            self.answer = Some(Kind::Held);
            self.stage = Stage::Filling(Instant::now() + Duration::from_millis(250));
        }
    }

    fn begin(&mut self) {
        if self.stage == Stage::Empty {
            self.stage = Stage::Filling(Instant::now() + PREROLL);
        }
    }

    fn play(&mut self, sound: Option<&mut Sound>, now: Instant, turn: Turn) -> Result<()> {
        if let Some(audio) = &mut self.audio {
            audio.prepare_clock(self.clock.as_ref().ok_or(ErrorKind::NotConnected)?, turn)?;
            audio.play(
                sound.ok_or_else(unavailable)?,
                self.track != VideoTrack::Absent,
                turn,
            )?;
        }
        if let Some(video) = &mut self.video {
            video.play(turn)?;
        }
        self.run_clock(turn)?;
        self.stage = Stage::Playing {
            since: now,
            from: self.position,
        };
        self.report = now;
        Ok(())
    }

    /// Let the clock go, as soon as the first sound is at the outputs.
    fn run_clock(&mut self, turn: Turn) -> Result<()> {
        if let Some(wait) = self.audio.as_ref().map(Audio::takes)
            && !wait.is_zero()
        {
            sleep(wait);
        }
        if let Some(clock) = &mut self.clock {
            clock.run(turn)?;
        }
        Ok(())
    }

    /// Let the clock go, or have it wait for more of the movie.
    fn play_or_wait(&mut self, sound: Option<&mut Sound>, now: Instant, turn: Turn) -> Result<()> {
        if !self.is_locked() && self.supply.goes_on(self.position, now) {
            self.play(sound, now, turn)?;
        } else {
            self.wait(now);
        }
        Ok(())
    }

    /// Whether the clock goes on after a wait. A new piece in another size makes the decoder hand out
    /// what it still had of the one before, so any finished picture is not enough.
    fn goes_on(&mut self, now: Instant) -> bool {
        let status = (self.video.as_ref()).and_then(|video| Some((video, video.status().ok()?)));
        let is_finished = || {
            status
                .is_none_or(|(video, status)| video.is_past(self.on_time) && status.waiting() != 0)
        };
        (self.supply).goes_on_with(self.position, now, is_finished)
    }

    /// Hold the clock until the receiver has sent more. The decoder stays at work meanwhile. It could
    /// be late itself, with a full queue.
    fn hold_for_more(
        &mut self,
        decoder: &mut Decoder,
        mut sound: Option<&mut Sound>,
        now: Instant,
        turn: Turn,
    ) -> Result<()> {
        self.tell_outputs(sound.as_deref_mut(), Sound::player_waits)?;
        self.stop_clock(turn)?;
        self.measure(now, turn)?;
        self.wait(now);
        // Too many late packets have cost their room in the queue. A pause is the time for a new one.
        let waiting = self.audio.as_ref().map_or(0, Audio::waiting);
        if self.unheard.is_clogged(waiting) {
            note!("media: the sound opens again, because {waiting} bytes of it wait in its queue");
            self.tell_outputs(sound.as_deref_mut(), |outputs| outputs.player(false))?;
            self.drop_sound(decoder);
            self.open_sound_again(decoder, sound, turn)?;
        }
        Ok(())
    }

    /// The clock is held until the receiver has sent more.
    fn wait(&mut self, now: Instant) {
        self.waits += 1;
        if self.waits <= WAITS {
            let ms = self.position.saturating_sub(self.origin) / 1000;
            let ahead = self.supply.ahead(self.position);
            let [sound, pictures] =
                ahead.map(|ms| ms.map_or_else(|| "no".into(), |ms| format!("{ms} ms of")));
            let bytes = self.audio.as_ref().map_or(0, Audio::waiting);
            note!(
                "media: the clock waits at {ms} ms, with {sound} sound and {pictures} pictures, {bytes} bytes of sound in its queue"
            );
        }
        self.stage = Stage::Short(now);
    }

    /// The log names only the first `WAITS` one by one. This is for the end of the movie.
    pub fn sum_up(&self) {
        if let Some(turned) = &self.turned {
            turned.sum_up();
        }
        if self.waits != 0 {
            let (waits, waited) = (self.waits, self.waited);
            let bytes = self.audio.as_ref().map_or(0, Audio::waiting);
            note!(
                "media: the clock waited {waits} times, {waited:?} in all, {bytes} bytes of sound in its queue"
            );
        }
    }

    pub fn pause(&mut self, paused: bool, sound: Option<&mut Sound>, turn: Turn) -> Result<()> {
        let was = self.held();
        self.pauses += u32::from(paused && !self.paused);
        self.paused = paused;
        if was != self.held() {
            self.hold(paused, sound, Instant::now(), turn)?;
        }
        Ok(())
    }

    pub fn visibility(
        &mut self,
        visible: bool,
        decoder: &mut Decoder,
        mut sound: Option<&mut Sound>,
        turn: Turn,
    ) -> Result<()> {
        let away = !visible;
        if away == self.away {
            return Ok(());
        }
        if !visible {
            if !self.paused {
                self.hold(true, sound, Instant::now(), turn)?;
            }
            // HDMI needs the same pins. Release them even on a paused movie.
            self.drop_sound(decoder);
            if let Some(clock) = &mut self.clock {
                clock.hold(turn)?;
            }
            turn.check()?;
            self.away = true;
            return Ok(());
        }
        self.open_sound_again(decoder, sound.as_deref_mut(), turn)?;
        self.away = false;
        // The display has to find the movie again, a paused one as well.
        let now = Instant::now();
        let is_behind = self.video.as_ref().is_some_and(Video::had_another);
        let opening = match (self.is_ready, is_behind) {
            (true, _) => Opening::again(now),
            (false, true) => Opening::behind(now, false),
            (false, false) => Opening::new(now),
        };
        if let Some(video) = &mut self.video
            && matches!(
                self.stage,
                Stage::Playing { .. } | Stage::Opening(_) | Stage::Short(_)
            )
        {
            video.play(turn)?;
            self.stage = Stage::Opening(opening);
        } else if !self.paused {
            self.hold(false, sound, Instant::now(), turn)?;
        }
        Ok(())
    }

    fn hold(
        &mut self,
        paused: bool,
        sound: Option<&mut Sound>,
        now: Instant,
        turn: Turn,
    ) -> Result<()> {
        // A pause and resume can both arrive between two clock reports.
        self.pcm_progress = None;
        self.video_progress = None;
        if let Some(end) = &mut self.end {
            end.reset();
        }
        self.report = now;
        match self.stage {
            Stage::Playing { .. } if paused => {
                self.tell_outputs(sound, |outputs| outputs.player(false))?;
                self.stop_clock(turn)?;
                if let Some(video) = &mut self.video {
                    video.pause(turn)?;
                }
                self.measure(now, turn)?;
            }
            // The sound of a protected movie can have to become clear again.
            Stage::Playing { .. } if self.is_locked() => self.wait(now),
            // A sender without more has held it, and what came then is late. The decoder has to get to
            // work before the clock runs.
            Stage::Playing { .. } if self.supply.is_late() => {
                if let Some(video) = &mut self.video {
                    video.play(turn)?;
                }
                self.wait(now);
            }
            Stage::Playing { .. } => self.play(sound, now, turn)?,
            // It can have waited with open outputs, or its sound is on the way to them. A clock that
            // runs goes on, because a paused movie shows its first picture, too.
            Stage::Short(_) | Stage::Opening(_) if paused => {
                self.tell_outputs(sound, |outputs| outputs.player(false))?;
                if let Some(audio) = &mut self.audio {
                    audio.pause(turn)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The outputs hear that the clock stops, if this movie has them.
    fn tell_outputs(
        &self,
        sound: Option<&mut Sound>,
        order: impl FnOnce(&mut Sound),
    ) -> Result<()> {
        if self.audio.is_some() {
            let outputs = sound.ok_or_else(unavailable)?;
            observe("pausing outputs", || order(outputs));
        }
        Ok(())
    }

    /// The sound stops with the clock. This comes after `tell_outputs`.
    fn stop_clock(&mut self, turn: Turn) -> Result<()> {
        if let Some(clock) = &mut self.clock {
            clock.hold(turn)?;
        }
        if let Some(audio) = &mut self.audio {
            audio.pause(turn)?;
        }
        Ok(())
    }

    /// A frozen chip clock can keep the sender waiting long before the
    /// sound queue is full. Use the same limit as a blocked queue. Allow
    /// buffering without a deadline when no unplayed PCM is waiting.
    fn check_pcm(&mut self, now: Instant) -> Result<()> {
        if self.held()
            || !matches!(self.stage, Stage::Playing { .. })
            || self.unheard.is_over(self.position)
        {
            self.pcm_progress = None;
        } else if let Some((position, since)) = self.pcm_progress
            && position == self.position
        {
            if now.saturating_duration_since(since) >= STALLED {
                return Err(Error::new(
                    ErrorKind::TimedOut,
                    "sound clock stopped advancing",
                ));
            }
        } else {
            self.pcm_progress = Some((self.position, now));
        }
        Ok(())
    }

    /// The clock runs on when the decoder does not.
    fn check_video(&mut self, now: Instant) -> Result<()> {
        let running = matches!(self.stage, Stage::Playing { .. }) && !self.held();
        let due = self.time_of_picture(self.position)?;
        let late = self
            .video
            .as_ref()
            .filter(|video| running && video.is_late(due));
        let taken = late.map(|video| video.counts()[1]);
        if stands_still(&mut self.video_progress, taken, now) {
            return Err(Error::new(ErrorKind::TimedOut, "the video decoder stopped"));
        }
        Ok(())
    }

    fn measure(&mut self, now: Instant, turn: Turn) -> Result<()> {
        let next = match (&self.clock, self.stage) {
            (Some(clock), _) => {
                let since = i64::from(clock.now(turn)?) - i64::from(START);
                self.origin.saturating_add(since * 1000)
            }
            (None, Stage::Playing { since, from }) => {
                let us = now.saturating_duration_since(since).as_micros();
                from.saturating_add(i64::try_from(us).unwrap_or(i64::MAX))
            }
            _ => return Ok(()),
        };
        self.position = self.position.max(next);
        self.measured = now;
        self.unheard.heard(self.position);
        let ms = self.position.saturating_sub(self.origin) / 1000;
        if self.progress != 0 && ms >= self.progress {
            note!(
                "media: clock {ms} ms, {} stereo frames queued, {} bytes wait",
                self.samples_sent,
                self.audio.as_ref().map_or(0, Audio::waiting)
            );
            if let Some(video) = &self.video {
                video.report();
            }
            self.progress = if self.progress == 1_000 { 3_000 } else { 0 };
        }
        Ok(())
    }

    /// Bring the first picture to the screen, and then begin.
    fn follow_opening(
        &mut self,
        mut opening: Opening,
        decoder: &mut Decoder,
        sound: Option<&mut Sound>,
        now: Instant,
        turn: Turn,
    ) -> Result<()> {
        let at = self.clock_now()?;
        let first = self.begins_at.map(|pts| self.on_clock(pts) / 1000);
        let first = first.and_then(|ms| u32::try_from(ms).ok());
        let old = self.preroll.before_first(self.is_complete);
        let beginning = Beginning {
            at,
            first: first.unwrap_or(at).max(at),
            old: old.unwrap_or_default(),
            is_empty: old.is_none(),
            is_visible: self.on_display,
        };
        let is_locked = self.is_locked();
        #[cfg(test)]
        if let Some(out) = &mut self.output {
            out.beginning = Some(beginning);
            return Ok(());
        }
        let (Some(video), Some(clock)) = (&mut self.video, &mut self.clock) else {
            return Err(ErrorKind::InvalidData.into());
        };
        let progress = opening.follow(video, clock, beginning, now, turn)?;
        if progress == Progress::Ready && self.on_display {
            video.mark_seen();
        }
        match progress {
            Progress::Ready if !self.paused => self.play_or_wait(sound, now, turn)?,
            Progress::Opening | Progress::Ready => {
                // The clock stands until the display shows the movie. The sound uses that time.
                if !self.paused
                    && !opening.waits_for_picture()
                    && !is_locked
                    && let Some(audio) = &mut self.audio
                {
                    audio.prepare_clock(clock, turn)?;
                    audio.start(sound.ok_or_else(unavailable)?, true, turn)?;
                }
                self.stage = Stage::Opening(opening);
            }
            Progress::Nothing(decoded) => {
                let error = format!("no picture comes out, {decoded} are decoded");
                let error = Error::new(ErrorKind::TimedOut, error);
                if self.is_ready {
                    return Err(error);
                }
                decoder.distrust(self.first, video.had_another());
                self.refuse(&error, turn)?;
            }
        }
        Ok(())
    }

    /// Returns true once for a refusal that Cast cannot decode in
    /// software. The same wire reply also lets Web request conversion.
    pub fn follow(
        &mut self,
        link: &mut Link,
        decoder: &mut Decoder,
        mut sound: Option<&mut Sound>,
        now: Instant,
        turn: Turn,
    ) -> Result<bool> {
        turn.check()?;
        #[cfg(feature = "avc-timestamps")]
        if self.code == Code::H264
            && let Some(video) = &self.video
        {
            self.presentations.look(video, now);
        }
        if Backlog::is_for(self.code) {
            self.hand_over(now, turn)?;
        }
        if self.is_protected || decoder.is_sealing() {
            self.release(link, decoder, now, turn)?;
        }
        if !self.supply.expects_sound() {
            self.forget_old_sound(self.soonest())?;
            if let Some(audio) = &mut self.audio {
                audio.queue(None).0.end(self.supply.sound_ended())?;
            }
        }
        // How fast the pictures follow each other can come out late. The screen has none of them yet.
        if matches!(self.stage, Stage::Filling(_) | Stage::Opening(_))
            && !self.away
            && self.video.is_some()
            && let Err(error) = self.check_limits()
        {
            self.refuse(&error, turn)?;
        }
        // A first opening has its own clock rule. Once playing,
        // use the normal buffering path so the sender, outputs
        // and shared clock all agree about the hold.
        let active = self.code == Code::H264
            && self.is_ready
            && !self.refused
            && !self.held()
            && matches!(self.stage, Stage::Playing { .. } | Stage::Short(_));
        let covered = self.cover.waits(active, self.on_display, now);
        if covered && self.runs() {
            self.hold_for_more(decoder, sound.as_deref_mut(), now, turn)?;
        }
        let waits = matches!(self.stage, Stage::Short(_)) && !covered && !self.held();
        let goes_on = waits && !self.is_locked() && self.goes_on(now);
        match self.stage {
            Stage::Filling(at) if now >= at && !self.away => {
                let waits = self.track == VideoTrack::Expected && now < at + PATIENCE;
                let size = self.shapes.size_at(self.position);
                let nature = size.zip(self.pace.rate()).map(|(size, measured)| {
                    let rate = match self.code {
                        Code::H264 => self.avc.opening(measured, self.code.rate(size)),
                        _ => measured,
                    };
                    (size, rate)
                });
                if let Some(video) = &mut self.video {
                    let waits = !video.has_enough() && now < at + ENOUGH;
                    if nature.is_some() || !waits {
                        // It also plays a movie that it knows nothing about.
                        if let Some(nature) = nature
                            && let Err(error) = video.describe(nature, turn)
                        {
                            turn.check()?;
                            note!("media: {nature:?}: {error}");
                        }
                        // A paused movie shows its first picture, too.
                        video.play(turn)?;
                        let goes_on = nature.is_some() && video.goes_on();
                        self.stage = Stage::Opening(match video.had_another() {
                            true => Opening::behind(now, goes_on),
                            false => Opening::new(now),
                        });
                    }
                } else if !self.paused && !waits {
                    self.play_or_wait(sound.as_deref_mut(), now, turn)?;
                }
            }
            Stage::Opening(opening) if !self.away => {
                self.follow_opening(opening, decoder, sound.as_deref_mut(), now, turn)?;
            }
            Stage::Short(since) if goes_on => {
                let waited = now.saturating_duration_since(since);
                self.waited += waited;
                if self.waits <= WAITS {
                    note!("media: the clock goes on after {waited:?}");
                }
                self.play(sound.as_deref_mut(), now, turn)?;
            }
            _ => {}
        }
        let refused = self.answer == Some(Kind::VideoRefused) && self.code != Code::H264;
        if let Some(kind) = self.answer.take() {
            link.send(&Message::new(self.number, kind, 0))?;
        }
        if let (Some(losses), Some(video)) = (&mut self.losses, &self.video) {
            let has_begun = matches!(self.stage, Stage::Playing { .. } | Stage::Short(_));
            losses.look(video.left_out(), has_begun);
        }
        if !self.is_ready
            && let Some(video) = &mut self.video
            && video.has_picture()?
        {
            self.is_ready = true;
            self.place.begin(now);
            turn::proven();
            if video.had_another() {
                decoder.went_on();
            }
            link.send(&Message::new(self.number, Kind::VideoReady, 0))?;
        }
        self.copy_shown(decoder, now)?;
        self.watch.look(now, || Counts {
            size: self.shapes.size_at(self.position),
            at: self.position.saturating_sub(self.origin) / 1000,
            shown: self.video.as_ref().map_or(0, |video| video.shown()[0]),
            left_out: self.video.as_ref().map_or(0, Video::left_out) + self.backlog.left_out(),
            waits: self.waits,
            waited: self.waited,
            pauses: self.pauses,
        });
        // Keep the receiver informed even when a different input owns the
        // outputs. Mark a held position explicitly so the player can stop
        // interpolating immediately, even before another reading arrives.
        let waits = match self.stage {
            Stage::Opening(_) | Stage::Short(_) => true,
            // Sound that has played already waits for the first pictures.
            Stage::Filling(_) => self.position != self.origin,
            _ => false,
        };
        let mut held = self.held() || waits;
        if (held || matches!(self.stage, Stage::Playing { .. }))
            && now >= self.report
            && link.flush()?
        {
            if !held {
                self.measure(now, turn)?;
                if self.is_locked() || self.supply.is_short(self.position) {
                    self.hold_for_more(decoder, sound.as_deref_mut(), now, turn)?;
                    held = true;
                }
            }
            turn.check()?;
            self.check_pcm(now)?;
            self.check_video(now)?;
            let kind = if held { Kind::Held } else { Kind::Clock };
            link.send(&Message::new(self.number, kind, self.position))?;
            if let Some(losses) = &mut self.losses
                && let Some(report) = losses.report(
                    self.number,
                    self.backlog
                        .left_out()
                        .saturating_add(self.turned.as_ref().map_or(0, |s| s.omitted())),
                    || self.video.as_ref().map_or(0, |v| v.shown()[0]),
                )
            {
                link.send(&report)?;
            }
            if self.runs()
                && let Some(end) = &mut self.end
                && self.position >= end.until
                && let Some(video) = &self.video
                && end.finished(
                    now,
                    self.is_complete,
                    video.end_counts(),
                    Sound::picture_delay(sound.as_deref()),
                )?
                && self.displayed(now)
            {
                self.end = None;
                link.send(&Message::new(self.number, Kind::VideoDrained, 0))?;
            }
            self.report = now + if held { HELD } else { REPORT };
        }
        Ok(refused)
    }
}

#[cfg(test)]
mod tests;
