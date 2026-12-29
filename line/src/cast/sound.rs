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
    (length > 7).then_some((frame, length))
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

#[cfg(test)]
mod tests {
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
}
