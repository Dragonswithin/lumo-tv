// SPDX-License-Identifier: GPL-2.0-or-later
//! The compressed pictures of the receiver, as both decoders take them.
//!
//! H.264 and HEVC go out in Annex B, while an MP4 stream may put lengths in front of its NAL units
//! and keep the parameter sets in the decoder configuration. Send those again after each seek.
//!
//! A packet of VP9 goes on whole, with every frame in it. The hidden ones belong to the one that is
//! shown. One of VP8 goes on whole, too, and has a single frame, which can be a hidden one. The base
//! puts in front of both what the decoder wants. The configurations of both have nothing for it.
//!
//! An encrypted picture keeps its bytes. Its start codes, the heads of its units and its parameter
//! sets are in the clear, and its seal counts what comes in front of it.
pub(super) mod size;
use super::Bytes;
use lumo_line::cast::media::PICTURE;
use lumo_line::cast::seal::Seal;
use lumo_line::cast::video::Code;
use std::borrow::Cow;

use lumo_line::cast::video::annex::AnnexB;
#[cfg(test)]
use lumo_line::cast::video::annex::PREFIX;
pub(super) use lumo_line::cast::video::annex::Pieces;
/// The shortest picture that the private connection carries.
const SHORTEST: usize = 4;

/// The beginning of VideoConfig, up to and including the encryption scheme.
#[repr(C)]
pub(super) struct Config {
    pub id: i32,
    pub codec: i32,
    pub profile: i32,
    pub additional: *const Self,
    pub extra: Bytes,
    pub encryption: i32,
}

pub(super) struct Video {
    code: Code,
    stream: AnnexB,
    first: bool,
    is_protected: bool,
}

impl Video {
    pub fn open(code: Code, extra: &[u8]) -> Option<Self> {
        Some(Self {
            code,
            stream: AnnexB::open(code, extra)?,
            first: true,
            is_protected: false,
        })
    }

    /// Its pictures are encrypted, or most of them.
    pub fn protected(self, is_protected: bool) -> Self {
        Self {
            is_protected,
            ..self
        }
    }

    pub fn is_protected(&self) -> bool {
        self.is_protected
    }

    pub fn code(&self) -> Code {
        self.code
    }

    pub fn reset(&mut self) {
        self.first = true;
    }

    /// What a converted picture and the following ones measure with square dots, if it says so. The
    /// seal of an encrypted one still counts from the beginning of `picture`.
    pub fn size(&self, [sets, picture]: &Pieces, seal: Option<&Seal>) -> Option<[u16; 2]> {
        let size = |piece: &[u8]| size::size(self.code, piece);
        size(sets).or_else(|| match seal {
            Some(seal) => seal.clear(picture).find_map(size),
            None => size(picture),
        })
    }

    pub fn convert<'a>(&'a self, data: &'a [u8]) -> Option<Pieces<'a>> {
        if data.is_empty() || data.len() > PICTURE {
            return None;
        }
        match self.code {
            Code::Vp9 => return packet(data),
            // The shortest ones that say anything are longer than `SHORTEST`.
            Code::Vp8 if data.len() < SHORTEST => return None,
            Code::Vp8 => return Some([data, &[]].map(Cow::Borrowed)),
            Code::H264 | Code::Hevc => {}
        }
        self.stream.convert(data, self.first)
    }

    /// The first picture is on its way, so the next ones do not need the parameter sets.
    pub fn has_begun(&mut self) {
        self.first = false;
    }
}

