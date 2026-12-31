// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV really gets of a film, read from the messages on their way to the decoder.
//!
//! The catalog of a server can be wrong about a file, and a film that the server converts has another form anyway.
//! So `hear` looks at the same headers as the decoder: the size and the code that go ahead of the pictures, the
//! curve in the parameter sets of HEVC, the head of each sound frame, and the times of the pictures. All of this is
//! at the start of a message, so it costs nothing to look at every one. `controller` adds what only the title knows.
use lumo_line::cast::{
    media::{Kind, Message},
    sound::{self, Frame},
    video::{Code, hevc},
};
use lumo_line::player::FilmRate;
use lumo_line::player::format::{Format, Range};

/// The pictures of a second or less. They come in the order of the decoder, and one that others need comes up to
/// `LATE` places too early. So the last ones of the window wait for the next one.
const WINDOW: usize = 32;
const LATE: usize = 8;
/// Matroska rounds to milliseconds, so two pictures can be so many microseconds nearer or further.
const ROUNDING: i64 = 1_500;

#[derive(Default)]
pub(super) struct Delivered {
    pub format: Format,
    times: Vec<i64>,
}

impl Delivered {
    /// The same file goes on at another place.
    pub fn moved(mut self) -> Self {
        self.times.clear();
        self
    }

    pub fn hear(&mut self, message: &Message) {
        let format = &mut self.format;
        match message.kind {
            Kind::VideoShape => {
                let code = message.code().or(message.turned().map(|(_, code, _)| code));
                format.picture = code.or(format.picture);
                let size = FilmRate::read(message).map(|(_, size)| size);
                format.size = size.or(message.shape()).or(format.size);
            }
            Kind::Picture => {
                match format.picture {
                    // Most pictures have no parameter set. The last one still counts for them.
                    Some(Code::Hevc) => {
                        if let Some(set) = hevc::headers(&message.data).flatten().next() {
                            format.range = Some(match set.transfer {
                                Some(16) => Range::Hdr10,
                                Some(18) => Range::Hlg,
                                _ => Range::Sdr,
                            });
                        }
                    }
                    Some(_) => format.range = Some(Range::Sdr),
                    None => {}
                }
                self.times.push(message.pts);
                if self.times.len() == WINDOW {
                    format.rate = rate(&mut self.times);
                }
            }
            Kind::Frame => {
                if let Some(frame) = Frame::read(&message.data) {
                    format.sound = Some(frame.code);
                    format.channels = sound::channels(&message.data);
                }
            }
            _ => {}
        }
    }
}

/// Pictures per second if they come evenly. Takes the ones that it has used out of the list.
fn rate(times: &mut Vec<i64>) -> Option<u8> {
    times.sort_unstable();
    let done: Vec<i64> = times.drain(..WINDOW - LATE).collect();
    let step = (done.last()? - done.first()?) / (done.len() as i64 - 1);
    let is_even = done
        .windows(2)
        .all(|two| (two[1] - two[0] - step).abs() <= ROUNDING);
    if !is_even || step <= 0 {
        return None;
    }
    // 23.976 is 24 for a person. Anything further from a whole number has no short name.
    let whole = (1_000_000 + step / 2) / step;
    let is_near = (whole * step - 1_000_000).abs() <= 10_000;
    u8::try_from(whole).ok().filter(|_| is_near)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pictures(delivered: &mut Delivered, step: impl Fn(i64) -> i64) {
        // Each fourth picture comes before the three that need it.
        for group in 0..12 {
            for place in [3, 0, 1, 2] {
                delivered.hear(&Message::new(1, Kind::Picture, step(group * 4 + place)));
            }
        }
    }

    #[test]
    fn the_rate_comes_from_the_times_of_the_pictures() {
        let of = |step: &dyn Fn(i64) -> i64| {
            let mut delivered = Delivered::default();
            pictures(&mut delivered, step);
            delivered.format.rate
        };
        assert_eq!(of(&|n| n * 1_001_000 / 24), Some(24));
        // The same, rounded as in Matroska.
        assert_eq!(of(&|n| (n * 1_001 + 12) / 24 * 1000), Some(24));
        assert_eq!(of(&|n| n * 40_000), Some(25));
        assert_eq!(of(&|n| (n * 1_001 + 30) / 60 * 1000), Some(60));
        // A phone that films as fast as the light allows.
        assert_eq!(of(&|n| n * 33_333 + n % 3 * 5_000), None);
        assert_eq!(of(&|n| n * 80_000), None);
        assert_eq!(of(&|_| 0), None);
    }

    #[test]
    fn a_jump_in_the_same_file_keeps_what_is_known() {
        let mut delivered = Delivered::default();
        delivered.hear(&Message::of_code_since(1, 1, Code::H264));
        delivered.hear(&Message::of_shape(1, [1920, 800]));
        pictures(&mut delivered, |n| n * 40_000);
        let mut delivered = delivered.moved();
        let known = Format {
            size: Some([1920, 800]),
            range: Some(Range::Sdr),
            picture: Some(Code::H264),
            rate: Some(25),
            ..Format::default()
        };
        assert_eq!(delivered.format, known);
        pictures(&mut delivered, |n| 9_000_000 + n * 40_000);
        assert_eq!(delivered.format, known);
        // The film goes on in another size.
        delivered.hear(&FilmRate::Pal.shape(1, [1280, 720]));
        assert_eq!(delivered.format.size, Some([1280, 720]));
        delivered.hear(&Message::of_rotated(1, 1, Code::Hevc, 90));
        assert_eq!(delivered.format.picture, Some(Code::Hevc));
    }
}
