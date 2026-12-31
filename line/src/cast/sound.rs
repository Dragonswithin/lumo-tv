// SPDX-License-Identifier: GPL-2.0-or-later
//! Compressed sound for the TV's own decoder, and what a frame of it says about itself.
//!
//! Google's receiver can decode sound itself as long as that has one or two channels. The AAC of films,
//! Dolby Digital and Dolby Digital Plus go to the sound processor as they come from the net,
//! each frame in a `Kind::Frame` of `media`. A frame begins with its code, its rate and its length,
//! so no other message has to announce them. The Cast library reads that to know how long a frame
//! plays. The base believes nobody and reads it again, before the decoder gets the frame.
//!
//! Only what the decoder of an M60-D1 has played is let through. The heads are described in
//! ISO/IEC 13818-7, 6.2 (AAC in ADTS) and in ETSI TS 102 366, 4.4 and E.1.3 (both of Dolby's).
//!
//! The sound of a protected film comes encrypted. In front of AAC there is still a head that anybody
//! can read, because the receiver has made it. A frame of Dolby's is encrypted together with its head.
//! Its code is all that is known about it, so `Frame::sealed` only takes the usual form of it. In a
//! message, the seal and the code follow the frame, see `pack`.

use super::seal::Seal;
use std::io::{ErrorKind, Result};

/// No frame is longer. Google's receiver itself takes no longer one.
pub const LONGEST: usize = 32 * 1024;

/// From so many quarter decibels below its own level on, a frame is silent. That is 60 dB, as far as
/// the volume of Cast goes down.
pub const SILENT: i64 = 240;

/// How the sound of a stream is compressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    /// Also with the additions of HE-AAC, which a decoder finds inside of the frames.
    Aac,
    DolbyDigital,
    DolbyDigitalPlus,
}

impl Code {
    /// Its number behind an encrypted frame.
    pub fn number(self) -> u8 {
        match self {
            Self::Aac => 1,
            Self::DolbyDigital => 2,
            Self::DolbyDigitalPlus => 3,
        }
    }

    pub fn from_number(number: u8) -> Option<Self> {
        let all = [Self::Aac, Self::DolbyDigital, Self::DolbyDigitalPlus];
        all.into_iter().find(|code| code.number() == number)
    }
}

/// What a decoder gets at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub code: Code,
    /// Samples per second, as its head says.
    pub rate: u32,
    /// Samples that each channel has in this frame.
    pub samples: u32,
}

/// Samples of each channel in a block, the smallest part of Dolby's frames.
pub const BLOCK: u32 = 256;
/// The bytes of a head of AAC without a checksum.
const AAC_HEAD: usize = 7;
/// The rate of Dolby's sound in films, and the only one for encrypted frames. The filter that keeps
/// deep bass away from the TV's speakers goes by the rate, and here nobody can check it.
pub const SEALED_DOLBY: u32 = 48_000;
/// Samples per second by their number in Dolby's frames. The newer format also knows the halves of
/// them. They would go past the effects that keep deep bass away from the TV's speakers, and nobody
/// seems to use them.
const DOLBY: [u32; 3] = [48_000, 44_100, 32_000];

impl Frame {
    /// Nothing if there is anything else in these bytes, also behind the frame. In Dolby Digital Plus
    /// several parts belong together: short ones that follow each other, and others that add
    /// channels or a second program to the same moment.
    pub fn read(data: &[u8]) -> Option<Self> {
        let (mut all, mut rest) = (None::<Self>, data);
        while !rest.is_empty() {
            let (part, length) = match rest {
                [0xff, ..] => aac(rest)?,
                [0x0b, 0x77, ..] => dolby(rest)?,
                _ => return None,
            };
            all = Some(all.map_or(Some(part), |before| before.and(part))?);
            rest = rest.get(length..)?;
        }
        all.filter(|frame| frame.samples != 0 && data.len() <= LONGEST)
    }

