// SPDX-License-Identifier: GPL-2.0-or-later
//! Private connections from the Cast library to the player and from there to the base, and from a
//! web app to the base.
//! No path, no choice of device, address or firmware function. A new connection belongs to
//! one run of the receiver. Each Start, including one after a seek, has a fresh number.
//!
//! A message has a header of 20 bytes and at most one chunk of samples, one compressed frame of
//! sound or one complete picture.
//! Both ends work without waiting. A partial message stays here until the socket is ready.
//!
//! The web engine is installed by itself, so an older or newer one talks to this base. Its side is
//! in web/movie/door.c. For it, those 20 bytes and the numbers of the kinds never change. Only the
//! Cast library, which always comes together with the base, sends something between the header and
//! the data, and says so in the header: a `Way`, and the place of a picture that is in the shared
//! `memory` and not behind the header. The player passes such a place on. A `Link` that has the
//! memory gives and takes whole pictures, as if there was no difference. A third word there is about a
//! protected movie, see `Message::is_sealed`. Only Lumo Player says of a film that its pictures lie on
//! their side, see `Message::of_rotated`.
use super::late::Way;
use super::memory::Memory;
use super::seal::{KeyName, NAME};
use super::sound::LONGEST as FRAME;
use super::video::Code;
use std::collections::VecDeque;
use std::io::{ErrorKind, IoSlice, Read, Result, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// The number inherited by the receiver, after the signer and the graphics helper.
pub const SOCKET: i32 = 5;
/// Signed little-endian stereo at 48 kHz. A quarter second fits a single PES packet.
pub const SOUND: usize = 48_000;
/// The prefix to skip when seeking or reopening the sound output. At 48 kHz
/// six stereo pairs span 125 microseconds. Keep only pairs at or after `from`.
pub fn sound_prefix(bytes: usize, pts: i64, from: i64) -> usize {
    if pts >= from {
        return 0;
    }
    let pairs = from.abs_diff(pts).saturating_mul(6).div_ceil(125);
    if pairs >= (bytes / 4) as u64 {
        bytes
    } else {
        pairs as usize * 4
    }
}

/// Room for an unusually large 4K picture that stands for itself, as at the start of a movie from
/// a disc. The TV's decoder ends a picture only when the next one begins, so two of these have to
/// fit into its queue of 12 MiB, which always keeps a little space.
pub const PICTURE: usize = 6 * 1024 * 1024 - 4096;
/// The width or the height of a picture: from one block of the decoder to a little more than 4K.
/// Even the narrowest one then has some lines on the screen.
pub const SIDE: std::ops::RangeInclusive<u16> = 16..=4096;
/// Allow startup references. The normal window then covers one packet
/// decoding and the next ready. During catch-up the player may already
/// hold both before asking for a third. The bridge still rejects any
/// grant more than IN_FLIGHT beyond the count it has actually sent.
pub const FIRST_PICTURES: u64 = 6;
pub const IN_FLIGHT: u64 = 2;
/// The number of the stream, the kind, the time and the length of the data.
const HEADER: usize = 20;
/// In the word with the kind: a `Way` follows the header.
const WITH_WAY: u32 = 1 << 31;
/// And a place in the memory, with the length in the header. No data follows.
const IN_MEMORY: u32 = 1 << 30;
/// And that a picture is encrypted, or that such pictures can come.
const SEALED: u32 = 1 << 29;
/// A header with everything that can follow it before the data.
const LONGEST: usize = HEADER + Way::BYTES + 4;
/// At most one waiting push per decoder, a control message per transition and a
/// little room for a seek while a write is in progress.
const LIMIT: usize = 2 * (PICTURE + SOUND) + 16 * LONGEST;
/// An empty queue keeps this much memory and gives the rest back. Nearly every picture fits. A
/// single large one would otherwise cost its memory in two programs until the end of the movie.
const KEPT: usize = 1024 * 1024;
/// So much may be on its way to the other program. The kernel takes twice of it for itself and the
/// data, which is enough for two of the large pictures that a film in 4K has every second or two.
/// With the usual 160 KB, one of them would need six rounds, and nobody could send anything else
/// until the last one.
const ON_THE_WAY: libc::c_int = 1024 * 1024;
/// How long a last Stop may take to leave.
const LEAVING: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Kind {
    Start = 1,
    Sound,
    Picture,
    Pause,
    Resume,
    Stop,
    /// From the base. The time reached by the TV.
    Clock,
    /// Playback failed. Cast also reports terminal failures in the other
    /// direction, with zero timestamp and the active stream number.
    Failed,
    /// The receiver has sent the last compressed picture. Drain any delayed frames.
    VideoEnd,
    /// The first picture has come out of a decoder. From the player: the base can start a
    /// video-only clock. From the base through the player to the receiver: the TV's decoder works and
    /// keeps the stream. So the player no longer needs its copies of what it has sent, nor the
    /// bytes of what follows.
    VideoReady,
    /// The sender paused or another input owns the screen. Do not advance
    /// the presentation clock between this and the next base report.
    Held,
    /// After VideoEnd, the screen has taken the last decoded frame.
    VideoDrained,
    /// Player to receiver only. For this stream, allow up to this many
    /// Picture messages in total. No request or reply goes to the base.
    VideoCredit,
    /// From the base through the player to the receiver, once for a stream with pictures.
    /// The TV's own decoder has it. From now on the socket alone limits how fast further
    /// pictures may come. No VideoCredit follows.
    VideoTaken,
    /// The same way, instead of VideoTaken or after it, but never after the base's VideoReady.
    /// The player has to decode this stream itself, from its first picture on. VideoCredit
    /// counts again.
    VideoRefused,
    /// Receiver to player and base. After Start: pictures will come, in which code, see
    /// `Message::code`, and of which movie, see `Message::first`. Before the picture that begins
    /// with it: the width and the height for which this and the following ones were made, see
    /// `Message::shape`.
    VideoShape,
    /// Receiver to player and base, any time after Start: where on the page the movie belongs, see
    /// `Message::area`. Without one, all of it is as large as the screen allows.
    VideoPlace,
    /// Instead of `Sound`: one frame of compressed sound for the TV's own decoder, see
    /// `super::sound`. A stream can change from one to the other.
    Frame = 18,
    /// Receiver to player and base. The frames from now on are to play so many quarter decibels below
    /// their own level, see `super::sound::SILENT`. A stream begins with 0. Plain samples come with
    /// their volume already in them.
    Volume,
    /// The receiver has sent the last sound. Without this, the base could not tell sound that is
    /// over from sound that is late, and it lets the movie wait for the latter. A web app also says
    /// it before a gap. The sound that follows counts again.
    SoundEnd = 20,
    /// Base reports the number of pictures left out so far in this stream.
    /// Cast receives changes from zero. Lumo Player also receives the first
    /// measured zero. Web cannot accept this message.
    LeftOut = 21,
    /// Web only. If Base offered "video-counts", a sink can ask once
    /// with zero after Start. Base answers for this stream with the
    /// cumulative numbers shown (high 32 bits) and omitted (low 32).
    /// Like clock reports these precede VideoDrained.
    VideoCounts = 22,
    /// From the base through the player to the receiver, for a protected stream: the time of a key is
    /// over, see `Message::key`. Its pictures wait. The receiver can ask the service for more time.
    KeyExpired = 23,
}

impl Kind {
    fn read(value: u32, length: usize) -> Result<Self> {
        let kind = match (value, length) {
            (1, 0) => Self::Start,
            (2, 4..=SOUND) if length.is_multiple_of(4) => Self::Sound,
            (3, 4..=PICTURE) => Self::Picture,
            (4, 0) => Self::Pause,
            (5, 0) => Self::Resume,
            (6, 0) => Self::Stop,
            (7, 0) => Self::Clock,
            (8, 0) => Self::Failed,
            (9, 0) => Self::VideoEnd,
            (10, 0) => Self::VideoReady,
            (11, 0) => Self::Held,
            (12, 0) => Self::VideoDrained,
            (13, 0) => Self::VideoCredit,
            (14, 0) => Self::VideoTaken,
            (15, 0) => Self::VideoRefused,
            (16, 0) => Self::VideoShape,
            (17, 0) => Self::VideoPlace,
            (18, 1..=FRAME) => Self::Frame,
            (19, 0) => Self::Volume,
            (20, 0) => Self::SoundEnd,
            (21, 0) => Self::LeftOut,
            (22, 0) => Self::VideoCounts,
            (23, 1..=NAME) => Self::KeyExpired,
            _ => return Err(ErrorKind::InvalidData.into()),
        };
        Ok(kind)
    }
}

#[derive(Debug)]
pub struct Message {
    pub number: u32,
    pub kind: Kind,
    /// Presentation time in microseconds, a cumulative count for VideoCredit, for VideoShape the
    /// numbers of a code and of a stream, or two lengths, for VideoPlace four of them, and for Volume
    /// quarter decibels. VideoCounts packs two unsigned counts.
    pub pts: i64,
    pub data: Vec<u8>,
    /// Of a packet from the Cast library.
    pub way: Option<Way>,
    /// Where a picture lies in the memory, with its length. `data` is empty then. A start has the
    /// place up to which nobody needs anything any more.
    pub place: Option<(u32, usize)>,
    /// Of a picture: it is encrypted, and its `Seal` is behind it, also in the memory. The same goes
    /// for a frame of sound, see `super::sound::pack`. Of the message with the code: this movie is
    /// protected. Its first pictures can still come without a seal. Only the TV's own decoder can
    /// have it, because nobody else can open the others.
    pub is_sealed: bool,
}

/// Two messages with the same content are the same, however they came.
impl PartialEq for Message {
    fn eq(&self, other: &Self) -> bool {
        let content = |m: &Self| (m.number, m.kind, m.pts, m.place, m.is_sealed);
        content(self) == content(other) && self.data == other.data
    }
}
impl Eq for Message {}

impl Message {
    pub fn new(number: u32, kind: Kind, pts: i64) -> Self {
        Self {
            number,
            kind,
            pts,
            data: Vec::new(),
            way: None,
            place: None,
            is_sealed: false,
        }
    }

    /// The time of this key is over.
    pub fn of_key(number: u32, name: KeyName) -> Self {
        Self {
            data: name.as_bytes().to_vec(),
            ..Self::new(number, Kind::KeyExpired, 0)
        }
    }

    /// The key in that message.
    pub fn key(&self) -> Option<KeyName> {
        KeyName::new(&self.data).filter(|_| self.kind == Kind::KeyExpired)
    }

    /// The first word about the pictures of a stream with which a movie begins.
    pub fn of_code(number: u32, code: Code) -> Self {
        Self::of_code_since(number, number, code)
    }

    /// The same after a seek: the movie began with the stream `first`.
    pub fn of_code_since(number: u32, first: u32, code: Code) -> Self {
        let both = i64::from(first) << 32 | code.number();
        Self::new(number, Kind::VideoShape, both)
    }

    // Player's header for a turned film lies in reserved low-word values below the
    // smallest shape. An old receiver refuses it before it shows a sideways
    // picture. The high word keeps the original stream across seeks.
    const ROTATED: u32 = 0x200;

    /// Clear compressed video with an orthogonal clockwise display turn.
    pub fn of_rotated(number: u32, first: u32, code: Code, degrees: u16) -> Self {
        let tag = Self::ROTATED | (u32::from(degrees / 90) << 4) | code.number() as u32;
        Self::new(
            number,
            Kind::VideoShape,
            i64::from(first) << 32 | i64::from(tag),
        )
    }

    /// Only the ordinary Player connection may use this header. The original
    /// stream, the codec and the clockwise angle.
    pub fn turned(&self) -> Option<(u32, Code, u16)> {
        let first = (self.pts >> 32) as u32;
        if self.kind != Kind::VideoShape || self.is_sealed || first == 0 {
            return None;
        }
        let tag = (self.pts as u32).checked_sub(Self::ROTATED)?;
        let quarters @ 1..=3 = tag >> 4 else {
            return None;
        };
        let code = Code::from_number(i64::from(tag & 15))?;
        Some((first, code, quarters as u16 * 90))
    }

    /// The same message for a movie that is protected.
    pub fn sealed(self) -> Self {
        Self {
            is_sealed: true,
            ..self
        }
    }

    /// The code in that message, or nothing if it is a shape or a code from a newer program.
    pub fn code(&self) -> Option<Code> {
        let code = Code::from_number(self.pts & i64::from(u32::MAX))?;
        (self.kind == Kind::VideoShape).then_some(code)
    }

    /// The stream with which the movie in that message began. No other movie of the same receiver
    /// has this number. The Web Engine does not say it, and no stream has the number 0.
    pub fn first(&self) -> Option<u32> {
        self.code()?;
        Some((self.pts >> 32) as u32).filter(|&first| first != 0)
    }

    /// Pictures of square dots would have this width and height.
    pub fn of_shape(number: u32, [width, height]: [u16; 2]) -> Self {
        let both = i64::from(width) << 16 | i64::from(height);
        Self::new(number, Kind::VideoShape, both)
    }

    /// The width and the height in a VideoShape, or nothing if a picture cannot be like that.
    pub fn shape(&self) -> Option<[u16; 2]> {
        let both = u32::try_from(self.pts).ok()?;
        let shape = [(both >> 16) as u16, both as u16];
        let is_possible = shape.iter().all(|side| SIDE.contains(side));
        (self.kind == Kind::VideoShape && is_possible).then_some(shape)
    }

    /// The left and the upper edge of a movie, its width and its height, in pixels of a page of
    /// 1920x1080. A part of it can be outside.
    pub fn of_area(number: u32, area: [i16; 4]) -> Self {
        let bytes = area.map(i16::to_le_bytes);
        let all = i64::from_le_bytes(std::array::from_fn(|i| bytes[i / 2][i % 2]));
        Self::new(number, Kind::VideoPlace, all)
    }

    /// These four in a VideoPlace, or nothing if there is no room for a picture.
    pub fn area(&self) -> Option<[i16; 4]> {
        let bytes = self.pts.to_le_bytes();
        let area @ [_, _, width, height] =
            std::array::from_fn(|i| i16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]));
        (self.kind == Kind::VideoPlace && width > 0 && height > 0).then_some(area)
    }

    /// How long the picture or the sound is, wherever it lies.
    fn length(&self) -> usize {
        self.place.map_or(self.data.len(), |(_, length)| length)
    }

    /// The header with what follows it before the data, and the length of both.
    fn header(&self) -> ([u8; LONGEST], usize) {
        let mut h = [0; LONGEST];
        let way = self.way.map_or(0, |_| WITH_WAY);
        let place = self.place.map_or(0, |_| IN_MEMORY);
        let sealed = if self.is_sealed { SEALED } else { 0 };
        let opcode = self.kind as u32 | way | place | sealed;
        h[..4].copy_from_slice(&self.number.to_le_bytes());
        h[4..8].copy_from_slice(&opcode.to_le_bytes());
        h[8..16].copy_from_slice(&self.pts.to_le_bytes());
        h[16..20].copy_from_slice(&(self.length() as u32).to_le_bytes());
        let mut end = HEADER;
        if let Some(way) = self.way {
            h[end..][..Way::BYTES].copy_from_slice(&way.to_bytes());
            end += Way::BYTES;
        }
        if let Some((place, _)) = self.place {
            h[end..][..4].copy_from_slice(&place.to_le_bytes());
            end += 4;
        }
        (h, end)
    }

    /// Where the data begins after a header that begins with these bytes.
    fn begin(h: &[u8]) -> usize {
        let kind = h.get(4..8).map_or([0; 4], |kind| kind.try_into().unwrap());
        let follows = |what, bytes| match u32::from_le_bytes(kind) & what {
            0 => 0,
            _ => bytes,
        };
        HEADER + follows(WITH_WAY, Way::BYTES) + follows(IN_MEMORY, 4)
    }

    fn read(h: &[u8]) -> Result<Self> {
        let number = u32::from_le_bytes(h[..4].try_into().unwrap());
        if number == 0 {
            return Err(ErrorKind::InvalidData.into());
        }
        let opcode = u32::from_le_bytes(h[4..8].try_into().unwrap());
        let pts = i64::from_le_bytes(h[8..16].try_into().unwrap());
        let length = u32::from_le_bytes(h[16..20].try_into().unwrap()) as usize;
        let mut rest = &h[HEADER..];
        let mut way = None;
        if opcode & WITH_WAY != 0 {
            let (bytes, after) = rest.split_first_chunk().ok_or(ErrorKind::InvalidData)?;
            (way, rest) = (Some(Way::from_bytes(bytes)), after);
        }
        let place = rest.first_chunk().filter(|_| opcode & IN_MEMORY != 0);
        let place = place.map(|bytes| (u32::from_le_bytes(*bytes), length));
        let is_sealed = opcode & SEALED != 0;
        let kind = Kind::read(opcode & !(WITH_WAY | IN_MEMORY | SEALED), length)?;
        if place.is_some() && !matches!(kind, Kind::Picture | Kind::Start) {
            return Err(ErrorKind::InvalidData.into());
        }
        let message = Self {
            number,
            kind,
            pts,
            data: vec![0; if place.is_some() { 0 } else { length }],
            way,
            place,
            is_sealed,
        };
        let can_be = matches!(kind, Kind::Picture | Kind::Frame) || message.code().is_some();
        if is_sealed && !can_be {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(message)
    }
}

