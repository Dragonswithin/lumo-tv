// SPDX-License-Identifier: GPL-2.0-or-later
//! The sound that the sound processor has already and nobody has heard yet.
//!
//! HDMI needs the same output pins, so a change of input closes the player and everything in its
//! queue is lost. `Unheard` keeps that sound, and `Movie` sends it again when Chromecast comes back.
//! Without that, each visit to another input would leave a gap in the movie.
//!
//! A `Piece` is what the player sends at a time: plain stereo that can be cut between any two samples,
//! or one compressed frame, which is only good as a whole. A frame of a protected film stays here as it
//! came, encrypted and with its seal. When it is sent again, it is also decrypted again.
use super::packets::{HEAD, PART};
use lumo_line::cast::media::{Kind, Message, SOUND, sound_prefix};
use lumo_line::cast::seal::Seal;
use lumo_line::cast::sound::{Frame, pack, unpack};
use std::collections::VecDeque;
use std::io::{ErrorKind, Result};

/// One second is more than the receiver's lead plus its largest single push. Tiny pieces have a
/// limit of their own. Neither limit depends on the times that somebody else has written.
const BYTES: usize = 4 * SOUND;
const PIECES: usize = 512;
/// So much sound may keep its room in the queue without use: a third of a second of plain sound, an
/// eighth of the queue.
const CLOGGED: usize = 4 * PART;

/// Sound with its time in the movie, in microseconds.
#[derive(Clone)]
pub(super) struct Piece {
    pub pts: i64,
    pub data: Vec<u8>,
    /// What the head of a compressed frame says. Nothing for plain samples.
    pub frame: Option<Frame>,
    /// Of an encrypted frame.
    pub seal: Option<Seal>,
}

impl Piece {
    /// Take the sound out of a message. A frame that nobody can read gets no further than here.
    pub fn take(m: &mut Message) -> Result<Self> {
        let (frame, seal) = match m.kind {
            Kind::Sound if !m.is_sealed => (None, None),
            Kind::Frame if m.is_sealed => {
                let (frame, seal) = unpack(&mut m.data)?;
                (Some(frame), Some(seal))
            }
            Kind::Frame => {
                let frame = Frame::read(&m.data).ok_or(ErrorKind::InvalidData)?;
                (Some(frame), None)
            }
            _ => return Err(ErrorKind::InvalidData.into()),
        };
        Ok(Self {
            pts: m.pts,
            data: std::mem::take(&mut m.data),
            frame,
            seal,
        })
    }

    /// Back into the message that it came from, which has to wait.
    pub fn give_back(self, m: &mut Message) -> Result<()> {
        m.pts = self.pts;
        m.data = match self.frame.zip(self.seal) {
            Some((frame, seal)) => {
                pack(frame.code, &self.data, &seal).ok_or(ErrorKind::InvalidData)?
            }
            None => self.data,
        };
        Ok(())
    }

    /// How many samples it has on each side at the outputs. The player makes stereo of every form.
    pub fn samples(&self) -> u32 {
        self.frame
            .map_or(self.data.len() as u32 / 4, |frame| frame.samples)
    }

    /// When it is over, in microseconds.
    pub fn end(&self) -> i64 {
        let span = match self.frame {
            Some(frame) => frame.span(),
            None => i64::from(self.samples()) * 125 / 6,
        };
        self.pts.saturating_add(span)
    }

    /// Leave out what is over at this time, and say whether something is left.
    pub fn cut(&mut self, from: i64) -> bool {
        let Some((pts, before)) = self.left(from) else {
            return false;
        };
        self.data.drain(..before);
        self.pts = pts;
        true
    }

    /// The time of the first part that is not over then, and how many bytes come before it.
    fn left(&self, from: i64) -> Option<(i64, usize)> {
        if self.frame.is_some() {
            return (self.end() > from).then_some((self.pts, 0));
        }
        let before = sound_prefix(self.data.len(), self.pts, from);
        (before < self.data.len()).then_some((self.pts.max(from), before))
    }
}

#[derive(Default)]
pub(super) struct Unheard {
    pieces: VecDeque<Piece>,
    bytes: usize,
}

impl Unheard {
    pub fn keep(&mut self, piece: Piece) {
        self.bytes += piece.data.len();
        self.pieces.push_back(piece);
        while self.bytes > BYTES || self.pieces.len() > PIECES {
            self.remove();
        }
    }

    fn remove(&mut self) {
        self.bytes -= self.pieces.pop_front().unwrap().data.len();
    }

    /// The movie has come this far.
    pub fn heard(&mut self, until: i64) {
        while (self.pieces.front()).is_some_and(|piece| piece.left(until).is_none()) {
            self.remove();
        }
    }

    /// Whether much of the so many bytes in the processor's queue is sound that it has skipped, see
    /// `packets`. Each packet there has a head. More than all of this can only be older.
    pub fn is_clogged(&self, waiting: u32) -> bool {
        let packets = self.pieces.len() + self.bytes / PART;
        waiting as usize > self.bytes + packets * HEAD + CLOGGED
    }

    /// What is still to be heard from there on.
    pub fn from(&self, position: i64) -> impl Iterator<Item = Piece> {
        self.pieces.iter().filter_map(move |piece| {
            let mut piece = piece.clone();
            piece.cut(position).then_some(piece)
        })
    }