    /// An encrypted frame, of which only so many bytes at the start can be read. Nothing if these do
    /// not say enough. Nobody looks at the others, which can seem to be anything.
    pub fn sealed(code: Code, data: &[u8], clear: usize) -> Option<Self> {
        let is_possible = (1..=LONGEST).contains(&data.len());
        let frame = match code {
            Code::Aac if clear >= AAC_HEAD => {
                let (frame, length) = aac(data).filter(|_| data[0] == 0xff)?;
                (length == data.len()).then_some(frame)?
            }
            Code::Aac => return None,
            // In a file, each one has six blocks (ETSI TS 102 366, Annex F).
            Code::DolbyDigital | Code::DolbyDigitalPlus => Self {
                code,
                rate: SEALED_DOLBY,
                samples: 6 * BLOCK,
            },
        };
        is_possible.then_some(frame)
    }

    /// Two parts of one frame. An old Dolby Digital frame can carry additions of the newer kind.
    fn and(self, next: Self) -> Option<Self> {
        let code = match (self.code, next.code) {
            (one, other) if one == other => one,
            (Code::Aac, _) | (_, Code::Aac) => return None,
            _ => Code::DolbyDigitalPlus,
        };
        let samples = self.samples + next.samples;
        (self.rate == next.rate).then_some(Self {
            code,
            samples,
            ..self
        })
    }

    /// How long it plays, in microseconds.
    pub fn span(self) -> i64 {
        self.time_of(self.samples)
    }

    /// How long so many samples of this sound play, in microseconds.
    pub fn time_of(self, samples: u32) -> i64 {
        i64::from(samples) * 1_000_000 / i64::from(self.rate)
    }
}

/// How many channels a frame plays, with the one for deep bass. Nothing if a further part adds some to it.
pub fn channels(data: &[u8]) -> Option<u8> {
    /// By the number of the layout (ETSI TS 102 366, table 4.3), without the deep one.
    const LAYOUTS: [u8; 8] = [2, 1, 2, 3, 3, 4, 4, 5];
    if let [0xff, _, form, high, ..] = data {
        return match (form & 1) << 2 | high >> 6 {
            0 => None,
            7 => Some(8),
            count => Some(count),
        };
    }
    let (first, length) = dolby(data)?;
    let mut rest = data.get(length..)?;
    while !rest.is_empty() {
        let (part, length) = dolby(rest)?;
        if part.samples == 0 {
            return None;
        }
        rest = rest.get(length..)?;
    }
    let (layout, deep) = match first.code {
        Code::DolbyDigitalPlus => (data[4] >> 1 & 7, data[4] & 1),
        _ => {
            let head = *data.get(6)?;
            let layout = head >> 5;
            // How loud the middle, the back and old surround sound are, each only where there is such a one.
            let middle = layout & 1 == 1 && layout != 1;
            let levels = [middle, layout & 4 != 0, layout == 2];
            let before = 2 * levels.iter().filter(|is_there| **is_there).count();
            (layout, head >> (4 - before) & 1)
        }
    };
    Some(LAYOUTS[usize::from(layout)] + deep)
}

/// A frame of AAC and its length in bytes.
fn aac(data: &[u8]) -> Option<(Frame, usize)> {
    const RATES: [u32; 12] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000,
    ];
    /// The plain kind. Nobody uses the others, and the decoder has not been tried with them.
    const LOW_COMPLEXITY: u8 = 1;
    let &[_, kind, form, high, middle, low, blocks] = data.first_chunk()?;
    let is_head = kind & 0xf6 == 0xf0 && form >> 6 == LOW_COMPLEXITY;
    let rate = *RATES.get(usize::from(form >> 2 & 15)).filter(|_| is_head)?;
    let length = usize::from(high & 3) << 11 | usize::from(middle) << 3 | usize::from(low >> 5);
    let frame = Frame {
        code: Code::Aac,
        rate,
        samples: 1024 * (1 + u32::from(blocks & 3)),
    };
    (length > AAC_HEAD).then_some((frame, length))
}