/// What a connection does with a picture that is not behind its header.
#[derive(Debug)]
enum Places {
    /// Nobody here has shared a memory, so there cannot be one.
    Refused,
    /// Somebody else is going to take it.
    Passed,
    Shared(Memory),
}

#[derive(Debug)]
pub struct Link {
    file: UnixStream,
    header: [u8; LONGEST],
    message: Option<Message>,
    read: usize,
    pending: VecDeque<u8>,
    places: Places,
}

impl AsFd for Link {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

impl Link {
    pub fn new(file: UnixStream) -> Result<Self> {
        file.set_nonblocking(true)?;
        let room = ON_THE_WAY;
        // SAFETY: the option of an open socket, with a number of the size that it expects.
        let result = unsafe {
            libc::setsockopt(
                file.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_SNDBUF,
                (&raw const room).cast(),
                size_of_val(&room) as libc::socklen_t,
            )
        };
        if result != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self {
            file,
            header: [0; LONGEST],
            message: None,
            read: 0,
            pending: VecDeque::new(),
            places: Places::Refused,
        })
    }

    /// Let the pictures of this connection go through a memory that both ends have. One end only
    /// puts them there, and the other one only takes them.
    pub fn sharing(self, memory: Memory) -> Self {
        let places = Places::Shared(memory);
        Self { places, ..self }
    }

