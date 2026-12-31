// SPDX-License-Identifier: GPL-2.0-or-later
//! A film from Player whose pictures lie on their side, because somebody has held the phone upright.
//!
//! Sound, pause, seek and clock are those of every other film, and so is the TV's decoder. Only its
//! pictures take another way: `copy_shown` takes each new one from the decoder, and `plain::Stream`
//! hands it to the menu's layer, where the GPU turns it. That layer covers the decoder's own picture
//! before the first one can come. This is for clear H.264 from Player alone. Sealed films, Cast and
//! web apps are refused here and again in `planes`.
//!
//! If the TV cannot turn the film, `Player::fail` refuses it before its first picture, and a server
//! can send a copy that stands upright.
use super::{Code, Decoder, ErrorKind, Message, Movie, Result, STALLED, VideoTrack};
use crate::media::{Display, plain::Stream, planes::dimensions};
use std::time::{Duration, Instant};

/// Copying a picture takes 13 ms on the TV. More than this many per second would leave the thread
/// too little time for the sound, so every other picture is left out then.
const EVERY: u32 = 31;

impl Movie {
    /// The first word about such a film.
    pub fn turn(&mut self, display: &Display, m: &Message, decoder: &mut Decoder) -> Result<()> {
        let (first, code, degrees) = m.turned().ok_or(ErrorKind::InvalidData)?;
        if self.turned.is_some()
            || self.track != VideoTrack::Absent
            || self.is_protected
            || self.from_cast
            || self.is_announced
            || self.video.is_some()
            || self.refused
            || self.shapes.incoming().is_some()
            || code != Code::H264
        {
            return Err(ErrorKind::InvalidData.into());
        }
        self.turned = Some(Box::new(Stream::start(display, degrees)?));
        self.expect_pictures(code, Some(first), decoder);
        Ok(())
    }

    pub fn is_turned(&self) -> bool {
        self.turned.is_some()
    }

    /// Whether nobody has seen a picture yet, so that the film can begin again with other ones.
    pub fn could_be_turned_elsewhere(&self) -> bool {
        self.is_turned() && !self.is_ready
    }

