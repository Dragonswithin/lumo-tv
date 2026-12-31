// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV's own decoder can play, once for everybody who promises something about movies.
//!
//! The Cast library answers apps with `rate` before they choose a stream, and it names the `Code` of
//! each stream in the first `Kind::VideoShape` of `media`. The base opens the decoder for that
//! code and refuses what is beyond `attempt`. Whoever tells phones or pages how large a movie may
//! be takes the numbers from here, too.
//!
//! H.264 and VP8 share a core. HEVC and VP9 each have their own, and the display competes with
//! VP9 for memory bandwidth. The M60-D1 has separate limits for source selection and playback
//! of a file the sender has already chosen. Only H.264 also has a software fallback in Cast.
//! Panel measurements are tracked separately in docs/issues.md.

pub mod annex;
pub mod headers;
pub mod hevc;
pub mod vp9;

/// How the pictures of a stream are compressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Code {
    /// 8 bits. The only one that the player can also decode by itself.
    #[default]
    H264,
    /// 8 or 10 bits, also with HDR10.
    Hevc,
    /// Profile 0 only, that is 8 bits. The decoder does not know the profiles for HDR.
    Vp9,
    /// Always 8 bits. Old WebM files have it, and a computer sends its screen in it if it has no
    /// encoder for H.264.
    Vp8,
}

/// How often pictures up to this size may come per second.
struct Limit {
    size: [u16; 2],
    /// Offer this rate when the sender has a choice of streams.
    rate: u16,
    /// With so many, the movie is still worth a try. Somebody who sends a file has no other form.
    attempt: u16,
}

/// Too many pictures per second are no reason to refuse a movie.
const ANY: u16 = u16::MAX;

/// 4K, as the screen shows it. The Cast library names it to apps as the size of the screen.
pub const UHD: [u16; 2] = [3840, 2160];

/// The most pictures per second of a movie in HEVC that means nothing without Dolby Vision, whatever
/// their size.
///
/// The decoder has it like any other movie. But the picture processor works out the light of each
/// picture and writes the result into its memory, and for a movie it always does so at the pace of 4K
/// with 30 per second. With 60, a camera saw a moving upper half in the raw colors of the stream and a
/// lower half that stood still. With 24, the whole picture was right. Both were in 4K. That the size
/// does not matter was read in the processor's program, and nobody has looked at a smaller one.
pub const DOLBY_VISION: u16 = 30;

impl Code {
    const ALL: [Self; 4] = [Self::H264, Self::Hevc, Self::Vp9, Self::Vp8];

    /// The number in the message that announces the pictures of a stream.
    pub fn number(self) -> i64 {
        self as i64
    }

    pub fn from_number(number: i64) -> Option<Self> {
        Self::ALL.into_iter().find(|code| code.number() == number)
    }