/// A part of a frame in one of Dolby's formats and its length in bytes. The fifth number of the
/// format tells them apart.
fn dolby(data: &[u8]) -> Option<(Frame, usize)> {
    let &[_, _, high, low, form, version] = data.first_chunk()?;
    match version >> 3 {
        0..=8 => {
            /// Kilobits per second.
            const SPEEDS: [u32; 19] = [
                32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576,
                640,
            ];
            let samples = 6 * BLOCK;
            let rate = *DOLBY.get(usize::from(form >> 6))?;
            let speed = *SPEEDS.get(usize::from(form >> 1 & 31))?;
            // It is counted in whole words of 16 bits. At 44.1 kHz they do not come out even, so
            // there every speed has two lengths.
            let words = speed * 1000 / 16 * samples / rate;
            let words = words + u32::from(form & 1 == 1 && rate == 44_100);
            let frame = Frame {
                code: Code::DolbyDigital,
                rate,
                samples,
            };
            Some((frame, words as usize * 2))
        }
        11..=16 => {
            let (kind, number) = (high >> 6, high >> 3 & 7);
            let words = (usize::from(high & 7) << 8 | usize::from(low)) + 1;
            let rate = *DOLBY.get(usize::from(form >> 6))?;
            let blocks = [1, 2, 3, 6][usize::from(form >> 4 & 3)];
            // 1 adds channels to the part before it, and a number above 0 is another program.
            let is_main = matches!(kind, 0 | 2) && number == 0;
            let frame = Frame {
                code: Code::DolbyDigitalPlus,
                rate,
                samples: if is_main { blocks * BLOCK } else { 0 },
            };
            (kind != 3).then_some((frame, words * 2))
        }
        _ => None,
    }
}

/// The data of a message with an encrypted frame. Nothing if it is too long for one.
pub fn pack(code: Code, frame: &[u8], seal: &Seal) -> Option<Vec<u8>> {
    let message = [frame, &seal.to_bytes(), &[code.number()]].concat();
    (message.len() <= LONGEST).then_some(message)
}

/// Take both off such a message. The encrypted frame stays.
pub fn unpack(message: &mut Vec<u8>) -> Result<(Frame, Seal)> {
    let code = message.pop().and_then(Code::from_number);
    let code = code.ok_or(ErrorKind::InvalidData)?;
    let seal = Seal::take(message)?;
    let frame = Frame::sealed(code, message, seal.head());
    Ok((frame.ok_or(ErrorKind::InvalidData)?, seal))
}

#[cfg(test)]
mod tests {
    use super::super::seal::Part;
    use super::*;

    /// A head and nothing real behind it.
    fn frame(head: &[u8], length: usize) -> Vec<u8> {
        let mut frame = head.to_vec();
        frame.resize(length, 0);
        frame
    }

    /// The code and the microseconds.
    fn read(data: &[u8]) -> Option<(Code, i64)> {
        Frame::read(data).map(|frame| (frame.code, frame.span()))
    }

    /// The heads that Chromium puts in front of AAC with 5.1 channels: 48 kHz, 44.1 kHz, and
    /// HE-AAC, which names the half of its rate.
    const AAC: [[u8; 7]; 3] = [
        [0xff, 0xf1, 0x4d, 0x80, 0x20, 0x1f, 0xfc],
        [0xff, 0xf1, 0x51, 0x80, 0x20, 0x1f, 0xfc],
        [0xff, 0xf1, 0x59, 0x80, 0x20, 0x1f, 0xfc],
    ];

    #[test]
    fn aac_plays_for_1024_samples_of_the_rate_in_its_head() {
        let spans = AAC.map(|head| read(&frame(&head, 256)));
        let expected = [21_333, 23_219, 42_666].map(|span| Some((Code::Aac, span)));
        assert_eq!(spans, expected);
        // Four blocks in one frame, and two frames in one message.
        let mut long = frame(&AAC[0], 256);
        long[6] |= 3;
        assert_eq!(read(&long), Some((Code::Aac, 85_333)));
        let two = [frame(&AAC[0], 256), frame(&AAC[0], 256)].concat();
        assert_eq!(read(&two), Some((Code::Aac, 42_666)));
    }

    #[test]
    fn an_encrypted_frame_is_known_by_what_anybody_can_read_of_it() {
        let mut aac = frame(&AAC[0], 256);
        let known = Frame::read(&aac);
        assert!(known.is_some());
        // The encrypted part can look like anything, also like another head.
        aac[7..14].copy_from_slice(&AAC[1]);
        assert_eq!(Frame::sealed(Code::Aac, &aac, 7), known);
        assert_eq!(Frame::sealed(Code::Aac, &aac, 6), None);
        aac.push(0);
        assert_eq!(Frame::sealed(Code::Aac, &aac, 7), None);
        for code in [Code::DolbyDigital, Code::DolbyDigitalPlus] {
            let frame = Frame::sealed(code, &[9; 768], 0).unwrap();
            assert_eq!((frame.code, frame.span()), (code, 32_000));
            assert_eq!(Frame::sealed(code, &[], 0), None);
            assert_eq!(Frame::sealed(code, &[9; LONGEST + 1], 0), None);
        }
        for code in [Code::Aac, Code::DolbyDigital, Code::DolbyDigitalPlus] {
            assert_eq!(Code::from_number(code.number()), Some(code));
        }
        assert_eq!([0, 4].map(Code::from_number), [None; 2]);
    }

