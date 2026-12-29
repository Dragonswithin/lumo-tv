// SPDX-License-Identifier: GPL-2.0-or-later
//! A film in the message format of Base. The instance owns its bytes
//! and does no rendering. Call it from the reader thread, never from
//! the page loop. A separate connection guard owns Pause and Stop.
//! `song` is the same for sound without a film.
pub mod song;
mod sound;
mod video;
use crate::library::{self, Data, Library, Wish};
use crate::matroska::{self, Format, Packet, Tracks};
use lumo_line::cast::media::{Kind, Message};
use std::collections::VecDeque;
use std::io::{Error, ErrorKind, Result};
use std::time::{Duration, Instant};
pub use video::DecoderLimit;

/// A profile 5 picture can be signaled only in the video packets.
/// A server that calls it SDR can preserve the wrong colors even
/// when asked to convert it. Never send it through the generic retry.
#[derive(Debug)]
struct NeedsVision;

impl std::fmt::Display for NeedsVision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(VISION)
    }
}

impl std::error::Error for NeedsVision {}

const VISION: &str = "This video needs Dolby Vision. Choose an HDR10 or SDR version.";

pub(crate) fn reason(e: &Error, fallback: &'static str) -> &'static str {
    if e.get_ref().is_some_and(|e| e.is::<NeedsVision>()) {
        VISION
    } else {
        fallback
    }
}

const BAD: &str = "The film could not be read.";
const REFUSED: &str = "Neither the file nor the server stream fits this TV.";
fn bad() -> Error {
    ErrorKind::InvalidData.into()
}
fn unsupported() -> Error {
    ErrorKind::Unsupported.into()
}

// Container handling ends here. Both files go through exactly the
// same checks on the actual compressed picture and track headers.
enum Movie {
    Matroska(Box<matroska::Movie>),
    Mp4(Box<crate::mp4::Movie>),
}

impl Movie {
    fn open(data: Data) -> Result<Self> {
        match data {
            Data::Mp4(movie) => Ok(Self::Mp4(movie)),
            data => Ok(Self::Matroska(Box::new(matroska::Movie::open(data)?))),
        }
    }

    fn can_seek(&self) -> bool {
        match self {
            Self::Matroska(movie) => movie.can_seek(),
            Self::Mp4(_) => true,
        }
    }

    fn tracks(&self) -> &Tracks {
        match self {
            Self::Matroska(movie) => &movie.tracks,
            Self::Mp4(movie) => &movie.tracks,
        }
    }

    fn seek(&mut self, to: Duration) -> Result<()> {
        match self {
            Self::Matroska(movie) => movie.seek(to),
            Self::Mp4(movie) => movie.seek(to),
        }
    }

    fn packet(&mut self) -> Result<Option<Packet>> {
        match self {
            Self::Matroska(movie) => movie.packet(),
            Self::Mp4(movie) => movie.packet(),
        }
    }
}

struct Stream {
    number: u32,
    first: u32,
    from: i64,
    held_picture: Option<i64>,
    video: video::Video,
    sound: Option<sound::Sound>,
    done: bool,
    ready: VecDeque<Message>,
}

pub struct Feed {
    movie: Movie,
    stream: Stream,
    converted: bool,
}

impl Feed {
    /// A bad or excessive set of references can be known only
    /// after opening the container. Ask once for converted pictures.
    pub fn open(library: &mut dyn Library, wish: &Wish, number: u32) -> library::Result<Self> {
        let data = library.open(wish)?;
        let converted = data.video_converted();
        match Self::new(data, wish.from, number) {
            Ok(feed) => Ok(feed),
            Err(e) if !converted && e.get_ref().is_some_and(|e| e.is::<NeedsVision>()) => {
                let data = library.alternate_picture(wish)?.ok_or(VISION)?;
                // One attempt. A second mislabeled source cannot loop.
                Self::new(data, wish.from, number).map_err(|e| reason(&e, REFUSED))
            }
            Err(e) if e.kind() == ErrorKind::Unsupported => {
                if converted {
                    Err(REFUSED)
                } else {
                    Self::convert(library, wish, number)
                }
            }
            Err(e) => Err(reason(&e, BAD)),
        }
    }

    /// The same single fallback is available on a decoder refusal.
    pub fn convert(library: &mut dyn Library, wish: &Wish, number: u32) -> library::Result<Self> {
        let data = library.convert(wish)?;
        let mut feed = Self::new(data, wish.from, number).map_err(|e| reason(&e, REFUSED))?;
        feed.converted = true;
        Ok(feed)
    }

    pub fn converted(&self) -> bool {
        self.converted
    }

    /// No Start can leave the player before the first key picture
    /// and its configuration have passed admission together.
    pub fn new(data: Data, from: Duration, number: u32) -> Result<Self> {
        let converted = data.video_converted();
        let mut movie = Movie::open(data)?;
        if movie.can_seek() && !from.is_zero() {
            movie.seek(from)?;
        }
        let stream = Stream::open(&mut movie, number, number, from)?;
        Ok(Self {
            movie,
            stream,
            converted,
        })
    }

    pub fn can_seek(&self) -> bool {
        self.movie.can_seek()
    }

    /// Only this exact open file can retain the original movie
    /// number when starting another stream on the same decoder.
    pub fn seek(&mut self, number: u32, from: Duration) -> Result<()> {
        if number == self.stream.number || number == self.stream.first || number == 0 {
            return Err(bad());
        }
        self.movie.seek(from)?;
        self.stream = Stream::open(&mut self.movie, number, self.stream.first, from)?;
        Ok(())
    }

    pub fn message(&mut self) -> Result<Option<Message>> {
        let until = Instant::now() + library::PATIENCE;
        loop {
            if let Some(msg) = self.stream.ready.pop_front() {
                return Ok(Some(msg));
            }
            if self.stream.done {
                return Ok(None);
            }
            if Instant::now() >= until {
                return Err(ErrorKind::TimedOut.into());
            }
            self.stream.read(&mut self.movie)?;
        }
    }
}

impl Stream {
    fn open(movie: &mut Movie, number: u32, first: u32, from: Duration) -> Result<Self> {
        if number == 0 {
            return Err(bad());
        }
        let from = i64::try_from(from.as_micros()).map_err(|_| bad())?;
        let video = video::Video::new(&movie.tracks().video, movie.can_seek())?;
        let sound = movie
            .tracks()
            .sound
            .as_ref()
            .map(sound::Sound::new)
            .transpose()?;
        let ready = VecDeque::from([
            Message::new(number, Kind::Start, from),
            Message::of_code_since(number, first, video.code),
        ]);
        let mut stream = Self {
            number,
            first,
            from,
            held_picture: match movie {
                Movie::Mp4(file) => file.held_picture(from)?,
                Movie::Matroska(_) => None,
            },
            video,
            sound,
            ready,
            done: false,
        };
        let until = Instant::now() + library::PATIENCE;
        for _ in 0..1024 {
            if Instant::now() >= until {
                return Err(ErrorKind::TimedOut.into());
            }
            stream.read(movie)?;
            if stream.video.started() {
                return Ok(stream);
            }
            // Never accumulate more than a bounded lead before video.
            if stream.done || stream.ready.len() > 128 {
                return Err(unsupported());
            }
        }
        Err(unsupported())
    }

    fn read(&mut self, movie: &mut Movie) -> Result<()> {
        let number = self.number;
        let Some(packet) = movie.packet()? else {
            if !self.video.started() {
                return Err(unsupported());
            }
            if let Some(end) = self.sound.as_ref().and_then(|s| s.end) {
                self.ready
                    .push_back(Message::new(number, Kind::SoundEnd, end));
            }
            let end = match movie {
                Movie::Mp4(file) => file.video_end()?,
                Movie::Matroska(_) => self.video.end()?,
            };
            if end < self.from {
                return Err(bad());
            }
            self.ready
                .push_back(Message::new(number, Kind::VideoEnd, end));
            self.done = true;
            return Ok(());
        };
        match packet.format {
            Format::Sound(_) => {
                if let Some(frame) = self
                    .sound
                    .as_mut()
                    .ok_or_else(bad)?
                    .frame(number, &packet, self.from)?
                {
                    self.ready.push_back(frame);
                }
            }
            Format::Video(..) => {
                let pts = packet.pts;
                if let Some((shape, mut picture)) = self.video.picture(number, packet)? {
                    // Base hides pictures older than the seek. Let the
                    // last one out for the rest of its display interval.
                    if self.held_picture == Some(pts) {
                        picture.pts = self.from;
                        self.held_picture = None;
                    }
                    self.ready.extend(shape);
                    self.ready.push_back(picture);
                }
            }
        }
        Ok(())
    }
}
