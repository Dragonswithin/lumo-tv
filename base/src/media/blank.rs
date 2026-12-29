// SPDX-License-Identifier: GPL-2.0-or-later
//! One black picture through the TV's decoder, for a display that has to know movies before the
//! first one comes, and that has to forget the size of the last one.
//!
//! The picture processor sends everything from inside the TV in another way once it has had a movie
//! from the decoder, see `picture::movie`. That change takes two seconds, and nothing can be seen
//! meanwhile. So the player gives the decoder this picture as soon as somebody chooses Chromecast,
//! while the screen is black anyway. The page comes after it, and the first movie finds everything
//! ready.
//!
//! The processor also keeps pictures in the memory, in the size of the movie. It goes on reading
//! that much when the movie is over and the decoder closed, and even behind HDMI-5, where nobody
//! looks at it. All other parts get less of the memory meanwhile. Only another movie on Chromecast
//! changes the size, so this small one also comes after the last movie.
//!
//! It is a movie like any other one for the decoder and the display, but no receiver knows about
//! it. One of the receiver counts more: `media::Player` ends a `Blank` when that begins, and the
//! display gets ready for that one instead. If the decoder does not take the picture, the page
//! stays as it is, and the first movie brings the change.
use super::clock::{Clock, ticks};
use super::movie::{EARLY, START};
use super::opening::{Beginning, Opening, Progress};
use super::video::{Decoder, Nature, Video};
use super::{Turn, turn};
use crate::note;
use crate::picture::BLANK;
use crate::sound::Sound;
use lumo_line::cast::video::Code;
use std::io::{Error, ErrorKind, Result};
use std::time::{Duration, Instant};

/// Black, 640 to 360, as H.264: what the decoder has to know about the size and the coding, and one
/// picture. Made with x264 by
/// `ffmpeg -f lavfi -i color=black:s=640x360:r=60,format=yuv420p -frames:v 1 -c:v libx264
/// -profile:v main -preset veryslow -tune stillimage -x264-params keyint=60:bframes=0:ref=1:
/// colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv -bsf:v filter_units=remove_types=6
/// black.264`, with the x264 parameters in one word.
const BLACK: [u8; 130] = [
    0x00, 0x00, 0x00, 0x01, 0x67, 0x4d, 0x40, 0x1f, 0xda, 0x02, 0x80, 0xbf, 0xe5, 0xc0, 0x5a, 0x80,
    0x80, 0x80, 0xa0, 0x00, 0x00, 0x03, 0x00, 0x20, 0x00, 0x00, 0x0f, 0x01, 0xe3, 0x06, 0x54, 0x00,
    0x00, 0x00, 0x01, 0x68, 0xef, 0x0f, 0x13, 0x20, 0x00, 0x00, 0x01, 0x65, 0x88, 0x84, 0x0a, 0xce,
    0x7f, 0xfe, 0xf6, 0x73, 0x7c, 0x0a, 0x6b, 0x6d, 0xb0, 0x95, 0x2e, 0x05, 0x76, 0xf7, 0x66, 0xa3,
    0xe5, 0xd0, 0x92, 0xe5, 0xfb, 0x10, 0x60, 0xfa, 0xd0, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00,
    0x00, 0x10, 0x0f, 0xd2, 0xde, 0xf5, 0xcc, 0x62, 0x5b, 0xe5, 0x20, 0x00, 0x00, 0x09, 0xd8, 0x02,
    0x38, 0x0d, 0x10, 0x76, 0x85, 0x74, 0x45, 0xc4, 0x20, 0x47, 0x06, 0x78, 0x96, 0x10, 0xa1, 0xd2,
    0x32, 0x80, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00,
    0x3f, 0x61,
];
/// What the decoder hears about it.
const NATURE: Nature = ([BLANK.width, BLANK.height], BLANK.rate as u32);
/// How long the outputs may need to get free, see `Sound::player_chip`.
const PATIENCE: Duration = Duration::from_secs(1);

/// The picture on its way. The clock has to stop before the decoder.
struct Play {
    clock: Clock,
    video: Video,
    opening: Opening,
}

pub(super) struct Blank {
    since: Instant,
    play: Option<Play>,
}

impl Blank {
    pub fn new(now: Instant) -> Self {
        Self {
            since: now,
            play: None,
        }
    }

    /// Go on with it. Once the display has shown the picture, this leaves the decoder open for a
    /// movie, and the answer is true.
    pub fn follow(
        &mut self,
        decoder: &mut Decoder,
        sound: Option<&Sound>,
        is_visible: bool,
        now: Instant,
        turn: Turn,
    ) -> Result<bool> {
        let Some(Play {
            clock,
            video,
            opening,
        }) = &mut self.play
        else {
            let chip = match sound.map(Sound::player_chip) {
                None => decoder.chip()?,
                Some(Ok(chip)) => chip,
                Some(Err(_)) if now < self.since + PATIENCE => return Ok(false),
                Some(Err(error)) => return Err(error),
            };
            let clock = Clock::open(chip, START, turn)?;
            let video = begin(decoder.open(Code::H264.into(), None)?)?;
            let opening = Opening::new(Instant::now());
            self.play = Some(Play {
                clock,
                video,
                opening,
            });
            return Ok(false);
        };
        let beginning = Beginning {
            at: START,
            first: START,
            old: 0,
            is_empty: false,
            is_visible,
        };
        match opening.follow(video, clock, beginning, now, turn)? {
            Progress::Opening => return Ok(false),
            Progress::Ready if is_visible => {}
            Progress::Ready => note!("media: the display does not say that it shows the picture"),
            Progress::Nothing(_) => {
                let error = "no picture comes out";
                return Err(Error::new(ErrorKind::TimedOut, error));
            }
        }
        turn::proven();
        if let Some(Play { clock, video, .. }) = self.play.take() {
            drop(clock);
            decoder.keep(video, None, None);
        }
        Ok(true)
    }
}

/// Opening the decoder can have taken all the time of a look, so this has its own.
fn begin(mut video: Video) -> Result<Video> {
    let turn = Turn::start();
    video.describe(NATURE, turn)?;
    let time = ticks(i64::from(START) * 1000 + EARLY)?;
    if !video.put(&mut BLACK.to_vec(), time)? {
        return Err(Error::other("the queue has no room for the first picture"));
    }
    video.end(turn)?;
    video.play(turn)?;
    Ok(video)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_brings_all_that_a_decoder_has_to_know_before_it() {
        let starts = BLACK.windows(4).filter(|bytes| bytes[..3] == [0, 0, 1]);
        let kinds: Vec<_> = starts.map(|bytes| bytes[3] & 0x1f).collect();
        // The sequence, the picture's set, and one key picture.
        assert_eq!(kinds, [7, 8, 5]);
        assert!(BLACK.starts_with(&[0, 0, 0, 1]));
    }

    #[test]
    fn without_a_decoder_it_ends_at_once() {
        let mut decoder = Decoder::new(None);
        let now = Instant::now();
        let mut blank = Blank::new(now);
        let result = blank.follow(&mut decoder, None, false, now, Turn::start());
        assert!(result.is_err() && blank.play.is_none());
    }
}