    #[test]
    fn an_encrypted_frame_brings_its_code_and_its_seal() {
        let data = frame(&AAC[0], 256);
        let part = |clear, sealed| vec![Part { clear, sealed }];
        let seal = |parts| Seal::new(b"key", &[1; 16], parts, 256).unwrap();
        let mut message = pack(Code::Aac, &data, &seal(part(7, 249))).unwrap();
        let (frame, taken) = unpack(&mut message).unwrap();
        assert_eq!(
            (Some(frame), taken),
            (Frame::read(&data), seal(part(7, 249)))
        );
        assert_eq!(message, data);
        // Without a head that anybody can read, only the code of Dolby's formats says enough.
        let hidden = seal(part(0, 256));
        assert!(unpack(&mut pack(Code::Aac, &data, &hidden).unwrap()).is_err());
        let mut message = pack(Code::DolbyDigitalPlus, &data, &hidden).unwrap();
        assert_eq!(unpack(&mut message).unwrap().0.rate, SEALED_DOLBY);
        // An open frame and an unknown code are none.
        assert!(unpack(&mut data.clone()).is_err() && unpack(&mut vec![]).is_err());
        let mut message = pack(Code::Aac, &data, &seal(part(7, 249))).unwrap();
        *message.last_mut().unwrap() = 9;
        assert!(unpack(&mut message).is_err());
        assert!(pack(Code::Aac, &[0; LONGEST], &hidden).is_none());
    }

    #[test]
    fn dolby_digital_has_a_length_for_each_speed() {
        // Speed 448 kbit/s at 48, 44.1 and 32 kHz, from the table in ETSI TS 102 366, 4.4.1.4.
        for (form, words, span) in [
            (0x1e, 896, 32_000),
            (0x5e, 975, 34_829),
            (0x5f, 976, 34_829),
            (0x9e, 1344, 48_000),
        ] {
            let head = [0x0b, 0x77, 1, 2, form, 0x40];
            let data = frame(&head, words * 2);
            assert_eq!(read(&data), Some((Code::DolbyDigital, span)), "{form:x}");
            assert_eq!(read(&data[1..]), None);
            assert_eq!(read(&data[..data.len() - 1]), None);
        }
    }

    /// 768 bytes at 48 kHz. The kind and the number of a part, and how many blocks it has.
    fn plus(kind: u8, number: u8, blocks: u8) -> Vec<u8> {
        let second = [1, 2, 3, 6].iter().position(|n| *n == blocks).unwrap();
        let head = [
            0x0b,
            0x77,
            kind << 6 | number << 3 | 1,
            0x7f,
            (second as u8) << 4 | 0x0f,
            0x80,
        ];
        frame(&head, 768)
    }

    #[test]
    fn plus_counts_only_the_main_program() {
        let is = |parts: &[Vec<u8>]| read(&parts.concat());
        let film = Some((Code::DolbyDigitalPlus, 32_000));
        assert_eq!(is(&[plus(0, 0, 6)]), film);
        // Two more channels, another language, and six short parts.
        assert_eq!(is(&[plus(0, 0, 6), plus(1, 0, 6)]), film);
        assert_eq!(is(&[plus(0, 0, 6), plus(0, 1, 6)]), film);
        let short = [(); 6].map(|()| plus(0, 0, 1));
        assert_eq!(is(&short), film);
        // The old format with an addition, as on a disc.
        let old = frame(&[0x0b, 0x77, 0, 0, 0x1e, 0x40], 1792);
        assert_eq!(is(&[old, plus(1, 0, 6)]), film);
        // Additions to nothing, a kind that does not exist, and half of a rate.
        assert_eq!(is(&[plus(1, 0, 6)]), None);
        assert_eq!(is(&[plus(3, 0, 6)]), None);
        let mut half = plus(0, 0, 6);
        half[4] |= 0xc0;
        assert_eq!(is(&[half]), None);
    }