    /// Whether everything has been heard at this place.
    pub fn is_over(&self, position: i64) -> bool {
        (self.pieces.iter()).all(|piece| piece.left(position).is_none())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::packets::packet;
    use super::*;
    use lumo_line::cast::sound::Code;

    pub fn plain(pts: i64, data: Vec<u8>) -> Piece {
        let mut m = Message::new(1, Kind::Sound, pts);
        m.data = data;
        Piece::take(&mut m).unwrap()
    }

    /// A frame of Dolby Digital with 448 kbit/s, which plays for 32 ms.
    pub fn dolby(pts: i64) -> Piece {
        let mut m = Message::new(1, Kind::Frame, pts);
        m.data = vec![0x0b, 0x77, 0, 0, 0x1e, 0x40];
        m.data.resize(1792, 7);
        Piece::take(&mut m).unwrap()
    }

    #[test]
    fn after_an_input_change_only_sound_still_to_come_is_replayed() {
        let mut unheard = Unheard::default();
        for i in 0..3 {
            unheard.keep(plain(i * 20_000, vec![i as u8; 3840]));
        }
        unheard.heard(25_000);
        assert_eq!(unheard.bytes, 2 * 3840);
        let left: Vec<_> = unheard
            .from(25_000)
            .map(|piece| (piece.pts, piece.data.len(), piece.data[0]))
            .collect();
        assert_eq!(left, [(25_000, 2880, 1), (40_000, 3840, 2)]);
        // The last sample begins 20.8 microseconds before the end.
        assert!(!unheard.is_over(59_979) && unheard.is_over(60_000));
        unheard.heard(60_000);
        assert_eq!(unheard.bytes, 0);
    }

    #[test]
    fn a_frame_is_replayed_as_a_whole_until_it_is_over() {
        let mut unheard = Unheard::default();
        for i in 0..3 {
            unheard.keep(dolby(i * 32_000));
        }
        unheard.heard(63_999);
        assert_eq!(unheard.bytes, 2 * 1792);
        let left: Vec<_> = unheard.from(63_999).collect();
        let times: Vec<_> = left.iter().map(|piece| piece.pts).collect();
        assert_eq!(times, [32_000, 64_000]);
        assert!(left.iter().all(|piece| piece.data.len() == 1792));
        assert!(!unheard.is_over(95_999) && unheard.is_over(96_000));
    }

    /// The same frame of a protected movie: nobody can read its head.
    pub fn sealed_dolby(pts: i64) -> Piece {
        let data = [0xee; 1792];
        let seal = Seal::new(b"key", &[1; 16], Vec::new(), data.len()).unwrap();
        let frame = Frame::sealed(Code::DolbyDigital, &data, 0).unwrap();
        let mut m = Message::new(1, Kind::Frame, pts).sealed();
        m.data = pack(frame.code, &data, &seal).unwrap();
        Piece::take(&mut m).unwrap()
    }

    #[test]
    fn an_encrypted_frame_waits_together_with_its_seal() {
        let piece = sealed_dolby(32_000);
        assert_eq!((piece.end(), &piece.data[..]), (64_000, &[0xee; 1792][..]));
        assert_eq!(piece.seal.as_ref().unwrap().parts()[0].sealed, 1792);
        let mut m = Message::new(1, Kind::Frame, 0).sealed();
        // It can come back from a full queue more than once.
        for _ in 0..2 {
            piece.clone().give_back(&mut m).unwrap();
            assert_eq!(m.pts, 32_000);
            let again = Piece::take(&mut m).unwrap();
            assert_eq!((again.data, again.frame), (piece.data.clone(), piece.frame));
            assert_eq!(again.seal, piece.seal);
        }
        // Without the mark of its message it is nothing that anybody can read.
        piece.give_back(&mut m).unwrap();
        m.is_sealed = false;
        assert!(Piece::take(&mut m).is_err());
    }

    #[test]
    fn only_sound_that_nobody_will_hear_clogs_the_queue() {
        let mut unheard = Unheard::default();
        let part = packet(&vec![1; PART], 0).len() as u32;
        // 11 parts in messages of 1024 samples, of which the processor has read nothing.
        for i in 0..44 {
            unheard.keep(plain(i * 21_333, vec![1; PART / 4]));
        }
        assert!(!unheard.is_clogged(11 * part) && !unheard.is_clogged(0));
        // Four parts that it has skipped do no harm, and more of them do.
        assert!(!unheard.is_clogged(15 * part) && unheard.is_clogged(16 * part));
        // Nothing more is to be heard in a pause for which the sound has run dry.
        unheard.heard(2_000_000);
        assert!(!unheard.is_clogged(4 * PART as u32) && unheard.is_clogged(5 * part));
        // Frames have their heads as well.
        let frame = packet(&dolby(0).data, 0).len() as u32;
        for i in 0..100 {
            unheard.keep(dolby(i * 32_000));
        }
        assert!(!unheard.is_clogged(100 * frame) && unheard.is_clogged(140 * frame));
    }

    #[test]
    fn it_never_keeps_more_than_a_second() {
        let mut unheard = Unheard::default();
        for _ in 0..6 {
            unheard.keep(plain(0, vec![1; SOUND]));
        }
        assert_eq!(unheard.bytes, BYTES);
        for _ in 0..PIECES + 8 {
            unheard.keep(plain(0, vec![1; 4]));
        }
        assert_eq!(unheard.bytes, PIECES * 4);
    }

    #[test]
    fn a_frame_that_nobody_can_read_goes_nowhere() {
        let mut m = Message::new(1, Kind::Frame, 0);
        m.data = vec![1; 1792];
        assert!(Piece::take(&mut m).is_err());
        // Plain samples can be anything.
        m.kind = Kind::Sound;
        m.is_sealed = true;
        assert!(Piece::take(&mut m).is_err());
        m.is_sealed = false;
        let piece = Piece::take(&mut m).unwrap();
        assert!(piece.frame.is_none() && piece.data.len() == 1792);
    }
}
