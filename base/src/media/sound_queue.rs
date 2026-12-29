// SPDX-License-Identifier: GPL-2.0-or-later
//! What goes into the queue of the decoder for sound, and in which form.
//!
//! `Audio` opens the chain and has one `SoundQueue` for as long as that is open. Plain samples become
//! packets of a fixed size, see `packets`. A frame becomes one packet. Short frames of AAC get longer,
//! see `filler`, and the first and the last one get silence in front of them and behind them.
//!
//! The frames of a protected film come encrypted, and the sealed side of the processor decrypts them in
//! the queue. So `write` puts them where the decoder does not look yet, and `movie` gives them to it
//! with `publish` when `sealed` says so. Such a frame cannot get longer: the mark that would have to
//! move is encrypted. It has not been tried on the TV whether a sudden silence in such a film makes the
//! sound behind it late. The frames come up to a second ahead, and that is all there is against it.
use super::audio::Form;
use super::filler::{fill, silence};
use super::movie::START;
use super::packets::{Cutter, packet};
use super::ring::{Packet, Ring};
use super::unheard::Piece;
use lumo_line::cast::seal::Seal;
use lumo_line::cast::sound::{Code, Frame};
use std::borrow::Cow;
use std::io::{ErrorKind, Result};

/// The first sound of an AAC timeline, before real samples reach
/// the queue. A seek leaves the output receiver warm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lead {
    Title,
    Seek,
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

/// A frame as it goes into the queue.
struct Framed {
    data: Vec<u8>,
    /// The bytes in front of the sound itself: the head of the packet, and any silence before it.
    before: usize,
    /// When that silence begins on the clock.
    begins: Option<u32>,
    length: usize,
    tail: Option<Tail>,
}

/// A frame that the decoder does not know about yet: its place, its length there, and its seal, which
/// also counts what is in front of it. One without a seal only waits for those before it.
pub(super) type Written = (Packet, usize, Option<Seal>);

pub(super) struct SoundQueue {
    form: Form,
    /// It comes with the open chain.
    ring: Option<Ring>,
    /// How many bytes of sound the last packet in the queue has, for `fill`.
    last: usize,
    tail: Option<Tail>,
    /// Earlier than START only until the decoder starts for the first time.
    pub begins: Option<u32>,
    /// Plain sound that is not in the queue yet.
    cutter: Cutter,
    /// Whether some of this sound has come as far as the decoder.
    has_begun: bool,
}

impl SoundQueue {
    pub fn new(form: Form) -> Self {
        Self {
            form,
            ring: None,
            last: 0,
            tail: None,
            begins: None,
            cutter: Cutter::default(),
            has_begun: false,
        }
    }

    pub fn open(&mut self, ring: Ring) {
        self.ring = Some(ring);
    }

    /// Take the next piece, with its time on the movie's clock. No if the queue is full, or if something
    /// from `write` still waits there.
    pub fn put(&mut self, piece: &Piece, ticks: u64, lead: Option<Lead>) -> Result<bool> {
        self.form.check(piece)?;
        if piece.seal.is_some() {
            // The decoder would play it as it is.
            return Err(ErrorKind::InvalidInput.into());
        }
        let Form::Coded(code, _) = self.form else {
            let (packets, left) = self.cutter.cut(&piece.data, ticks);
            let has_room = self.send(&packets)?;
            if has_room {
                self.cutter = left;
                self.has_begun = true;
            }
            return Ok(has_room);
        };
        let framed = self.framed(code, piece, ticks, lead);
        let has_room = self.send(&framed.data)?;
        if has_room {
            self.note(framed);
            self.has_begun = true;
        }
        Ok(has_room)
    }