    #[test]
    fn everything_else_stays_outside() {
        let good = frame(&AAC[0], 256);
        for (at, value) in [
            // Another layer, another kind of AAC, a rate that does not exist, no length.
            (1, 0xf3),
            (2, 0x0d),
            (2, 0x7d),
            (4, 0x00),
        ] {
            let mut bad = good.clone();
            bad[at] = value;
            assert_eq!(read(&bad), None, "{at}: {value:x}");
        }
        let behind = [&good[..], &[0]].concat();
        let both = [good.clone(), plus(0, 0, 6)].concat();
        let mut other = frame(&AAC[1], 256);
        other.extend(&good);
        for bad in [&behind[..], &both, &other, &good[..255], &good[..6], &[]] {
            assert_eq!(read(bad), None);
        }
        // Plain samples, IEC 61937, DTS and MP3.
        for head in [
            [0; 6],
            [0x72, 0xf8, 0x1f, 0x4e, 1, 0],
            [0x7f, 0xfe, 0x80, 1, 0, 0],
        ] {
            assert_eq!(read(&frame(&head, 512)), None);
        }
        assert_eq!(read(&frame(&[0xff, 0xfb, 0x90, 0x64], 384)), None);
        let many = vec![good; LONGEST / 256 + 1].concat();
        assert_eq!(read(&many), None);
    }

    #[test]
    fn a_head_says_how_many_channels_play() {
        // The first bytes of what FFmpeg makes of silence.
        let heads: [(u8, [&[u8]; 3]); 6] = [
            (
                1,
                [
                    &[0x0b, 0x77, 0, 0, 0x54, 0x40, 0x2f, 0x84],
                    &[0x0b, 0x77, 1, 0xa0, 0x72, 0x87],
                    &[0xff, 0xf1, 0x50, 0x40, 3, 0x9f, 0xfc],
                ],
            ),
            (
                2,
                [
                    &[0x0b, 0x77, 0, 0, 0x54, 0x40, 0x43, 0xe1],
                    &[0x0b, 0x77, 1, 0xa0, 0x74, 0x87],
                    &[0xff, 0xf1, 0x50, 0x80, 3, 0xdf, 0xfc],
                ],
            ),
            (
                3,
                [
                    &[0x0b, 0x77, 0, 0, 0x54, 0x40, 0x6b, 0xe1],
                    &[0x0b, 0x77, 1, 0xa0, 0x76, 0x87],
                    &[0xff, 0xf1, 0x50, 0xc0, 4, 0x5f, 0xfc],
                ],
            ),
            (
                4,
                [
                    &[0x0b, 0x77, 0, 0, 0x54, 0x40, 0xcb, 0xe1],
                    &[0x0b, 0x77, 1, 0xa0, 0x7c, 0x87],
                    &[0xff, 0xf1, 0x51, 0, 4, 0x5f, 0xfc],
                ],
            ),
            (
                5,
                [
                    &[0x0b, 0x77, 0, 0, 0x54, 0x40, 0xea, 0xf8],
                    &[0x0b, 0x77, 1, 0xa0, 0x7e, 0x87],
                    &[0xff, 0xf1, 0x51, 0x40, 4, 0xff, 0xfc],
                ],
            ),
            (
                6,
                [
                    &[0x0b, 0x77, 0, 0, 0x54, 0x40, 0xeb, 0xf8],
                    &[0x0b, 0x77, 1, 0xa0, 0x7f, 0x87],
                    &[0xff, 0xf1, 0x51, 0x80, 5, 0x7f, 0xfc],
                ],
            ),
        ];
        for (count, heads) in heads {
            for head in heads {
                let length = dolby(head).or_else(|| aac(head)).unwrap().1;
                assert_eq!(channels(&frame(head, length)), Some(count), "{head:x?}");
            }
        }
        // Two further channels behind the usual six.
        let main = frame(&[0x0b, 0x77, 1, 0xa0, 0x7f, 0x87], 834);
        let further = frame(&[0x0b, 0x77, 0x41, 0xa0, 0x74, 0x87], 834);
        assert_eq!(channels(&[main, further].concat()), None);
        assert_eq!(channels(&[]), None);
    }
}
