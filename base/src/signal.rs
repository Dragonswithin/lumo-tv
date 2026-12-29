// SPDX-License-Identifier: GPL-2.0-or-later
//! What a connected device sends, as the two receivers of the TV measure it.
//!
//! The picture processor measures HDMI-1 to HDMI-4 and the frame converter HDMI-5. Both
//! describe a picture with the same fields in a different order, but they do not mean the
//! same with them. This module turns either one into a `Signal`.
//!
//! The converter knows about 170 formats and has a number for only 13 of them. All others,
//! such as most of a computer and those of old players, come as number 0 with the size that
//! it has measured.
//!
//! The picture processor also has a number for each timing. It tells whether this is one of a
//! computer, see `is_of_computers`. That can differ between two signals of the same size and
//! rate, such as 1080p over DVI and over HDMI.
//!
//! `Signal::purpose` says what a picture is most likely for, as far as its size and its rate tell.
//!
//! Only the picture processor notices an HDR picture. The converter's own program does not
//! read what a device says about that. All that it knows is in `socket_colors`.
use std::fmt::{Display, Formatter, Result};

/// A kind of picture whose values stand for much more light than usual.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Hdr {
    // The numbers of both chips.
    DolbyVision = 1,
    Hdr10 = 2,
    /// The one of television stations.
    Hlg = 3,
}

impl Hdr {
    fn of(number: u8) -> Option<Self> {
        let all = [Self::DolbyVision, Self::Hdr10, Self::Hlg];
        all.into_iter().find(|kind| *kind as u8 == number)
    }

    /// The name that people know, which the TV's network interface has, too.
    pub fn name(self) -> &'static str {
        match self {
            Self::DolbyVision => "Dolby Vision",
            Self::Hdr10 => "HDR10",
            Self::Hlg => "HLG",
        }
    }
}

/// What a picture is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Purpose {
    /// Television, streams, and everything that does not show what it is.
    #[default]
    Any,
    Film,
    Game,
    Computer,
}

impl Purpose {
    pub const ALL: [Self; 4] = [Self::Any, Self::Film, Self::Game, Self::Computer];

    /// What the same picture is for if it comes from this device. Only a film shows that it is no
    /// game. A console in 1440p has the size of a computer, and a computer in 4K the one of
    /// television. With more than 60 pictures per second the time counts at a computer, too.
    pub fn from(self, source: Source) -> Self {
        match (source, self) {
            (_, Self::Film) => Self::Film,
            (Source::Console, _) | (_, Self::Game) => Self::Game,
            (Source::Computer, _) => Self::Computer,
        }
    }
}

/// A device whose name says more than its picture, see `tv::source`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Console,
    Computer,
}

/// The timing and the kind of a picture that arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signal {
    pub width: u16,
    /// All lines of a picture, even if they arrive in two halves.
    pub height: u16,
    pub interlaced: bool,
    /// Pictures per second, or halves of a picture.
    pub rate: u16,
    pub hdr: Option<Hdr>,
}

/// What a receiver sees at its socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Nothing,
    /// Something arrives, but the receiver does not know what it is, or not yet.
    Unknown,
    Picture(Signal),
}

impl Seen {
    /// From the words with which the picture processor answers.
    pub fn from_chip(words: [u32; 5]) -> Self {
        match Signal::from_chip(words) {
            Some(signal) => Self::Picture(signal),
            None if words[0] as u8 == UNKNOWN => Self::Unknown,
            None => Self::Nothing,
        }
    }

    /// From the converter's answer about HDMI-5.
    pub fn from_converter(answer: &[u8]) -> Self {
        match Signal::from_converter(answer) {
            Some(signal) => Self::Picture(signal),
            None if answer.first() == Some(&UNKNOWN) => Self::Unknown,
            None => Self::Nothing,
        }
    }

    pub fn picture(self) -> Option<Signal> {
        match self {
            Self::Picture(signal) => Some(signal),
            _ => None,
        }
    }
}

/// The format codes of the receivers that this module needs by itself. The picture processor
/// has a number for every format, so at `UNKNOWN` it cannot say anything about the signal.
const UNKNOWN: u8 = 0;
pub const NOTHING: u8 = 0x7f;
/// Stands for every format whose number says nothing more than its size.
const NAMELESS: u8 = 1;
/// 1080p. At the picture processor, most of its timings have the second number over DVI, as
/// from some computers.
const FULL_HD: u8 = 0x9f;
const FULL_HD_DVI: u8 = 0xe3;
/// 1400 by 1050, as from older laptops.
const LAPTOP: u8 = 0x60;
const HALVES: u8 = 0x85;
/// The size that the converter gives while its receiver has not made out the signal.
const UNSTEADY: (u16, u16) = (2815, 767);
/// The long and the short side of the pictures that movies are made for, and what people call them.
const FRAMES: [([u16; 2], &str); 8] = [
    ([256, 144], "144p"),
    ([426, 240], "240p"),
    ([640, 360], "360p"),
    ([854, 480], "480p"),
    ([1280, 720], "720p"),
    ([1920, 1080], "1080p"),
    ([2560, 1440], "1440p"),
    ([3840, 2160], "4K"),
];

