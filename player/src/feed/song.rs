// SPDX-License-Identifier: GPL-2.0-or-later
//! A song in the message format of Base.
//!
//! A local or remote file can supply decoded 48 kHz stereo. AAC frames carry their own
//! heads, so they go to the TV as they come, without a container
//! and without pictures. The time of a frame is counted in samples and not added up from rounded
//! microseconds: after an hour of songs those would be a twentieth of a second away from the clock.
//!
//! Songs that follow each other are one stream for the TV. Only the first one sends a `Start`, and
//! each later one begins at the time where the one before has ended, see `follow`. The end of
//! a song is a `Kind::SoundEnd`. That is for `music`, which passes on only the last one: until then
//! the TV waits for more sound instead of letting its clock run on.
//!
//! Like a film, it is opened by the library thread and read by the reader thread.
use super::{bad, unsupported};
use crate::library::{self, Library, PATIENCE};
use lumo_line::cast::{
    media::{Kind, Message},
    sound::{Code, Frame, LONGEST},
};
use std::io::{ErrorKind, Read, Result};
use std::time::{Duration, Instant};

const BAD: &str = "This song could not be read.";
/// So much of a frame says how long it is.
const HEAD: usize = 7;
const PIECE: usize = 8 * 1024;

pub struct Song {
    song: library::Song,
    number: u32,
    /// What has come and is no message yet.
    data: Vec<u8>,
    /// Where the song begins on the time of the stream.
    zero: i64,
    /// The first place in it that somebody wants to hear, and the one of the first frame.
    from: i64,
    start: i64,
    /// So many samples have come since then, at this rate.
    samples: u64,
    rate: Option<u32>,
    /// The first frame, from the look at the beginning.
    ready: Option<Message>,
    leads: bool,
    done: bool,
}

fn micros(time: Duration) -> Result<i64> {
    i64::try_from(time.as_micros()).map_err(|_| bad())
}

impl Song {
    pub fn open(
        library: &mut dyn Library,
        id: &str,
        from: Duration,
        number: u32,
    ) -> library::Result<Self> {
        let song = library.song(id, from)?;
        Self::new(song, from, number).map_err(|_| BAD)
    }

    /// One without any sound fails here, while another song can still take its place.
    pub fn new(song: library::Song, from: Duration, number: u32) -> Result<Self> {
        let start = micros(song.from)?;
        let mut this = Self {
            song,
            number,
            data: Vec::new(),
            zero: 0,
            from: micros(from)?,
            start,
            samples: 0,
            rate: None,
            ready: None,
            leads: true,
            done: false,
        };
        this.ready = this.frame()?;
        if this.ready.is_none() {
            return Err(unsupported());
        }
        Ok(this)
    }

    /// Go on with the stream of the song before, which ends at this time.
    pub fn follow(&mut self, zero: i64) {
        self.leads = false;
        self.zero = zero;
    }

    /// The time in the song after the samples so far.
    fn place(&self) -> i64 {
        let rate = u64::from(self.rate.unwrap_or(1));
        self.start + (self.samples * 1_000_000 / rate) as i64
    }

    /// The next frame that somebody wants to hear, with its place in the song. `None` at the end.
    fn frame(&mut self) -> Result<Option<Message>> {
        if self.song.decoded {
            // Only the file decoder writes this stream. It starts at the
            // requested sample and emits whole little-endian stereo pairs.
            if self.from != self.start {
                return Err(bad());
            }
            let mut data = vec![0; PIECE];
            let bytes = self.song.stream.read(&mut data)?;
            if bytes == 0 {
                return Ok(None);
            }
            if !bytes.is_multiple_of(4) {
                return Err(bad());
            }
            data.truncate(bytes);
            self.rate = Some(48_000);
            let at = self.place();
            self.samples += (bytes / 4) as u64;
            return Ok(Some(Message {
                data,
                ..Message::new(self.number, Kind::Sound, at)
            }));
        }
        let until = Instant::now() + PATIENCE;
        loop {
            if let Some(length) = length(&self.data)?
                && length <= self.data.len()
            {
                let rest = self.data.split_off(length);
                let data = std::mem::replace(&mut self.data, rest);
                let frame = Frame::read(&data)
                    .filter(|frame| frame.code == Code::Aac)
                    .filter(|frame| self.rate.is_none_or(|rate| rate == frame.rate))
                    .ok_or_else(unsupported)?;
                self.rate = Some(frame.rate);
                let pts = self.place();
                self.samples += u64::from(frame.samples);
                if self.place() <= self.from {
                    continue;
                }
                return Ok(Some(Message {
                    data,
                    ..Message::new(self.number, Kind::Frame, pts)
                }));
            }
            if Instant::now() >= until {
                return Err(ErrorKind::TimedOut.into());
            }
            let before = self.data.len();
            self.data.resize(before + PIECE, 0);
            let count = self.song.stream.read(&mut self.data[before..]);
            self.data
                .truncate(before + count.as_ref().map_or(0, |count| *count));
            match count {
                // The server ends with a whole frame. Less than one is no sound.
                Ok(0) => return Ok(None),
                Err(e) if e.kind() != ErrorKind::Interrupted => return Err(e),
                _ => {}
            }
        }
    }