    /// Write a frame where the decoder does not look yet, encrypted or behind such a one. Nothing if the
    /// queue is full.
    pub fn write(
        &mut self,
        piece: &Piece,
        ticks: u64,
        lead: Option<Lead>,
    ) -> Result<Option<Written>> {
        self.form.check(piece)?;
        let Form::Coded(code, _) = self.form else {
            return Err(ErrorKind::InvalidInput.into());
        };
        let framed = self.framed(code, piece, ticks, lead);
        let ring = self.ring.as_mut().ok_or(ErrorKind::NotConnected)?;
        let Some(packet) = ring.write(&framed.data)? else {
            return Ok(None);
        };
        let mut seal = piece.seal.clone();
        if let Some(seal) = &mut seal {
            seal.add_before(framed.before);
        }
        let length = framed.data.len();
        self.note(framed);
        Ok(Some((packet, length, seal)))
    }

    /// Give the oldest frame from `write` to the decoder.
    pub fn publish(&mut self, packet: Packet) -> Result<()> {
        let ring = self.ring.as_mut().ok_or(ErrorKind::NotConnected)?;
        ring.publish(packet)?;
        self.has_begun = true;
        Ok(())
    }

    /// Whether the decoder has had nothing at all yet, because the first frame is still encrypted. It
    /// has only been seen to start with some sound in its queue.
    pub fn is_shut(&self) -> bool {
        !self.has_begun
    }

    /// Whether a frame from `write` is still to be published.
    pub fn is_waiting(&self) -> bool {
        self.ring.as_ref().is_some_and(Ring::is_waiting)
    }

    /// The first and the last address of the queue.
    pub fn place(&self) -> Result<[u32; 2]> {
        let ring = self.ring.as_ref().ok_or(ErrorKind::NotConnected)?;
        Ok(ring.place())
    }

    fn framed(&self, code: Code, piece: &Piece, ticks: u64, lead: Option<Lead>) -> Framed {
        let sound = match code {
            Code::Aac if piece.seal.is_none() => fill(&piece.data, self.last),
            _ => Cow::Borrowed(&piece.data[..]),
        };
        let tail = Tail::after(piece.frame, &sound, ticks);
        // The prefix and first real packet must both fit or neither
        // may enter the queue. Retry without changing the clock.
        let prefix = if self.last == 0 {
            lead.and_then(|lead| tail.as_ref()?.prefix(lead))
        } else {
            None
        };
        let mut data = packet(&sound, ticks);
        let begins = prefix.map(|(start, mut quiet)| {
            quiet.append(&mut data);
            data = quiet;
            start
        });
        Framed {
            before: data.len() - sound.len(),
            data,
            begins,
            length: sound.len(),
            tail,
        }
    }

    /// This frame is in the queue.
    fn note(&mut self, framed: Framed) {
        if framed.begins.is_some() {
            self.begins = framed.begins;
        }
        self.last = framed.length;
        self.tail = framed.tail;
    }