/// Whether the picture processor counts the signal among the timings of computers. It has a
/// number for every timing that it knows. Those of computers come in one row, with 720p and
/// 1080p over DVI among them. Only the largest came later: 1400 by 1050, and 4K over DVI.
pub fn is_of_computers([format, ..]: [u32; 5]) -> bool {
    matches!(format >> 16, 0x42..=0x62 | 0x8e | 0x90..=0x92)
}

/// The format, the width, the lines and the rate in the converter's answer. All its answers in
/// the TV had 13 bytes.
fn parts(answer: &[u8]) -> Option<(u8, u16, u16, u16)> {
    let answer: &[u8; 13] = answer.try_into().ok()?;
    let pair = |i: usize| u16::from_le_bytes([answer[i], answer[i + 1]]);
    Some((answer[0], pair(3), pair(5), pair(8)))
}

/// Whether the converter's answer clearly means that it has no picture: nothing arrives, or it
/// has not made out what does.
pub fn is_none(answer: &[u8]) -> bool {
    parts(answer)
        .is_some_and(|(format, width, lines, _)| format == NOTHING || (width, lines) == UNSTEADY)
}

impl Signal {
    /// From the words with which the picture processor answers.
    pub fn from_chip([format, size, rate, _, kind]: [u32; 5]) -> Option<Self> {
        let [width, lines] = [size as u16, (size >> 16) as u16];
        // The processor does not say a size for 1080p with 100 or 120 pictures per second, nor
        // for the shorter of a laptop's two timings.
        let (width, lines) = match (format as u8, width) {
            (UNKNOWN | NOTHING, _) => return None,
            (FULL_HD | FULL_HD_DVI, 0) => (1920, 1080),
            (LAPTOP, 0) => (1400, 1050),
            // It counts one line too few in the picture of an old European game console.
            (_, 720) if lines == 287 => (width, 288),
            _ => (width, lines),
        };
        let signal = Self::new(width, lines, rate as u8 != 1, (rate >> 16) as u16)?;
        let hdr = Hdr::of(kind as u8);
        Some(Self { hdr, ..signal })
    }

    /// The same for the pictures of the TV's own decoder. The processor has no number for most
    /// of their sizes. Without a movie, it only gives a rate.
    pub fn of_movie([format, size, rate, more, kind]: [u32; 5]) -> Option<Self> {
        let format = match format as u8 {
            UNKNOWN => format | u32::from(NAMELESS),
            _ if size == 0 => return None,
            _ => format,
        };
        Self::from_chip([format, size, rate, more, kind])
    }

    /// From the converter's answer about HDMI-5. It empties this answer by itself when the
    /// input changes.
    pub fn from_converter(answer: &[u8]) -> Option<Self> {
        let (format, width, lines, rate) = parts(answer)?;
        if is_none(answer) {
            return None;
        }
        // Its byte for a whole picture is always 1. Of the formats without a number, only
        // those of old television have so few lines.
        let halves = format == HALVES || matches!(lines, 240 | 288);
        Self::new(width, lines, halves, rate)
    }

    /// Whether each pixel is as wide as high. Those of standard television are not: 720 by
    /// 480 is the size of an old picture and of a wide one. Old game consoles send half of
    /// these lines, as whole pictures.
    pub fn has_square_pixels(&self) -> bool {
        !(self.width.is_multiple_of(720) && matches!(self.height, 240 | 288 | 480 | 576))
    }

    /// What it is most likely for. A computer or a console that sends the picture of a television
    /// set does not show here, and neither does a film that a player sends with 60 pictures per second.
    pub fn purpose(&self) -> Purpose {
        let is_of_television = match self.height {
            240 | 288 | 480 | 576 => true,
            720 => self.width == 1280,
            1080 => self.width == 1920,
            // The wider one is for cinemas.
            2160 => matches!(self.width, 3840 | 4096),
            _ => false,
        };
        match (self.height, self.rate) {
            _ if !is_of_television => Purpose::Computer,
            // Only consoles from before 2000 send so few lines as whole pictures. Everything with
            // more than 60 pictures is made at that moment by a console or a computer.
            (240 | 288, _) | (_, 61..) => Purpose::Game,
            // Films have 24, or 23.976 where television has 59.94. The chips leave out the rest.
            (_, 23 | 24) if !self.interlaced => Purpose::Film,
            _ => Purpose::Any,
        }
    }