    /// `None` after the end of the song.
    pub fn message(&mut self) -> Result<Option<Message>> {
        if std::mem::take(&mut self.leads) {
            let start = Message::new(self.number, Kind::Start, self.zero + self.from);
            return Ok(Some(start));
        }
        if self.done {
            return Ok(None);
        }
        let next = match self.ready.take() {
            Some(first) => Some(first),
            None => self.frame()?,
        };
        Ok(Some(match next {
            Some(frame) => Message {
                pts: self.zero + frame.pts,
                ..frame
            },
            None => {
                self.done = true;
                Message::new(self.number, Kind::SoundEnd, self.zero + self.place())
            }
        }))
    }
}

/// How long the frame at the beginning is, as soon as its head is there.
pub(crate) fn length(data: &[u8]) -> Result<Option<usize>> {
    let Some(&[first, second, _, high, middle, low, _]) = data.first_chunk::<HEAD>() else {
        return Ok(None);
    };
    let length = usize::from(high & 3) << 11 | usize::from(middle) << 3 | usize::from(low >> 5);
    let is_frame = first == 0xff && second & 0xf6 == 0xf0 && (HEAD + 1..=LONGEST).contains(&length);
    is_frame.then_some(Some(length)).ok_or_else(unsupported)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;

    /// One frame of stereo in 48 kHz has 1024 samples. The decoder never sees these.
    pub(crate) fn sound(frames: usize) -> Vec<u8> {
        let length = 40;
        let mut frame = vec![0x55; length];
        frame[..HEAD].copy_from_slice(&[0xff, 0xf1, 0x4c, 0x80, 5, 0x1f, 0xfc]);
        assert_eq!(super::length(&frame).unwrap(), Some(length));
        frame.repeat(frames)
    }

    /// A stream that gives a few bytes at a time, as a network does.
    struct Drops(Cursor<Vec<u8>>);
    impl Read for Drops {
        fn read(&mut self, data: &mut [u8]) -> Result<usize> {
            let count = data.len().min(13);
            self.0.read(&mut data[..count])
        }
    }

    fn song(data: Vec<u8>, starts: Duration, from: Duration) -> Result<Song> {
        let stream = Box::new(Drops(Cursor::new(data)));
        let song = library::Song::aac(stream, starts);
        Song::new(song, from, 4)
    }

    fn all(song: &mut Song) -> Vec<(Kind, i64)> {
        let next = || song.message().unwrap();
        let mut all = Vec::new();
        all.extend(std::iter::from_fn(next).map(|m| (m.kind, m.pts)));
        all
    }

    #[test]
    fn an_hour_of_frames_ends_at_the_hour() {
        // 168750 frames of 1024 samples are 3600 s.
        let frames = 168_750;
        let stream = Box::new(Cursor::new(sound(frames)));
        let from = Duration::ZERO;
        let mut song = Song::new(library::Song::aac(stream, from), from, 4).unwrap();
        let all = all(&mut song);
        assert_eq!(all.len(), frames + 2);
        assert_eq!(
            all[..3],
            [(Kind::Start, 0), (Kind::Frame, 0), (Kind::Frame, 21_333)]
        );
        assert_eq!(all[frames + 1], (Kind::SoundEnd, 3_600_000_000));
    }

    #[test]
    fn a_later_place_leaves_out_what_the_server_sends_before_it() {
        let ms = Duration::from_millis;
        let mut late = song(sound(47), ms(3000), ms(3100)).unwrap();
        let all = all(&mut late);
        // The fifth frame is the first one that lasts longer.
        assert_eq!(
            all[..3],
            [
                (Kind::Start, 3_100_000),
                (Kind::Frame, 3_085_333),
                (Kind::Frame, 3_106_666)
            ]
        );
        assert_eq!(all.last(), Some(&(Kind::SoundEnd, 4_002_666)));
    }

    #[test]
    fn the_next_song_goes_on_without_another_start() {
        let mut next = song(sound(2), Duration::ZERO, Duration::ZERO).unwrap();
        next.follow(4_002_666);
        let expected = [
            (Kind::Frame, 4_002_666),
            (Kind::Frame, 4_023_999),
            (Kind::SoundEnd, 4_045_332),
        ];
        assert_eq!(all(&mut next), expected);
        assert!(next.message().unwrap().is_none());
    }

    #[test]
    fn what_is_no_song_fails_before_anybody_waits_for_it() {
        let zero = Duration::ZERO;
        for data in [
            vec![],
            b"<html>an error</html>".to_vec(),
            sound(1)[..20].to_vec(),
        ] {
            assert!(song(data, zero, zero).is_err());
        }
        // The rest of a frame at the end is no reason to stop the music.
        let mut data = sound(3);
        data.truncate(110);
        let mut short = song(data, zero, zero).unwrap();
        assert_eq!(all(&mut short).last(), Some(&(Kind::SoundEnd, 42_666)));
        let mut broken = sound(2);
        broken[40] = 0;
        let mut broken = song(broken, zero, zero).unwrap();
        let last = std::iter::repeat_with(|| broken.message()).find(Result::is_err);
        assert_eq!(last.unwrap().unwrap_err().kind(), ErrorKind::Unsupported);
    }
}
