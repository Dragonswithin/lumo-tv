// SPDX-License-Identifier: GPL-2.0-or-later
//! Packets of sound for the TV's decoders: the head with the time, and plain sound in the parts that
//! its decoder reads.
//!
//! A frame of compressed sound is a packet as it is. The decoder of plain sound needs more care. It
//! waits until it can read 4096 samples, looks in which packet they begin, and gives all of them the
//! time of that packet, without counting how far inside of the packet they begin. But the player
//! sends what one frame of the movie's format has: 26 milliseconds for MP3 and 46 for the usual
//! HE-AAC of a radio station. So sound that was in time seemed to be late by up to that much. Behind
//! 24 milliseconds the sound processor left out a part of it, and that is a click. And what did not
//! fill the last part was never heard.
//!
//! `Cutter` therefore puts the sound together again and cuts it into packets of 4096 samples, always
//! counted from the first one in the queue. Then every part has its own time. What does not fill a
//! part yet stays here, which costs nothing, because the decoder would wait for the rest as well.
//! `audio` starts with a new one whenever the queue is new, and asks for `Cutter::end` when `movie`
//! knows that the sound is over.
//!
//! No packet may have a time before the clock. The sound processor skips such a packet, and moves the
//! read address of the queue only by packets that it has played. So the skipped one keeps its room
//! until the sound is closed. The queue has room for 31 of them, and then a movie stands still. What
//! waits here through a pause can become too old, so `Cutter::forget` leaves that out.

/// What the decoder reads at a time: 4096 samples on both sides, with 16 bits.
pub(super) const PART: usize = 4096 * 4;
/// The most bytes in front of the sound in one packet.
pub(super) const HEAD: usize = 17;
/// Silence takes the place of a longer gap in the movie, in ticks: 20 milliseconds. The sound
/// processor evens out less than that by itself, and nobody hears it.
const GAP: u64 = 1_800;

/// How many ticks so many bytes of plain sound take. The movie's clock has 90,000 per second.
fn span(bytes: usize) -> u64 {
    bytes as u64 / 4 * 15 / 8
}

/// Plain sound that does not fill a part yet, and its time in ticks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Cutter {
    rest: Vec<u8>,
    at: u64,
}

impl Cutter {
    /// The packets that this sound completes, and what is left behind them. Nothing here changes, so
    /// that the caller can come again with the same sound if there is no room for the packets.
    pub fn cut(&self, sound: &[u8], ticks: u64) -> (Vec<u8>, Self) {
        let mut whole = self.rest.clone();
        let gap = ticks.saturating_sub(self.at + span(whole.len()));
        if !whole.is_empty() && gap > GAP {
            // Otherwise the beginning of this sound would come before the gap. Behind a gap that
            // goes on in the next part, that part has a time of its own.
            let silence = usize::try_from(gap * 8 / 15 * 4).unwrap_or(PART);
            whole.resize(PART.min(whole.len().saturating_add(silence)), 0);
        }
        let before = whole.len();
        whole.extend_from_slice(sound);
        let time = |byte: usize| match byte.checked_sub(before) {
            Some(byte) => ticks + span(byte),
            None => self.at + span(byte),
        };
        let (parts, rest) = whole.as_chunks::<PART>();
        let packets = parts.iter().enumerate();
        let packets = packets.flat_map(|(i, part)| packet(part, time(i * PART)));
        let left = Self {
            rest: rest.to_vec(),
            at: time(whole.len() - rest.len()),
        };
        (packets.collect(), left)
    }

    /// Leave out what is before this time.
    pub fn forget(&mut self, ticks: u64) {
        let samples = ticks.saturating_sub(self.at).saturating_mul(8).div_ceil(15);
        let bytes = usize::try_from(samples.saturating_mul(4)).unwrap_or(usize::MAX);
        let bytes = bytes.min(self.rest.len());
        self.rest.drain(..bytes);
        self.at += span(bytes);
    }

    /// What is left at the end of the sound, as a packet with silence behind it. Nothing if nothing
    /// is left.
    pub fn end(&self) -> Option<Vec<u8>> {
        if self.rest.is_empty() {
            return None;
        }
        let mut whole = self.rest.clone();
        whole.resize(PART, 0);
        Some(packet(&whole, self.at))
    }
}