    /// The name of a movie from the net, such as "4K 24 HDR10". Most films leave out their black bars,
    /// so 3840 by 1606 is 4K as well, and an upright movie has the name of the same one lying down.
    pub fn movie_name(&self) -> String {
        let [short, long] = [self.width.min(self.height), self.width.max(self.height)];
        let fits = |frame: &[u16; 2]| long <= frame[0] && short <= frame[1];
        let frame = FRAMES.iter().find(|(frame, _)| fits(frame));
        let hdr = self.hdr.map(|kind| format!(" {}", kind.name()));
        frame.map_or_else(
            || self.to_string(),
            |(_, name)| format!("{name} {}{}", self.rate, hdr.unwrap_or_default()),
        )
    }

    /// Whether its values stand for more light than usual.
    pub fn is_hdr(&self) -> bool {
        self.hdr.is_some()
    }

    fn new(width: u16, lines: u16, interlaced: bool, rate: u16) -> Option<Self> {
        if width == 0 || lines == 0 || rate == 0 {
            return None;
        }
        Some(Self {
            width,
            height: lines.checked_mul(if interlaced { 2 } else { 1 })?,
            interlaced,
            rate,
            hdr: None,
        })
    }
}

impl Display for Signal {
    /// The names that people know: "4K 60 HDR10", "1080p 120", "1080i 60".
    fn fmt(&self, f: &mut Formatter) -> Result {
        match (self.height, self.interlaced) {
            (2160, false) => write!(f, "4K {}", self.rate),
            (height, true) => write!(f, "{height}i {}", self.rate),
            (height @ (240 | 288 | 480 | 576 | 720 | 1080), _) => {
                write!(f, "{height}p {}", self.rate)
            }
            (height, _) => write!(f, "{} x {height}, {}", self.width, self.rate),
        }?;
        match self.hdr {
            Some(kind) => write!(f, " {}", kind.name()),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chip([format, size, rate]: [u32; 3]) -> String {
        let words = [format, size, rate, 0, 0];
        Signal::from_chip(words).map_or("none".into(), |s| s.to_string())
    }

    #[test]
    fn a_movie_needs_no_number_but_a_size() {
        let movie = |words| Signal::of_movie(words).map(|signal| signal.to_string());
        // From a TV: without a movie, then two movies.
        assert_eq!(movie([0x0003_007f, 0, 0x003c_0000, 0, 0]), None);
        let hd = [0x0015_0087, 0x02d0_0500, 0x001e_0001, 0, 0];
        assert_eq!(movie(hd).as_deref(), Some("720p 30"));
        let full_hd = [0x0017_009f, 0x0438_0780, 0x003c_0001, 0, 0];
        assert_eq!(movie(full_hd).as_deref(), Some("1080p 60"));
        let small = [0, 0x0168_0280, 0x0018_0001, 0, 0];
        assert_eq!(movie(small).as_deref(), Some("640 x 360, 24"));
        assert_eq!(movie([0, 0, 0x003c_0001, 0, 0]), None);
    }

    #[test]
    fn a_movie_is_called_after_the_picture_that_it_was_made_for() {
        let name = |width, height, rate, hdr| {
            let signal = Signal {
                width,
                height,
                interlaced: false,
                rate,
                hdr,
            };
            signal.movie_name()
        };
        assert_eq!(name(3840, 2160, 60, Some(Hdr::Hdr10)), "4K 60 HDR10");
        // Films without their black bars, in two shapes.
        assert_eq!(name(3840, 1606, 24, None), "4K 24");
        assert_eq!(name(1920, 800, 24, Some(Hdr::Hlg)), "1080p 24 HLG");
        assert_eq!(name(1440, 1080, 25, None), "1080p 25");
        assert_eq!(name(1080, 1920, 30, None), "1080p 30");
        assert_eq!(name(2560, 1440, 60, None), "1440p 60");
        assert_eq!(name(852, 480, 30, None), "480p 30");
        // The cinema's own 4K is larger than all of them.
        assert_eq!(name(4096, 2160, 24, None), "4K 24");
    }

    #[test]
    fn the_processor_s_answers_get_the_names_people_know() {
        // Measured with test sources on HDMI-1 and, over DVI, on HDMI-4.
        for (words, name) in [
            ([0x0017_009f, 0x0438_0780, 0x003c_0001], "1080p 60"),
            ([0x0017_009f, 0x0438_0780, 0x0018_0001], "1080p 24"),
            ([0x0017_009f, 0, 0x0064_0001], "1080p 100"),
            ([0x0017_009f, 0, 0x0078_0001], "1080p 120"),
            ([0x0057_00e3, 0x0438_0780, 0x003c_0001], "1080p 60"),
            ([0x0057_00e3, 0, 0x0064_0001], "1080p 100"),
            ([0x0057_00e3, 0, 0x0078_0001], "1080p 120"),
            ([0x0015_0087, 0x02d0_0500, 0x003c_0001], "720p 60"),
            ([0x0016_0085, 0x021c_0780, 0x003c_0000], "1080i 60"),
            ([0x000d_0083, 0x01e0_02d0, 0x003c_0001], "480p 60"),
            ([0x0087_00a2, 0x00f0_02d0, 0x003c_0001], "240p 60"),
            ([0x0089_0082, 0x011f_02d0, 0x0032_0001], "288p 50"),
            ([0x008f_0061, 0x0870_0f00, 0x003c_0001], "4K 60"),
            ([0x008e_0060, 0x041a_0578, 0x003c_0001], "1400 x 1050, 60"),
            ([0x008e_0060, 0, 0x003c_0001], "1400 x 1050, 60"),
            ([0x0003_007f, 0, 0x0078_0001], "none"),
        ] {
            assert_eq!(chip(words), name);
        }
        assert_eq!(
            chip([0x0001_0042, 0x0300_0400, 0x003c_0001]),
            "1024 x 768, 60"
        );
    }

    #[test]
    fn a_computer_s_timing_and_video_over_dvi_have_numbers_of_their_own() {
        // Measured with test sources, all with the form of the colors on the line.
        let is_of_computers = |format| is_of_computers([format, 0, 0, 0, 0]);
        for format in [
            0x0044_00c5, // 640 by 480
            0x0047_00c9, // 800 by 600
            0x004c_00cf, // 1024 by 768
            0x0050_00d3, // 720p over DVI
            0x0057_00e3, // 1080p over DVI
            0x005b_00de, // 1680 by 1050
            0x008e_0060, // 1400 by 1050
            0x0091_0063, // 4K over DVI
            0x0092_0064, // 4096 by 2160 over DVI
        ] {
            assert!(is_of_computers(format), "{format:x}");
        }
        for format in [
            0x000d_0083, // 480p
            0x0015_0087, // 720p
            0x0016_0085, // 1080i
            0x0017_009f, // 1080p
            0x008f_0061, // 4K
            0x0093_0062, // 4096 by 2160
            0x0003_007f, // nothing
            0x0002_0000, // unknown
        ] {
            assert!(!is_of_computers(format), "{format:x}");
        }
    }

    #[test]
    fn a_measurement_that_makes_no_sense_is_no_picture() {
        for size in [0x0000_0780, 0x021c_0000, 0x8000_0780, 0xffff_ffff] {
            assert_eq!(chip([0x0016_0085, size, 0x003c_0000]), "none");
        }
        assert_eq!(chip([0x0016_0085, 0x021c_0780, 0]), "none");
    }

    #[test]
    fn only_standard_television_has_no_square_pixels() {
        for (width, lines, square) in [
            (720, 240, false),
            (720, 287, false),
            (720, 480, false),
            (1440, 576, false),
            (640, 480, true),
            (1440, 900, true),
            (1280, 720, true),
            (1920, 1080, true),
        ] {
            let words = [0x0001_0042, lines << 16 | width, 0x003c_0001, 0, 0];
            let signal = Signal::from_chip(words).unwrap();
            assert_eq!(signal.has_square_pixels(), square, "{width} x {lines}");
        }
    }

    #[test]
    fn size_and_rate_show_what_some_pictures_are_for() {
        for (width, height, rate, purpose) in [
            (1920, 1080, 60, Purpose::Any),
            (3840, 2160, 50, Purpose::Any),
            // Television in Europe has films with 25, but also everything else.
            (1920, 1080, 25, Purpose::Any),
            (3840, 2160, 30, Purpose::Any),
            // A computer starts with it, and a console that found nothing better.
            (640, 480, 60, Purpose::Any),
            (720, 576, 50, Purpose::Any),
            (1920, 1080, 24, Purpose::Film),
            (3840, 2160, 23, Purpose::Film),
            (4096, 2160, 24, Purpose::Film),
            (1920, 1080, 120, Purpose::Game),
            (1280, 720, 120, Purpose::Game),
            (720, 240, 60, Purpose::Game),
            (1440, 288, 50, Purpose::Game),
            (1024, 768, 60, Purpose::Computer),
            (1366, 768, 60, Purpose::Computer),
            (1440, 900, 75, Purpose::Computer),
            (1920, 1200, 60, Purpose::Computer),
            (2560, 1080, 60, Purpose::Computer),
        ] {
            let signal = Signal::new(width, height, false, rate).unwrap();
            assert_eq!(signal.purpose(), purpose, "{signal}");
        }
        // 1080i with 24 whole pictures does not exist, and halves are always television.
        let halves = Signal::new(720, 240, true, 60).unwrap();
        assert_eq!(halves.purpose(), Purpose::Any);
    }

    #[test]
    fn the_processor_names_the_kind_of_an_hdr_picture() {
        // The first two were measured with test sources on HDMI-1.
        for (kind, name) in [
            (0, "4K 60"),
            (2, "4K 60 HDR10"),
            (3, "4K 60 HLG"),
            (1, "4K 60 Dolby Vision"),
            (4, "4K 60"),
        ] {
            let words = [0x008f_0061, 0x0870_0f00, 0x003c_0001, 0, kind];
            assert_eq!(Signal::from_chip(words).unwrap().to_string(), name);
        }
        assert_eq!(Signal::from_chip([0x0003_007f, 0, 0x0078_0001, 0, 2]), None);
    }

    /// The converter's answer for a format, with the values of its own program.
    fn converter(format: u8, width: u16, lines: u16, rate: u16) -> [u8; 13] {
        let ([a, b], [c, d]) = (width.to_le_bytes(), lines.to_le_bytes());
        let [e, f] = rate.to_le_bytes();
        [format, 0, 0, a, b, c, d, 1, e, f, 0, 0, 0]
    }

    #[test]
    fn the_converter_s_answers_get_the_same_names() {
        for (answer, name) in [
            (converter(0x9f, 1920, 1080, 120), "1080p 120"),
            (converter(0x61, 3840, 2160, 60), "4K 60"),
            (converter(0x87, 1280, 720, 60), "720p 60"),
            (converter(0x83, 720, 480, 60), "480p 60"),
            // It says that these are whole pictures, too.
            (converter(0x85, 1920, 540, 60), "1080i 60"),
            (converter(0, 1440, 240, 60), "480i 60"),
            (converter(0, 720, 288, 50), "576i 50"),
        ] {
            let signal = Signal::from_converter(&answer).unwrap();
            assert_eq!(signal.to_string(), name);
        }
    }

    #[test]
    fn a_computer_needs_no_format_number_on_hdmi_5() {
        for (width, lines, rate) in [
            (800, 600, 60),
            (1024, 768, 75),
            (1366, 768, 60),
            (1440, 900, 60),
            (1920, 1200, 60),
        ] {
            let signal = Signal::from_converter(&converter(0, width, lines, rate)).unwrap();
            assert_eq!((signal.width, signal.height), (width, lines));
            assert_eq!((signal.interlaced, signal.rate), (false, rate));
        }
    }

    #[test]
    fn a_signal_that_no_receiver_knows_is_more_than_nothing() {
        // What the processor said in the first second of a new signal, and before that.
        let unknown = [0x0002_0000, 0x02ff_0aff, 0x003c_0001, 0, 0];
        assert_eq!(Seen::from_chip(unknown), Seen::Unknown);
        let nothing = [0x0003_007f, 0, 0x003c_0001, 0, 0];
        assert_eq!(Seen::from_chip(nothing), Seen::Nothing);
        let unsteady = converter(0, 2815, 767, 60);
        assert_eq!(Seen::from_converter(&unsteady), Seen::Unknown);
        for answer in [&converter(0x7f, 0, 0, 0)[..], &[]] {
            assert_eq!(Seen::from_converter(answer), Seen::Nothing);
        }
        let picture = Seen::from_converter(&converter(0x61, 3840, 2160, 60));
        assert_eq!(picture.picture().unwrap().to_string(), "4K 60");
    }

    #[test]
    fn the_converter_can_have_nothing_yet() {
        let nothing = converter(0x7f, 0, 0, 0);
        let unsteady = converter(0, 2815, 767, 60);
        for answer in [&nothing[..], &unsteady, &[0; 13], &nothing[..12], &[]] {
            assert_eq!(Signal::from_converter(answer), None);
        }
    }
}