    /// The size of the pictures before the turn. It comes once and stays.
    pub fn turned_shape(&mut self, m: &Message) -> Result<()> {
        if m.is_sealed || self.shapes.incoming().is_some() {
            return Err(ErrorKind::InvalidData.into());
        }
        match m.shape() {
            Some(size) => self.announce_shape(size),
            None => self.file_shape(m)?,
        }
        match self.shapes.incoming() {
            Some(size) if dimensions(size) => Ok(()),
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }

    /// Whether the layer covers the decoder and can turn pictures. An error means that it never will.
    pub fn can_turn(&self) -> Result<bool> {
        self.turned.as_ref().map_or(Ok(true), |s| s.is_ready())
    }

    /// Whether the film waits until then.
    pub fn waits_for_turn(&self) -> bool {
        matches!(self.can_turn(), Ok(false))
    }

    /// Compare what the pictures say about themselves with what the file has said. 1080 visible rows
    /// have 1088 in the decoder.
    pub fn check_turned(&mut self, m: &Message) -> Result<()> {
        let shape = self.shapes.incoming().ok_or(ErrorKind::InvalidData)?;
        let mut is_described = false;
        for header in lumo_line::cast::h264::presentations(&m.data) {
            let (set, colors) = header.ok_or(ErrorKind::InvalidData)?;
            let turned = self.turned.as_mut().ok_or(ErrorKind::InvalidData)?;
            turned.colors(colors)?;
            is_described = true;
            if set.visible != shape || !set.fits() || set.pixel.is_some_and(|(x, y)| x != y) {
                return Err(ErrorKind::Unsupported.into());
            }
        }
        if self.is_protected
            || self.from_cast
            || m.is_sealed
            || m.place.is_some()
            || self.video.is_none() && !is_described
        {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    /// Take the picture that the decoder has shown since the last look.
    pub(super) fn copy_shown(&mut self, decoder: &Decoder, at: Instant) -> Result<()> {
        let Some(turned) = &mut self.turned else {
            return Ok(());
        };
        if !turned.is_ready()? || self.away || !self.is_ready {
            return Ok(());
        }
        if self.is_protected || self.from_cast || self.code != Code::H264 {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let video = self.video.as_ref().ok_or(ErrorKind::NotConnected)?;
        let visible = self.shapes.incoming().ok_or(ErrorKind::InvalidData)?;
        let rate = self.pace.highest().unwrap_or(30).max(1);
        let step = if rate > EVERY { 2 } else { 1 };
        let time = Duration::from_micros(1_000_000 * u64::from(step) / u64::from(rate));
        let budget = time.saturating_sub(at.elapsed());
        turned.capture(decoder, (video.shown()[0], step), visible, budget)
    }

    /// Whether the last picture is on the screen. A menu can cover the film, and then no picture gets
    /// there. That must not keep the end away for long.
    pub(super) fn displayed(&mut self, now: Instant) -> bool {
        let Some(turned) = self.turned.as_ref() else {
            return true;
        };
        turned.is_presented()
            || now.saturating_duration_since(*self.show_until.get_or_insert(now)) >= STALLED
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::Status;
    use lumo_line::cast::media::Kind;
    use std::sync::Arc;

    fn report(display: &Display, id: u64, phase: &'static str) {
        let status = Status {
            visit: Some(id),
            phase: Some(phase),
            ..Status::default()
        };
        display.report(id, status, false);
    }

    #[test]
    fn the_pictures_have_to_match_the_file_and_the_layer_has_to_be_there_first() -> Result<()> {
        let display = Display::new(Arc::new(|| {}));
        let mut decoder = Decoder::new(None);
        let mut movie = Movie::new(1, 0, false);
        let header = Message::of_rotated(1, 1, Code::H264, 90);
        assert!(!movie.could_be_turned_elsewhere() && movie.can_turn()?);
        movie.turn(&display, &header, &mut decoder)?;
        assert!(movie.turn(&display, &header, &mut decoder).is_err());
        // 1920x1080 in 1920x1088, as FFmpeg's encoder writes it.
        let mut m = Message::new(1, Kind::Picture, 0);
        m.data = vec![
            0, 0, 1, 103, 100, 0, 50, 172, 177, 32, 60, 1, 19, 242, 224, 34,
        ];
        assert!(movie.check_turned(&m).is_err());
        movie.turned_shape(&Message::of_shape(1, [1920, 1080]))?;
        assert!(
            movie
                .turned_shape(&Message::of_shape(1, [1920, 1080]))
                .is_err()
        );
        movie.check_turned(&m)?;
        movie.announce_shape([1920, 1088]);
        assert!(movie.check_turned(&m).is_err());
        movie.announce_shape([1920, 1080]);
        assert!(movie.check_turned(&m.sealed()).is_err());

        let (id, picture) = display.current().unwrap();
        assert!(picture.is_none() && !movie.can_turn()?);
        report(&display, id, "starting");
        assert!(!movie.can_turn()?);
        report(&display, id, "ready");
        assert!(movie.can_turn()? && movie.could_be_turned_elsewhere());
        report(&display, id, "unavailable");
        assert!(movie.can_turn().is_err());
        movie.leave(&mut decoder);
        assert!(display.current().is_none());
        Ok(())
    }

    #[test]
    fn only_sizes_that_the_decoder_takes_can_be_turned_and_a_seek_is_a_new_start() -> Result<()> {
        let display = Display::new(Arc::new(|| {}));
        let mut decoder = Decoder::new(None);
        let mut last = None;
        for (size, fits) in [
            ([1920, 1080], true),
            ([1440, 1080], true),
            ([720, 1280], false),
            ([2224, 1088], false),
        ] {
            let mut movie = Movie::new(3, 0, false);
            movie.turn(
                &display,
                &Message::of_rotated(3, 1, Code::H264, 270),
                &mut decoder,
            )?;
            let id = display.current().unwrap().0;
            assert_ne!(last.replace(id), Some(id));
            assert_eq!(
                movie.turned_shape(&Message::of_shape(3, size)).is_ok(),
                fits
            );
            movie.leave(&mut decoder);
        }
        Ok(())
    }
}