    /// The smaller a picture, the more of them the decoder manages, so the largest come first.
    fn limits(self) -> &'static [Limit] {
        match self {
            // 1080p in whole blocks of 16 rows is 1088 high. Our own processors are no better at more
            // pictures than the decoder.
            Self::H264 => &[Limit {
                size: [1920, 1088],
                rate: 60,
                attempt: ANY,
            }],
            Self::Hevc => &[Limit {
                size: UHD,
                rate: 60,
                attempt: 60,
            }],
            // The paired low latency and noise store change kept both halves
            // moving at these rates on the panel. See movie-completion.md.
            // Even with the extra bandwidth, 4K cannot reach 60.
            Self::Vp9 => &[
                Limit {
                    size: UHD,
                    rate: 30,
                    attempt: 30,
                },
                Limit {
                    size: [2560, 1440],
                    rate: 60,
                    attempt: 60,
                },
            ],
            // Of the largest pictures it decodes 28 per second, of 1080p 46. It says 30 of every
            // movie, so the display leaves out every second picture of one with 60. A computer that
            // sends its screen may send too many for a moment only.
            Self::Vp8 => &[
                Limit {
                    size: [2048, 2048],
                    rate: 25,
                    attempt: ANY,
                },
                Limit {
                    size: [1920, 1088],
                    rate: 30,
                    attempt: ANY,
                },
                Limit {
                    size: [1280, 720],
                    rate: 60,
                    attempt: ANY,
                },
            ],
        }
    }

    /// The shortest side of a picture, and the most columns and rows, that the decoder takes at any
    /// rate. No picture comes out of it for another one, and it does not say so.
    fn sides(self) -> (u16, [u16; 2]) {
        match self {
            // It has 120 by 68 blocks of 16 dots, so nearly every upright picture is too high.
            Self::H264 => (1, [1920, 1088]),
            // The higher a picture, the fewer of them it can keep for the next ones. In 1440x3120 all
            // 30 per second were shown on the TV, in 2160x3840 only 3.
            Self::Hevc => (1, [3840, 3120]),
            // It rounds each side up to 8 dots, and wants 144 of them then.
            Self::Vp9 => (137, [4096, 2304]),
            Self::Vp8 => (1, [2048, 2048]),
        }
    }

    /// Whether a picture that takes this much room fits into the decoder at all. This is about the
    /// coded size, with everything that is cut off later. `rate` and `attempt` are about the visible
    /// part. The shape of the dots belongs to neither, it only counts on the screen.
    pub fn holds(self, [width, height]: [u16; 2]) -> bool {
        let (least, [columns, rows]) = self.sides();
        width <= columns && height <= rows && !(1..least).contains(&width.min(height))
    }

    /// The rate offered for this size. An upright picture which fits takes as much work as
    /// the same one on its side. Zero means the sender did not supply that dimension.
    pub fn rate(self, size: [u16; 2]) -> Option<u16> {
        self.most(size, |limit| limit.rate)
    }

    /// The same for a movie that is here already: with how many it is still worth a try. It may have
    /// gaps then.
    pub fn attempt(self, size: [u16; 2]) -> Option<u16> {
        self.most(size, |limit| limit.attempt)
    }

    fn most(self, [width, height]: [u16; 2], number: fn(&Limit) -> u16) -> Option<u16> {
        if !self.holds([width, height]) {
            return None;
        }
        let [long, short] = [width.max(height), width.min(height)];
        let fits = |limit: &&Limit| long <= limit.size[0] && short <= limit.size[1];
        self.limits().iter().filter(fits).map(number).max()
    }

    /// The highest level of the code's own scale that a stream may name, in the form in which the
    /// receiver asks: ten times the level, for HEVC thirty times. VP8 has no such scale, and a
    /// question without a level comes with 0.
    ///
    /// An encoder may name more than its movie needs, and those in graphics cards do. In HEVC that is
    /// no harm, `rate` decides, so this is 6.2, the last one of the usual scale. In H.264 a level
    /// above 4.2 also allows more than four earlier pictures in 1080p that a picture is made from.
    /// With 16 of them, no picture comes out of the decoder.
    pub fn level(self) -> i32 {
        match self {
            Self::H264 => 42,
            Self::Hevc => 186,
            Self::Vp9 => 50,
            Self::Vp8 => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_survives_its_way_through_a_message() {
        for code in Code::ALL {
            assert_eq!(Code::from_number(code.number()), Some(code));
        }
        assert_eq!(Code::from_number(0), Some(Code::H264));
        assert_eq!(Code::from_number(4), None);
        assert_eq!(Code::from_number(-1), None);
    }

    #[test]
    fn four_k_needs_hevc_for_sixty_pictures() {
        assert_eq!(Code::Hevc.rate(UHD), Some(60));
        assert_eq!(Code::Vp9.rate(UHD), Some(30));
        assert_eq!(Code::Vp9.rate([3840, 1714]), Some(30));
        assert_eq!(Code::Vp9.rate([2560, 1440]), Some(60));
        assert_eq!(Code::Vp9.rate([1920, 1080]), Some(60));
        assert_eq!(Code::H264.rate(UHD), None);
        assert_eq!(Code::H264.rate([1920, 1080]), Some(60));
    }

    #[test]
    fn a_movie_that_is_here_may_need_a_little_more_than_there_is() {
        assert_eq!(Code::Vp9.attempt(UHD), Some(30));
        assert_eq!(Code::Vp9.attempt([2560, 1440]), Some(60));
        assert_eq!(Code::Hevc.attempt(UHD), Some(60));
        for code in [Code::H264, Code::Vp8] {
            assert_eq!(code.attempt([1920, 1080]), Some(ANY));
        }
        // What has no room in the decoder is no question of speed.
        assert_eq!(Code::H264.attempt([1080, 1920]), None);
        assert_eq!(Code::Vp8.attempt(UHD), None);
        // Nobody promises more than is tried.
        for code in Code::ALL {
            assert!(
                code.limits()
                    .iter()
                    .all(|limit| limit.rate <= limit.attempt)
            );
        }
    }

    #[test]
    fn vp8_ends_where_its_decoder_does() {
        assert_eq!(Code::Vp8.rate([1280, 720]), Some(60));
        assert_eq!(Code::Vp8.rate([1920, 1080]), Some(30));
        // The screen of a computer that is not as wide as a TV.
        assert_eq!(Code::Vp8.rate([1920, 1200]), Some(25));
        assert_eq!(Code::Vp8.rate([2048, 2048]), Some(25));
        assert_eq!(Code::Vp8.rate([2064, 1080]), None);
    }

    #[test]
    fn the_decoder_of_h264_has_no_room_for_more_rows() {
        for size in [[1920, 1080], [608, 1080], [1080, 1080], [576, 1024]] {
            assert_eq!(Code::H264.rate(size), Some(60));
        }
        // As phones and some apps send them.
        for size in [[1080, 1920], [720, 1280], [1080, 1350], [1080, 2400]] {
            assert_eq!(Code::H264.rate(size), None);
        }
    }

    #[test]
    fn an_upright_picture_counts_like_a_wide_one_where_it_fits() {
        assert_eq!(Code::Vp8.rate([1080, 1920]), Some(30));
        assert_eq!(Code::Vp9.rate([1080, 1920]), Some(60));
        assert_eq!(Code::Vp9.rate([1296, 2304]), Some(60));
        assert_eq!(Code::Vp9.rate([1440, 2560]), None);
        assert_eq!(Code::Vp9.rate([2160, 3840]), None);
        assert_eq!(Code::Hevc.rate([4096, 2160]), None);
    }

    #[test]
    fn hevc_may_be_higher_than_a_screen_is_wide_but_not_in_4k() {
        // The films and the screens of phones.
        for size in [[1080, 1920], [1440, 2560], [1320, 2868], [1440, 3120]] {
            assert_eq!(Code::Hevc.rate(size), Some(60));
        }
        assert_eq!(Code::Hevc.rate([2160, 3840]), None);
    }

    #[test]
    fn the_decoder_of_vp9_leaves_out_very_small_pictures() {
        // The smallest streams of a wide and of a very wide movie.
        assert_eq!(Code::Vp9.rate([256, 144]), Some(60));
        assert_eq!(Code::Vp9.rate([256, 106]), None);
        assert_eq!(Code::H264.rate([256, 106]), Some(60));
        // A question that names no size, or one side only.
        for size in [[0, 0], [256, 0]] {
            assert_eq!(Code::Vp9.rate(size), Some(60));
        }
    }
}