    /// For a program between those two. It gets the place of such a picture and no bytes.
    pub fn passing(self) -> Self {
        let places = Places::Passed;
        Self { places, ..self }
    }

    pub fn take(&mut self) -> Result<Option<Message>> {
        loop {
            let begin = Message::begin(&self.header[..self.read.min(LONGEST)]);
            if self.read == begin && self.message.is_none() {
                self.message = Some(Message::read(&self.header[..begin])?);
            }
            let rest = match &mut self.message {
                Some(m) => &mut m.data[self.read - begin..],
                None => &mut self.header[self.read..begin],
            };
            if rest.is_empty() {
                self.read = 0;
                return self.message.take().map(|m| self.fetch(m)).transpose();
            }
            match self.file.read(rest) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.read += n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(None),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }

    /// Take the bytes out of the memory if they are there.
    fn fetch(&self, mut m: Message) -> Result<Message> {
        match (&self.places, m.place) {
            (_, None) | (Places::Passed, _) => {}
            (Places::Refused, Some(_)) => return Err(ErrorKind::InvalidData.into()),
            (Places::Shared(memory), Some((place, length))) => {
                m.data = memory.take(place, length)?;
                m.place = None;
            }
        }
        Ok(m)
    }

    /// The first message of a stream. Nobody needs a picture from before it any more, even if the
    /// player had no use for some of them.
    pub fn start(&mut self, number: u32, pts: i64) -> Result<bool> {
        let place = match &self.places {
            Places::Shared(memory) => Some((memory.end(), 0)),
            _ => None,
        };
        self.send(&Message {
            place,
            ..Message::new(number, Kind::Start, pts)
        })
    }

    /// Send a message with these bytes, one part after the other: through the memory, or behind the
    /// header if that is full or missing.
    pub fn send_parts(&mut self, mut m: Message, parts: &[&[u8]]) -> Result<bool> {
        let place = match &mut self.places {
            Places::Shared(memory) => memory.put(parts),
            _ => None,
        };
        match place {
            Some(place) => m.place = Some((place, parts.iter().map(|part| part.len()).sum())),
            None => m.data = parts.concat(),
        }
        self.send(&m)
    }

    /// True when all messages are on their way. Keep control messages in order even
    /// if the previous picture is only halfway through the socket.
    pub fn send(&mut self, m: &Message) -> Result<bool> {
        if m.number == 0 {
            return Err(ErrorKind::InvalidInput.into());
        }
        Kind::read(m.kind as u32, m.length())?;
        if self.pending.len() + LONGEST + m.data.len() > LIMIT {
            return Err(ErrorKind::WouldBlock.into());
        }
        let (header, length) = m.header();
        let header = &header[..length];
        let mut gone = 0;
        // With nothing before it, a message leaves from where it is. A film in 4K has megabytes of them
        // per second, so only what does not fit any more is worth a copy.
        while gone == 0 && self.pending.is_empty() {
            let parts = [IoSlice::new(header), IoSlice::new(&m.data)];
            match self.file.write_vectored(&parts) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(n) => gone = n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        self.pending.extend(&header[gone.min(length)..]);
        self.pending.extend(&m.data[gone.saturating_sub(length)..]);
        self.flush()
    }

    /// A control message can be pending even after the last data push.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn flush(&mut self) -> Result<bool> {
        while !self.pending.is_empty() {
            match self.file.write(self.pending.as_slices().0) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(n) => {
                    self.pending.drain(..n);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(false),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        self.pending.shrink_to(KEPT);
        Ok(true)
    }

    /// A final Stop can be behind a large picture. Give the base a bounded
    /// chance to read it. It can be busy for more than a second with opening
    /// the decoder. On disconnect the base also releases the player, but
    /// then this run of the receiver has no other movie.
    pub fn finish(&mut self, number: u32) {
        use std::time::Instant;
        match self.send(&Message::new(number, Kind::Stop, 0)) {
            Ok(true) => return,
            Ok(false) => {}
            Err(_) => {
                // Even when the pending queue is full, never leave an
                // abandoned stream running with nobody left to flush it.
                let _ = self.file.shutdown(std::net::Shutdown::Both);
                return;
            }
        }
        let end = Instant::now() + LEAVING;
        let mut poll = libc::pollfd {
            fd: self.file.as_raw_fd(),
            events: libc::POLLOUT,
            revents: 0,
        };
        while Instant::now() < end {
            match self.flush() {
                Ok(true) => return,
                Ok(false) => {}
                Err(_) => break,
            }
            let remaining = end.saturating_duration_since(Instant::now());
            // SAFETY: poll has one valid entry, for this open connection.
            if unsafe { libc::poll(&mut poll, 1, remaining.as_millis() as i32) } <= 0 {
                break;
            }
        }
        let _ = self.file.shutdown(std::net::Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use super::super::seal::Seal;
    use super::*;

    #[test]
    fn split_header_and_body_and_a_second_message() {
        let (mut a, b) = UnixStream::pair().unwrap();
        let mut b = Link::new(b).unwrap();
        let way = Way {
            pushed: 1,
            passed: 2,
            idle: 3,
            blocked: u32::MAX,
        };
        for way in [None, Some(way), None] {
            let mut m = Message::new(23, Kind::Sound, -12);
            m.data = vec![1, 2, 3, 4];
            m.way = way;
            let (header, length) = m.header();
            let all = [&header[..length], &m.data].concat();
            assert_eq!(all.len(), way.map_or(24, |_| 40));
            // Also in the middle of a word, at the end of the header and of the way.
            for cut in 0..all.len() {
                a.write_all(&all[..cut]).unwrap();
                assert!(b.take().unwrap().is_none(), "{cut}");
                a.write_all(&all[cut..]).unwrap();
                let read = b.take().unwrap().unwrap();
                assert_eq!((&read, read.way), (&m, way), "{cut}");
            }
            let end = Message::new(23, Kind::Stop, 0);
            a.write_all(&all).unwrap();
            a.write_all(&end.header().0[..HEADER]).unwrap();
            assert_eq!(b.take().unwrap(), Some(m));
            assert_eq!(b.take().unwrap(), Some(end));
        }
        drop(a);
        assert_eq!(b.take().unwrap_err().kind(), ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_picture_in_the_memory_passes_a_program_that_does_not_have_it() {
        let (base, file) = Memory::new().unwrap();
        let memory = Memory::open(file.as_fd()).unwrap();
        let link = |file| Link::new(file).unwrap();
        let (a, b) = UnixStream::pair().unwrap();
        let (mut library, mut player) = (link(a).sharing(memory), link(b).passing());
        let (a, b) = UnixStream::pair().unwrap();
        let (mut from_player, mut base) = (link(a), link(b).sharing(base));
        let mut pass = |library: &mut Link| {
            library.flush().unwrap();
            while let Some(m) = player.take().unwrap() {
                // The player has no use for these.
                if m.pts >= 0 {
                    from_player.send(&m).unwrap();
                }
            }
            from_player.flush().unwrap();
        };
        let part = vec![3; 1 << 20];
        let picture = |pts| Message {
            way: Some(Way::default()),
            ..Message::new(5, Kind::Picture, pts)
        };
        assert!(library.start(5, 7).unwrap());
        assert!(
            library
                .send_parts(picture(1), &[&[1, 2], &part, &[4; 5]])
                .unwrap()
        );
        pass(&mut library);
        assert_eq!(base.take().unwrap(), Some(Message::new(5, Kind::Start, 7)));
        let read = base.take().unwrap().unwrap();
        assert_eq!((read.pts, read.way), (1, Some(Way::default())));
        assert!(read.data == [&[1, 2][..], &part, &[4; 5]].concat());
        // Too many of them. The last one goes behind its header, and nothing gets lost.
        for _ in 0..8 {
            library.send_parts(picture(-1), &[&part]).unwrap();
        }
        library.send_parts(picture(2), &[&part]).unwrap();
        assert!(library.has_pending() || base.take().unwrap().is_none());
        let read = loop {
            pass(&mut library);
            if let Some(read) = base.take().unwrap() {
                break read;
            }
        };
        assert!(read.pts == 2 && read.data == part);
        // The next stream has the whole memory again.
        library.start(6, 0).unwrap();
        pass(&mut library);
        assert_eq!(base.take().unwrap(), Some(Message::new(6, Kind::Start, 0)));
        assert!(library.send_parts(picture(3), &[&part]).unwrap());
        pass(&mut library);
        assert!(base.take().unwrap().unwrap().data == part);
    }

    #[test]
    fn an_encrypted_picture_keeps_its_seal_on_every_way() {
        let (base, file) = Memory::new().unwrap();
        let memory = Memory::open(file.as_fd()).unwrap();
        let link = |file| Link::new(file).unwrap();
        let bytes = [7; 64];
        let seal = Seal::new(b"key", &[1; 16], vec![], bytes.len()).unwrap();
        let picture = Message::new(5, Kind::Picture, 40).sealed();
        let (a, b) = UnixStream::pair().unwrap();
        let (mut library, mut player) = (link(a).sharing(memory), link(b).passing());
        let (a, b) = UnixStream::pair().unwrap();
        let (mut from_player, mut base) = (link(a), link(b).sharing(base));
        let parts = [&bytes[..], &seal.to_bytes()];
        library.send_parts(picture, &parts).unwrap();
        let passed = player.take().unwrap().unwrap();
        // The player knows what it is without a look at the bytes.
        assert!(passed.is_sealed && passed.place.is_some() && passed.data.is_empty());
        from_player.send(&passed).unwrap();
        // And one behind its header, as with a full memory.
        let data = parts.concat();
        from_player
            .send(&Message {
                place: None,
                data,
                ..passed
            })
            .unwrap();
        for _ in 0..2 {
            let mut read = base.take().unwrap().unwrap();
            assert!(read.is_sealed);
            assert_eq!(Seal::take(&mut read.data).unwrap(), seal);
            assert_eq!(read.data, bytes);
        }
    }

    #[test]
    fn only_the_code_of_a_movie_its_pictures_and_its_frames_can_be_protected() {
        let frame = Message {
            data: vec![0; 4],
            ..Message::new(5, Kind::Frame, 0)
        };
        for (message, is_right) in [
            (Message::of_code_since(5, 3, Code::Hevc), true),
            (Message::of_shape(5, [1920, 1080]), false),
            (Message::new(5, Kind::Start, 0), false),
            (Message::new(5, Kind::Stop, 0), false),
            (Message::new(5, Kind::SoundEnd, 0), false),
            (frame, true),
        ] {
            let message = message.sealed();
            let (header, length) = message.header();
            let read = Message::read(&header[..length]);
            assert_eq!(read.is_ok(), is_right, "{message:?}");
            // The data comes behind the header.
            if let Ok(read) = read {
                assert_eq!((read.kind, read.pts), (message.kind, message.pts));
                assert!(read.is_sealed && read.data.len() == message.data.len());
            }
        }
    }

    #[test]
    fn a_key_whose_time_is_over_has_its_name_in_the_message() {
        let name = KeyName::new(b"0123456789abcdef").unwrap();
        let (a, b) = UnixStream::pair().unwrap();
        let (mut base, mut player) = (Link::new(a).unwrap(), Link::new(b).unwrap());
        base.send(&Message::of_key(8, name)).unwrap();
        let read = player.take().unwrap().unwrap();
        assert_eq!((read.number, read.key()), (8, Some(name)));
        assert_eq!(Message::new(8, Kind::Clock, 0).key(), None);
    }

    #[test]
    fn a_program_without_the_memory_refuses_a_place() {
        let (a, b) = UnixStream::pair().unwrap();
        let (mut sender, mut base) = (Link::new(a).unwrap(), Link::new(b).unwrap());
        let picture = Message {
            place: Some((0, 100)),
            ..Message::new(1, Kind::Picture, 0)
        };
        assert!(sender.send(&picture).unwrap());
        let error = base.take().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
    }

    #[test]
    fn only_a_start_and_a_picture_can_have_a_place() {
        for (kind, is_right) in [
            (Kind::Start, true),
            (Kind::Stop, false),
            (Kind::Clock, false),
        ] {
            let m = Message {
                place: Some((0, 0)),
                ..Message::new(1, kind, 0)
            };
            let (header, length) = m.header();
            assert_eq!(length, HEADER + 4);
            assert_eq!(Message::read(&header[..length]).is_ok(), is_right);
        }
    }

    #[test]
    fn a_web_app_reads_and_writes_the_same_bytes_as_ever() {
        let (mut app, file) = UnixStream::pair().unwrap();
        let mut base = Link::new(file).unwrap();
        // The third kind is a picture. Number, kind, time and length, then the data.
        let picture = [
            [7, 0, 0, 0, 3, 0, 0, 0],
            [0x40, 0x42, 0x0f, 0, 0, 0, 0, 0],
            [4, 0, 0, 0, 0xa1, 0xa2, 0xa3, 0xa4],
        ];
        app.write_all(picture.as_flattened()).unwrap();
        let read = base.take().unwrap().unwrap();
        assert_eq!((read.number, read.kind), (7, Kind::Picture));
        assert_eq!((read.pts, read.way), (1_000_000, None));
        assert_eq!(read.data, [0xa1, 0xa2, 0xa3, 0xa4]);

        let clock = Message::new(7, Kind::Clock, 1_000_000);
        assert!(base.send(&clock).unwrap());
        let mut bytes = [0; 64];
        let length = app.read(&mut bytes).unwrap();
        let expected = [
            [7, 0, 0, 0, 7, 0, 0, 0, 0x40, 0x42],
            [0x0f, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ];
        assert_eq!(&bytes[..length], expected.as_flattened());
    }

    #[test]
    fn a_missing_stream_number_or_a_short_message_cannot_be_played() {
        let (mut sender, file) = UnixStream::pair().unwrap();
        let mut receiver = Link::new(file).unwrap();
        sender
            .write_all(&Message::new(0, Kind::Start, 12).header().0[..HEADER])
            .unwrap();
        assert_eq!(receiver.take().unwrap_err().kind(), ErrorKind::InvalidData);

        let (mut sender, file) = UnixStream::pair().unwrap();
        let mut receiver = Link::new(file).unwrap();
        let mut packet = Message::new(1, Kind::Picture, 12);
        packet.data = vec![0, 0, 1, 9, 0x10];
        sender.write_all(&packet.header().0[..HEADER]).unwrap();
        sender.write_all(&packet.data[..4]).unwrap();
        drop(sender);
        assert_eq!(
            receiver.take().unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
    }

    #[test]
    fn a_large_picture_and_a_pause_keep_their_order() {
        let (a, b) = UnixStream::pair().unwrap();
        let (mut a, mut b) = (Link::new(a).unwrap(), Link::new(b).unwrap());
        let mut frame = Message::new(66, Kind::Picture, 88);
        frame.data = vec![17; PICTURE];
        let pause = Message::new(66, Kind::Pause, 0);
        a.send(&frame).unwrap();
        a.send(&pause).unwrap();
        for expected in [frame, pause] {
            let mut read = None;
            for _ in 0..256 {
                a.flush().unwrap();
                read = b.take().unwrap();
                if read.is_some() {
                    break;
                }
            }
            assert_eq!(read, Some(expected));
        }
        assert!(a.flush().unwrap() && a.pending.capacity() < 2 * KEPT);
    }

    #[test]
    fn a_large_picture_of_4k_is_gone_at_once() {
        let limit = std::fs::read_to_string("/proc/sys/net/core/wmem_max").unwrap();
        // The kernel of this computer can allow less than the one of the TV.
        let room = limit.trim().parse::<usize>().unwrap().min(1024 * 1024);
        let (a, b) = UnixStream::pair().unwrap();
        let (mut a, mut b) = (Link::new(a).unwrap(), Link::new(b).unwrap());
        let mut picture = Message::new(1, Kind::Picture, 0);
        picture.data = vec![5; room];
        assert!(a.send(&picture).unwrap());
        assert_eq!(a.pending.capacity(), 0, "and without a copy");
        assert_eq!(b.take().unwrap(), Some(picture));
    }

    #[test]
    fn finishing_sends_stop_or_closes_an_exhausted_connection() {
        let (a, b) = UnixStream::pair().unwrap();
        let (mut a, mut b) = (Link::new(a).unwrap(), Link::new(b).unwrap());
        a.finish(9);
        assert_eq!(b.take().unwrap(), Some(Message::new(9, Kind::Stop, 0)));
        a.pending.resize(LIMIT, 0);
        a.finish(10);
        assert_eq!(b.take().unwrap_err().kind(), ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_stop_behind_a_picture_waits_for_a_reader_that_is_busy() {
        let (a, b) = UnixStream::pair().unwrap();
        let (mut a, mut b) = (Link::new(a).unwrap(), Link::new(b).unwrap());
        let mut picture = Message::new(4, Kind::Picture, 0);
        picture.data = vec![1; PICTURE];
        assert!(!a.send(&picture).unwrap());
        let reader = std::thread::spawn(move || {
            std::thread::sleep(LEAVING / 5);
            let messages = std::iter::from_fn(|| {
                loop {
                    match b.take() {
                        Ok(None) => std::thread::yield_now(),
                        Ok(m) => return m,
                        Err(_) => return None,
                    }
                }
            });
            messages.map(|m| m.kind).collect::<Vec<_>>()
        });
        a.finish(4);
        drop(a);
        assert_eq!(reader.join().unwrap(), [Kind::Picture, Kind::Stop]);
    }

    #[test]
    fn bad_lengths_are_refused_before_allocating() {
        let control = (1..=22).filter(|id| ![2, 3, 18].contains(id));
        for id in control {
            assert!(Kind::read(id, 0).is_ok() && Kind::read(id, 1).is_err());
        }
        // Whole pairs of samples only, and no more of anything than there is room for.
        for size in [0, 3, SOUND + 4] {
            assert!(Kind::read(Kind::Sound as u32, size).is_err());
        }
        for size in [0, 3, PICTURE + 1] {
            assert!(Kind::read(Kind::Picture as u32, size).is_err());
        }
        for size in [0, FRAME + 1] {
            assert!(Kind::read(Kind::Frame as u32, size).is_err());
        }
        // A frame can have any length.
        assert!(Kind::read(Kind::Frame as u32, 427).is_ok());
        for size in [0, NAME + 1] {
            assert!(Kind::read(Kind::KeyExpired as u32, size).is_err());
        }
        assert!(Kind::read(0, 0).is_err() && Kind::read(24, 0).is_err());
    }

    #[test]
    fn only_a_clear_stream_can_ask_for_a_quarter_turn() {
        for angle in [90, 180, 270] {
            let m = Message::of_rotated(17, 2, Code::H264, angle);
            assert_eq!(m.turned(), Some((2, Code::H264, angle)));
            assert_eq!((m.code(), m.shape()), (None, None));
            assert_eq!(m.sealed().turned(), None);
        }
        for other in [
            Message::of_shape(1, [720, 1280]),
            Message::of_code(2, Code::H264),
            Message::of_rotated(1, 0, Code::H264, 90),
            Message::of_rotated(1, 1, Code::H264, 0),
            Message::of_rotated(1, 1, Code::H264, 360),
            Message::new(
                1,
                Kind::Clock,
                Message::of_rotated(1, 1, Code::H264, 90).pts,
            ),
        ] {
            assert_eq!(other.turned(), None);
        }
    }

    #[test]
    fn a_shape_has_two_lengths_and_no_other_message_has_one() {
        let shape = Message::of_shape(7, [1920, 1080]);
        assert_eq!(shape.shape(), Some([1920, 1080]));
        for sides in [[4096, 16], [2160, 3840]] {
            assert_eq!(Message::of_shape(7, sides).shape(), Some(sides));
        }
        for sides in [[4097, 2160], [15, 1080], [1, u16::MAX]] {
            assert_eq!(Message::of_shape(7, sides).shape(), None);
        }
        for pts in [-1, 0, 1080, 1920 << 16, 1 << 32] {
            assert_eq!(Message::new(7, Kind::VideoShape, pts).shape(), None);
        }
        assert_eq!(Message::new(7, Kind::Clock, shape.pts).shape(), None);
    }

    #[test]
    fn a_place_has_four_lengths_and_room_for_a_picture() {
        for area in [
            [0, 0, 1920, 1080],
            [-200, 1000, 800, 160],
            [i16::MIN, -1, 1, i16::MAX],
        ] {
            let message = Message::of_area(7, area);
            assert_eq!((message.area(), message.shape()), (Some(area), None));
        }
        for area in [[0; 4], [192, 216, 0, 432], [192, 216, 768, -432]] {
            assert_eq!(Message::of_area(7, area).area(), None);
        }
        assert_eq!(Message::of_shape(7, [1920, 1080]).area(), None);
    }

    #[test]
    fn the_code_of_a_stream_is_no_shape() {
        for code in [Code::H264, Code::Hevc, Code::Vp9, Code::Vp8] {
            for first in [7, 1, u32::MAX] {
                let message = Message::of_code_since(7, first, code);
                assert_eq!((message.code(), message.shape()), (Some(code), None));
                assert_eq!(message.first(), Some(first));
            }
            assert_eq!(Message::of_code(7, code).first(), Some(7));
            // The Web Engine only says the code.
            let alone = Message::new(7, Kind::VideoShape, code.number());
            assert_eq!((alone.code(), alone.first()), (Some(code), None));
        }
        let shape = Message::of_shape(7, [160, 90]);
        assert_eq!((shape.code(), shape.first()), (None, None));
        assert_eq!(Message::new(7, Kind::VideoShape, 9).code(), None);
        assert_eq!(Message::new(7, Kind::Clock, 0).code(), None);
    }

    #[test]
    fn skip_whole_pairs_only_and_never_past_the_end() {
        assert_eq!(sound_prefix(3840, 12, 0), 0);
        assert_eq!(sound_prefix(3840, -1, 0), 4);
        assert_eq!(sound_prefix(3840, 0, 125), 24);
        assert_eq!(sound_prefix(3840, 0, 20_000), 3840);
        assert_eq!(sound_prefix(3840, i64::MIN, i64::MAX), 3840);
    }
}
