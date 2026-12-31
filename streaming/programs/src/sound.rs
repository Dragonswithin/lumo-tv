// SPDX-License-Identifier: GPL-2.0-or-later
//! The sound of a film as the TV's decoder wants it: each frame says itself what it is.
//!
//! In a film a frame of AAC stands alone, and one description for all of them says what they are
//! (`AudioSpecificConfig`, ISO/IEC 14496-3, 1.6.2.1). The decoder wants the same in front of each frame
//! (ADTS, 1.A.2). Only the plain kind of AAC has that form. HE-AAC is plain AAC of half the rate with
//! additions inside the frames, and its head describes the plain part.
//!
//! Cobalt gives the description and bare frames. Netflix's program puts the head there itself, and
//! frames of Dolby's always have one.
use lumo_line::cast::seal::Seal;
use lumo_line::cast::sound::{Code, Frame};

const PLAIN: u32 = 2;
/// The two kinds of HE-AAC.
const WITH_ADDITIONS: [u32; 2] = [5, 29];
const HEAD: usize = 7;

/// Numbers of a few bits each, one after the other.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, count: usize) -> Option<u32> {
        let mut value = 0;
        for at in self.at..self.at + count {
            let bit = self.bytes.get(at / 8)? >> (7 - at % 8) & 1;
            value = value << 1 | u32::from(bit);
        }
        self.at += count;
        Some(value)
    }
}

/// How the frames of a track come from the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// AAC that needs a head.
    Bare(Aac),
    Whole(Code),
}

impl Sound {
    pub fn code(self) -> Code {
        match self {
            Self::Bare(_) => Code::Aac,
            Self::Whole(code) => code,
        }
    }

    /// Make a frame ready for the decoder. False if it is none.
    pub fn complete(self, frame: &mut Vec<u8>) -> bool {
        match self {
            Self::Bare(aac) => aac.complete(frame),
            Self::Whole(_) => Frame::read(frame).is_some(),
        }
    }

    /// The same for an encrypted frame, whose bytes say nothing here. A frame that has its own head can
    /// have it in the clear, which only the shared `media` knows.
    pub fn complete_sealed(self, frame: &mut Vec<u8>, seal: &mut Seal) -> bool {
        let Self::Bare(aac) = self else {
            return true;
        };
        let head = aac.head(frame.len());
        if let Some(head) = head {
            frame.splice(..0, head);
            seal.add_before(HEAD);
        }
        head.is_some()
    }
}

/// What all heads of a film have in common.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Aac {
    /// The number of the rate in the table of the format.
    rate: u8,
    channels: u8,
}

impl Aac {
    /// Nothing if the description is of a kind that has no such head.
    pub fn read(description: &[u8]) -> Option<Self> {
        let mut bits = Bits {
            bytes: description,
            at: 0,
        };
        let kind = bits.take(5)?;
        let rate = bits.take(4)?;
        let channels = bits.take(4)?;
        let kind = if WITH_ADDITIONS.contains(&kind) {
            bits.take(4)?; // the rate with the additions
            bits.take(5)?
        } else {
            kind
        };
        let is_known = kind == PLAIN && rate < 12 && (1..=7).contains(&channels);
        is_known.then_some(Self {
            rate: rate as u8,
            channels: channels as u8,
        })
    }

    /// Put the head in front of the frame that `out` holds, unless it has one already. The answer is
    /// false if that is no frame for the decoder.
    pub fn complete(self, out: &mut Vec<u8>) -> bool {
        if Frame::read(out).is_some() {
            return true;
        }
        let Some(head) = self.head(out.len()) else {
            return false;
        };
        out.splice(..0, head);
        Frame::read(out).is_some()
    }

    /// The head for a frame with so many bytes, or nothing if it is too long for one.
    fn head(self, bytes: usize) -> Option<[u8; HEAD]> {
        let length = bytes + HEAD;
        let Self { rate, channels } = self;
        let head = [
            0xff,
            // MPEG-4, and no checksum.
            0xf1,
            (PLAIN as u8 - 1) << 6 | rate << 2 | channels >> 2,
            channels << 6 | (length >> 11) as u8,
            (length >> 3) as u8,
            // The fill of the decoder's memory is not known, which is all ones.
            (length << 5) as u8 | 0x1f,
            0xfc,
        ];
        (length < 1 << 13).then_some(head)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_head_says_what_the_description_does() {
        // Plain AAC in stereo at 48 and 44.1 kHz, HE-AAC at 22.05 with 44.1 kHz behind it, and 5.1.
        for (description, rate, channels) in [
            (&[0x11, 0x90][..], 48_000, 2),
            (&[0x12, 0x10], 44_100, 2),
            (&[0x2b, 0x92, 0x08, 0], 22_050, 2),
            (&[0x11, 0xb0], 48_000, 6),
        ] {
            let aac = Aac::read(description).unwrap();
            let mut frame = vec![0x21; 300];
            assert!(aac.complete(&mut frame));
            assert_eq!(frame.len(), 307);
            assert_eq!(Frame::read(&frame).unwrap().rate, rate);
            assert_eq!(lumo_line::cast::sound::channels(&frame), Some(channels));
            let before = frame.clone();
            assert!(aac.complete(&mut frame) && frame == before);
        }
    }

    #[test]
    fn other_kinds_and_lengths_are_refused() {
        // Low delay, a rate of its own, no channels, too short, nothing.
        for description in [
            &[0xb9, 0x90][..],
            &[0x17, 0x90],
            &[0x11, 0x80],
            &[0x11],
            &[],
        ] {
            assert_eq!(Aac::read(description), None, "{description:?}");
        }
        let aac = Aac::read(&[0x11, 0x90]).unwrap();
        assert!(!aac.complete(&mut vec![0; 8192]));
    }

    #[test]
    fn an_encrypted_frame_gets_its_head_whatever_its_bytes_look_like() {
        let sound = Sound::Bare(Aac::read(&[0x11, 0x90]).unwrap());
        // By chance, they are a frame with a head.
        let mut frame = vec![0x21; 300];
        assert!(sound.complete(&mut frame));
        let mut seal = Seal::new(&[1; 16], &[2; 16], vec![], frame.len()).unwrap();
        assert!(sound.complete_sealed(&mut frame, &mut seal));
        assert_eq!((frame.len(), seal.head()), (314, HEAD));
        assert!(Frame::sealed(Code::Aac, &frame, seal.head()).is_some());
        assert!(!sound.complete_sealed(&mut vec![0; 8192], &mut seal));
    }
}