/// VP9 begins with the two bits 10 and two for the profile. The receiver calls a stream of 10 bits
/// profile 0 as well if its file does not say more. The TV's decoder shows nothing of that.
fn packet(data: &[u8]) -> Option<Pieces<'_>> {
    if data[0] >> 4 != 0b1000 {
        return None;
    }
    // One byte is enough to show an earlier picture again, and zeros may follow it.
    let zeros = &[0; SHORTEST][data.len().min(SHORTEST)..];
    Some([Cow::Borrowed(data), Cow::Borrowed(zeros)])
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Video {
        /// The next picture in one piece, on its way.
        fn next(&mut self, data: &[u8]) -> Option<Vec<u8>> {
            let picture = self.convert(data)?.concat();
            self.has_begun();
            Some(picture)
        }
    }

    #[test]
    fn length_prefixes_and_separate_parameter_sets() {
        let config = [1, 100, 0, 31, 255, 225, 0, 2, 103, 17, 1, 0, 2, 104, 19];
        let mut video = Video::open(Code::H264, &config).unwrap();
        let frame = [0, 0, 0, 2, 101, 44, 0, 0, 0, 2, 1, 55];
        let first = video.next(&frame).unwrap();
        assert_eq!(
            first,
            [
                0, 0, 0, 1, 103, 17, 0, 0, 0, 1, 104, 19, 0, 0, 0, 1, 101, 44, 0, 0, 0, 1, 1, 55
            ]
        );
        assert_eq!(video.next(&frame).unwrap(), &first[12..]);
        video.reset();
        assert_eq!(video.next(&frame).unwrap(), first);
        for i in 1..config.len() {
            assert!(Video::open(Code::H264, &config[..i]).is_none());
        }
    }

    #[test]
    fn a_length_that_begins_like_a_start_code() {
        let mut video = Video::open(Code::H264, &[1, 100, 0, 31, 255, 224, 0]).unwrap();
        let mut unit = vec![0, 0, 1, 0];
        unit.extend([101; 256]);
        assert_eq!(&video.next(&unit).unwrap()[..5], &[0, 0, 0, 1, 101]);
        assert!(video.next(&[255; 4]).is_none());
        assert!(video.next(&[0; 4]).is_none());
        let frame = [0, 0, 0, 1, 101, 42];
        assert_eq!(video.next(&frame).unwrap(), frame);
    }

    /// A record of HEVC with lengths of four bytes, and one array for each of these units.
    fn record(units: &[&[u8]]) -> Vec<u8> {
        let mut record = vec![1; 21];
        record.extend([0xf0 | 3, units.len() as u8]);
        for unit in units {
            record.extend([unit[0] >> 1, 0, 1, 0, unit.len() as u8]);
            record.extend_from_slice(unit);
        }
        record
    }

    #[test]
    fn hevc_begins_with_all_units_of_its_record_after_each_seek() {
        // Parameter sets of all three kinds, and the brightness of an HDR movie.
        let sets: [&[u8]; 4] = [&[64, 1, 12], &[66, 1, 1], &[68, 1], &[78, 1, 144, 4]];
        let config = record(&sets);
        let mut video = Video::open(Code::Hevc, &config).unwrap();
        let expected: Vec<_> = sets
            .iter()
            .flat_map(|set| [&PREFIX, *set].concat())
            .collect();
        let frame = [0, 0, 0, 3, 38, 1, 175, 0, 0, 0, 2, 2, 1];
        let picture = [0, 0, 0, 1, 38, 1, 175, 0, 0, 0, 1, 2, 1];
        for _ in 0..2 {
            let first = video.next(&frame).unwrap();
            assert_eq!(first, [&expected[..], &picture].concat());
            assert_eq!(video.next(&frame).unwrap(), picture);
            // The receiver usually has done it already, whatever the record says.
            assert_eq!(video.next(&picture).unwrap(), picture);
            video.reset();
        }
        for i in 1..config.len() {
            assert!(Video::open(Code::Hevc, &config[..i]).is_none(), "{i}");
        }
        // Each code has its own record.
        assert!(Video::open(Code::H264, &config).is_none());
        let mut old = Video::open(Code::Hevc, &[&[0], &config[1..]].concat()).unwrap();
        assert_eq!(old.next(&frame).unwrap().len(), expected.len() + 13);
        assert!(Video::open(Code::Hevc, &[&[2], &config[1..]].concat()).is_none());
        let mut plain = Video::open(Code::Hevc, &expected).unwrap();
        let first = plain.next(&picture).unwrap();
        assert_eq!(first, [&expected[..], &picture].concat());
        let mut empty = Video::open(Code::Hevc, &[]).unwrap();
        assert_eq!(empty.next(&picture).unwrap(), picture);
        assert!(empty.next(&frame).is_none());
    }

    #[test]
    fn packets_of_vp9_stay_whole_and_only_the_known_profile_passes() {
        // A record of its own, which nobody needs.
        let mut video = Video::open(Code::Vp9, &[1, 1, 0]).unwrap();
        let superframe = [
            0x82, 0x49, 0x83, 0x42, 0, 0, 0, 1, 0x86, 7, 0xc9, 8, 2, 0xc9,
        ];
        for _ in 0..2 {
            assert_eq!(video.next(&superframe).unwrap(), superframe);
            video.reset();
        }
        assert_eq!(video.next(&[0x8a]).unwrap(), [0x8a, 0, 0, 0]);
        assert_eq!(video.next(&[0x8a, 1, 2]).unwrap(), [0x8a, 1, 2, 0]);
        // Profiles 1, 2 and 3, and something else.
        for first in [0xa2, 0x92, 0xb1, 0x00] {
            assert!(video.next(&[first, 0x49, 0x83, 0x42]).is_none());
        }
        assert!(video.next(&[]).is_none());
        assert!(video.next(&vec![0x82; PICTURE + 1]).is_none());
    }

    #[test]
    fn packets_of_vp8_stay_as_they_are() {
        let mut video = Video::open(Code::Vp8, &[]).unwrap();
        // One that stands for itself, one with a start code inside, and one that nobody sees.
        let key = [0x10, 2, 0, 0x9d, 0x01, 0x2a, 0, 5, 0xd0, 2, 7, 7];
        for picture in [&key[..], &[0x31, 1, 0, 0, 0, 1, 9], &[0x01, 1, 0, 9]] {
            assert_eq!(video.next(picture).unwrap(), picture);
        }
        let picture = video.convert(&key).unwrap();
        assert_eq!(video.size(&picture, None), Some([1280, 720]));
        assert!(video.next(&[]).is_none() && video.next(&[0x31, 0, 0]).is_none());
        assert!(video.next(&vec![0x31; PICTURE + 1]).is_none());
    }
}