    /// Flush partial PCM during a gap too. Only a finished track can
    /// supply lookahead for the last AAC block. Retry on the next turn.
    pub fn end(&mut self, complete: bool) -> Result<()> {
        Tail::finish(&mut self.tail, complete, |bytes| {
            self.ring
                .as_mut()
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

    fn send(&mut self, packets: &[u8]) -> Result<bool> {
        let ring = self.ring.as_mut().ok_or(ErrorKind::NotConnected)?;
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
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::ring::tests::sound;
    use super::super::unheard::tests::{dolby, plain, sealed_dolby};
    use super::*;
    use crate::memory::Shared;
    use lumo_line::cast::media::{Kind, Message};
    use lumo_line::cast::seal::Part;
    use lumo_line::cast::sound::pack;

    /// An open queue without a decoder, and its header as the decoder sees it.
    pub(in crate::media) fn queue(code: Code) -> (SoundQueue, Shared) {
        let mut queue = SoundQueue::new(Form::Coded(code, 48_000));
        let (ring, head) = sound();
        queue.open(ring);
        (queue, head)
    }

    /// A frame of AAC that can only be read up to the end of its head.
    fn sealed_aac(pts: i64) -> Piece {
        let data = silence([0xff, 0xf1, 0x4c, 0x80, 0, 0x1f, 0xfc]).unwrap();
        let parts = vec![Part {
            clear: 7,
            sealed: data.len() as u32 - 7,
        }];
        let seal = Seal::new(b"key", &[1; 16], parts, data.len()).unwrap();
        let frame = Frame::sealed(Code::Aac, &data, 7).unwrap();
        let mut m = Message::new(1, Kind::Frame, pts).sealed();
        m.data = pack(frame.code, &data, &seal).unwrap();
        Piece::take(&mut m).unwrap()
    }

    #[test]
    fn an_encrypted_frame_gets_to_the_decoder_only_when_somebody_says_so() {
        let (mut queue, head) = queue(Code::DolbyDigital);
        let written = || (head.get(2) - head.get(0)) as usize;
        let sealed = sealed_dolby(0);
        assert!(queue.put(&sealed, 9000, None).is_err() && queue.is_shut());
        let (first, length, seal) = queue.write(&sealed, 9000, None).unwrap().unwrap();
        // The sealed side has to leave the head of the packet as it is.
        let clear = length as u32 - 1792;
        assert_eq!(length % 4, 0);
        let sealed = 1792;
        assert_eq!(seal.unwrap().parts(), [Part { clear, sealed }]);
        assert!(queue.is_shut() && queue.is_waiting() && written() == 0);
        // A clear one cannot pass it.
        assert!(!queue.put(&dolby(32_000), 11_880, None).unwrap());
        let (second, clear, none) = queue.write(&dolby(32_000), 11_880, None).unwrap().unwrap();
        assert!(none.is_none() && written() == 0);
        queue.publish(first).unwrap();
        assert_eq!(written(), length);
        assert!(!queue.is_shut() && queue.is_waiting());
        queue.publish(second).unwrap();
        assert_eq!(written(), length + clear);
        assert!(!queue.is_waiting() && queue.put(&dolby(64_000), 14_760, None).unwrap());
    }

    #[test]
    fn encrypted_aac_keeps_its_length_and_the_silence_before_it() {
        let piece = sealed_aac(0);
        let (mut queue, head) = queue(Code::Aac);
        let lead = Some(Lead::Title);
        let start = u64::from(START) * 90;
        let (first, length, seal) = queue.write(&piece, start, lead).unwrap().unwrap();
        // All in front of the encrypted bytes is one part: silence, a packet's head, the frame's own.
        let seal = seal.unwrap();
        let [Part { clear, sealed }] = seal.parts() else {
            panic!("{:?}", seal.parts())
        };
        assert_eq!((clear + sealed) as usize, length);
        assert_eq!(*sealed as usize, piece.data.len() - 7);
        assert!(*clear as usize > 2 * piece.data.len());
        assert!(queue.begins.unwrap() < START);
        // The next one has no silence, and is as long as it came.
        let (second, length, _) = queue.write(&piece, start + 1920, lead).unwrap().unwrap();
        assert_eq!(length, packet(&piece.data, start + 1920).len());
        // What covers the end of the last frame waits until that is with the decoder.
        queue.end(true).unwrap();
        assert!(queue.tail.is_some() && head.get(2) == head.get(0));
        queue.publish(first).unwrap();
        queue.publish(second).unwrap();
        let before = head.get(2);
        queue.end(true).unwrap();
        assert!(queue.tail.is_none() && head.get(2) > before);
    }

    #[test]
    fn plain_samples_never_wait_for_the_sealed_side() {
        let mut queue = SoundQueue::new(Form::Plain);
        queue.open(sound().0);
        let piece = plain(0, vec![1; 64]);
        assert!(queue.write(&piece, 9000, None).is_err());
        // So few of them stay here, but the decoder can start as it always did.
        assert!(queue.put(&piece, 9000, None).unwrap() && !queue.is_shut());
        assert_eq!(queue.waiting(), 0);
    }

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
}