/// MPEG-2 PES with a presentation time. The queue takes whole words, so there are 0 to 3 stuffing
/// bytes before the sound. The length includes everything after itself.
pub(super) fn packet(sound: &[u8], pts: u64) -> Vec<u8> {
    let stuffing = (14 + sound.len()).wrapping_neg() % 4;
    let mut bytes = Vec::with_capacity(HEAD + sound.len());
    bytes.extend([0, 0, 1, 0xc0]);
    bytes.extend(((8 + stuffing + sound.len()) as u16).to_be_bytes());
    bytes.extend([0x80, 0x80, 5 + stuffing as u8]);
    bytes.extend([
        0x21 | (pts >> 29) as u8 & 14,
        (pts >> 22) as u8,
        1 | (pts >> 14) as u8 & 254,
        (pts >> 7) as u8,
        1 | (pts << 1) as u8,
    ]);
    bytes.extend(std::iter::repeat_n(0xff, stuffing));
    bytes.extend_from_slice(sound);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::cast::sound::LONGEST;

    const SAMPLES: usize = PART / 4;

    /// The time and the sound of each packet, as the TV's reader of packets sees them.
    fn read(mut bytes: &[u8]) -> Vec<(u64, Vec<u8>)> {
        let mut packets = Vec::new();
        while !bytes.is_empty() {
            assert_eq!(bytes[..4], [0, 0, 1, 0xc0]);
            let end = 6 + usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
            let time = bytes[9..14].iter().fold(0, |t, b| t << 8 | u64::from(*b));
            let time = (time >> 33 & 7) << 30 | (time >> 17 & 32767) << 15 | (time >> 1 & 32767);
            packets.push((time, bytes[9 + usize::from(bytes[8])..end].to_vec()));
            bytes = &bytes[end..];
        }
        packets
    }

    /// Sound in which every sample is another one, from this one on.
    fn sound(first: usize, samples: usize) -> Vec<u8> {
        let words = (first as u32..).take(samples);
        words.flat_map(u32::to_le_bytes).collect()
    }

    /// How late the sound processor believes each part to be that the decoder reads, in ticks. It has
    /// the time of the packet in which the part begins.
    fn lateness(packets: &[(u64, Vec<u8>)]) -> Vec<i64> {
        let mut begin = 0;
        let mut late = Vec::new();
        for (time, sound) in packets {
            let end = begin + sound.len();
            while (begin..end).contains(&(late.len() * PART)) {
                late.push(span(late.len() * PART) as i64 - *time as i64);
            }
            begin = end;
        }
        late
    }

    #[test]
    fn every_part_that_the_decoder_reads_has_its_own_time() {
        // Opus, MP3 with 48, 44.1 and 32 kHz, AAC with 44.1 and 24 kHz, HE-AAC with 44.1, FLAC, and a
        // message of the full size. All of them have 48 kHz when they arrive.
        const PIECES: usize = 200;
        for length in [960, 1152, 1254, 1728, 1115, 2048, 2229, 5016, 12_000] {
            let (mut before, mut after) = (Vec::new(), Vec::new());
            let mut cutter = Cutter::default();
            for i in 0..PIECES {
                let (sound, ticks) = (sound(i * length, length), span(i * length * 4));
                before.extend(packet(&sound, ticks));
                let (packets, left) = cutter.cut(&sound, ticks);
                after.extend(packets);
                cutter = left;
            }
            after.extend(cutter.end().unwrap_or_default());
            let (before, after) = (read(&before), read(&after));
            // One tick is 11 microseconds. With the pieces of the player it was up to a whole piece.
            let worst = |packets| lateness(packets).into_iter().map(i64::abs).max().unwrap();
            assert!(worst(&after) <= 1, "{length}");
            assert_eq!(
                worst(&before) > 1,
                !SAMPLES.is_multiple_of(length),
                "{length}"
            );
            // Nobody hears anything else, and the decoder can take all of it.
            assert!(after.iter().all(|(_, sound)| sound.len() == PART));
            let whole: Vec<u8> = after.into_iter().flat_map(|(_, sound)| sound).collect();
            let (all, silence) = whole.split_at(PIECES * length * 4);
            assert!(all == sound(0, PIECES * length), "{length}");
            assert!(silence.len() < PART && silence.iter().all(|byte| *byte == 0));
        }
    }

    #[test]
    fn sound_that_finds_no_room_can_come_again() {
        let (nothing, cutter) = Cutter::default().cut(&sound(0, 4000), 90_000);
        assert!(nothing.is_empty());
        let first = cutter.cut(&sound(4000, 100), 97_500);
        assert_eq!(first, cutter.cut(&sound(4000, 100), 97_500));
        let (packets, left) = first;
        assert_eq!(read(&packets), [(90_000, sound(0, SAMPLES))]);
        assert_eq!((left.rest, left.at), (sound(SAMPLES, 4), 97_680));
    }

    #[test]
    fn what_becomes_too_old_here_does_not_go_on() {
        let whole = || Cutter::default().cut(&sound(0, 4000), 90_000).1;
        // 1600 samples are 3000 ticks.
        let mut cutter = whole();
        cutter.forget(93_000);
        assert_eq!((&cutter.rest, cutter.at), (&sound(1600, 2400), 93_000));
        let (packets, left) = cutter.cut(&sound(4000, 1700), 97_500);
        assert_eq!(read(&packets), [(93_000, sound(1600, SAMPLES))]);
        assert_eq!(left.rest, sound(1600 + SAMPLES, 4));
        // A part of a sample is too old as well.
        let mut cutter = whole();
        cutter.forget(90_001);
        assert_eq!(cutter.rest, sound(1, 3999));
        // Everything is, and what comes next has its own time.
        cutter.forget(u64::MAX);
        assert!(cutter.rest.is_empty() && cutter.end().is_none());
        let (packets, _) = cutter.cut(&sound(9, SAMPLES), 200_000);
        assert_eq!(read(&packets), [(200_000, sound(9, SAMPLES))]);
        // Nothing is.
        let mut cutter = whole();
        cutter.forget(90_000);
        assert_eq!(cutter, whole());
    }

    #[test]
    fn a_gap_in_the_movie_becomes_silence() {
        let (_, cutter) = Cutter::default().cut(&sound(0, 1000), 0);
        let (end, silence) = (span(4000), |samples: usize| vec![0; samples * 4]);
        let next = |ticks| {
            let (packets, left) = cutter.cut(&sound(1000, SAMPLES), ticks);
            (read(&packets), left)
        };
        // The first packet of Opus is short in the receiver. That is no gap.
        let (packets, left) = next(end + GAP);
        assert_eq!(packets, [(0, sound(0, SAMPLES))]);
        assert_eq!(left.at, end + GAP + span((SAMPLES - 1000) * 4));
        // 40 milliseconds end in the same part.
        let (packets, left) = next(end + 3600);
        let first = [sound(0, 1000), silence(1920), sound(1000, 1176)].concat();
        assert_eq!(packets, [(0, first)]);
        assert_eq!((left.rest, left.at), (sound(2176, 2920), span(PART)));
        // A second does not, and neither does any time that somebody writes.
        for gap in [90_000, u64::from(u32::MAX) * 90_000] {
            let (packets, left) = next(end + gap);
            let first = [sound(0, 1000), silence(3096)].concat();
            assert_eq!(packets[0], (0, first));
            assert_eq!(packets[1].1, sound(1000, SAMPLES));
            assert_eq!(packets[1].0, (end + gap) % (1 << 33));
            assert!(left.rest.is_empty() && left.end().is_none());
        }
        // The same sound once more only seems to be late, and the sound processor deals with that.
        assert_eq!(next(0).0, [(0, sound(0, SAMPLES))]);
    }

    #[test]
    fn lengths_and_all_thirty_three_bits_of_the_time() {
        for time in [0, 1, 90_000, (1u64 << 33) - 1, 1 << 33] {
            for length in [4, 427, 1793, 1794, PART, LONGEST] {
                let sound = vec![7; length];
                let bytes = packet(&sound, time);
                assert!(bytes.len().is_multiple_of(4));
                assert_eq!(read(&bytes), [(time % (1 << 33), sound)]);
            }
        }
    }
}
