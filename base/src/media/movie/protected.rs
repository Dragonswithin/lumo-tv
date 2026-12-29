// SPDX-License-Identifier: GPL-2.0-or-later
//! What is different for a movie whose pictures come encrypted.
//!
//! `write_protected` puts a picture into the queue of the decoder, with an order for the sealed side
//! of the processor. `release` gives both decoders what is clear since the last look. `protected_sound`
//! has the way of the sound up to there. For the rest of
//! `movie` a picture has only come when the decoder has it. So when a key is late, the clock waits as
//! it does for a slow receiver, and goes on by itself.
//!
//! `movie` looks for headers that the decoder cannot follow, and for pictures that nobody needs. All of
//! that is in front of the first encrypted byte. The description of Dolby Vision is behind the picture,
//! and in a long movie some encrypted bytes look like one. So `readable` leaves only the others.
//!
//! The pictures of such a movie are for the chip alone. The player's own decoder can do nothing with
//! them, so what others leave to it is the end here, and the receiver hears `Kind::Failed`.
use super::super::feed;
use super::super::sealed::{Waiting, What};
use super::super::supply::LOW;
use super::*;

impl Movie {
    /// The sender says in advance that its pictures are encrypted. The first ones can still be clear.
    pub fn protect(&mut self) {
        self.is_protected = true;
    }

    /// An encrypted picture has come. The message can come again, but its seal waits here from now on.
    pub(super) fn take_seal(&mut self, m: &mut Message) -> Result<()> {
        if self.refused {
            // The player has the clear start of the movie, and can do nothing with this.
            let what = "the decoder has refused a protected movie";
            return Err(Error::new(ErrorKind::Unsupported, what));
        }
        self.seal = Some(Seal::take(&mut m.data)?);
        (self.is_protected, m.is_sealed) = (true, false);
        Ok(())
    }

    /// Only this prefix can contain a readable start code and slice header.
    pub(super) fn clear_head<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        let length = self.seal.as_ref().map_or(data.len(), Seal::head);
        &data[..length.min(data.len())]
    }

    /// Whether this picture is in the form of Dolby Vision that means nothing without its description.
    pub(super) fn is_described(&self, picture: &[u8]) -> bool {
        readable(self.seal.as_ref(), picture).any(description::is_needed)
    }

    /// The decoder needs a longer start code than most pictures have. The seal counts that, too.
    fn lengthen(&mut self, data: &mut Vec<u8>) -> Result<()> {
        let clear = self.clear_head(data).len();
        let added = feed::lengthen(data, clear)?;
        if let Some(seal) = &mut self.seal {
            seal.add_before(added);
        }
        Ok(())
    }

    /// Write a picture where the decoder does not look yet. If no seal has come with it, it is clear.
    /// The answer is false if there is no room for it now, or if only a part of it is there. It has to
    /// come again then.
    pub(super) fn write_protected(
        &mut self,
        (pts, data): (i64, &mut Vec<u8>),
        decoder: &mut Decoder,
        now: Instant,
    ) -> Result<bool> {
        // The decoder has begun with the colors of a plain movie, and only another one can change that.
        if self.code == Code::Hevc
            && self.is_described(data)
            && super::super::hevc::has_slice(self.clear_head(data))
        {
            let what = "a protected movie went on in Dolby Vision";
            return Err(Error::new(ErrorKind::Unsupported, what));
        }
        let ticks = self.time_of_picture(pts)?;
        self.lengthen(data)?;
        let sealed = decoder.sealed()?;
        if (self.seal.as_ref()).is_some_and(|seal| !sealed.has_room(seal)) {
            return Ok(false);
        }
        let video = self.video.as_mut().ok_or(ErrorKind::InvalidData)?;
        let Some(place) = video.write(data)? else {
            return Ok(false);
        };
        let picture = Waiting {
            what: What::Picture { place, ticks },
            pts,
            bytes: data.len(),
        };
        let seal = self.seal.take();
        sealed.add(picture, video.queue()?, seal.as_ref(), now)?;
        self.locked = sealed.due();
        self.shapes.note(pts);
        Ok(true)
    }

    /// Give the decoders everything that is clear by now. The receiver hears about a key that is not valid
    /// any more.
    pub(super) fn release(
        &mut self,
        link: &mut Link,
        decoder: &mut Decoder,
        now: Instant,
        turn: Turn,
    ) -> Result<()> {
        let runs = self.runs();
        if self.video.is_none() && !decoder.is_sealing() {
            return Ok(());
        }
        let sealed = decoder.sealed()?;
        if let Some(name) = sealed.look(now)? {
            link.send(&Message::of_key(self.number, name))?;
        }
        while let Some(piece) = sealed.take(now)? {
            let (place, ticks) = match piece.what {
                What::Picture { place, ticks } => (place, ticks),
                What::Sound(packet) => {
                    self.sound_queue(None)?.0.publish(packet)?;
                    continue;
                }
                What::Nothing => continue,
            };
            let video = self.video.as_mut().ok_or(ErrorKind::InvalidData)?;
            video.publish(place, ticks)?;
            self.given(piece.pts, turn)?;
            (self.supply).picture(piece.pts, piece.bytes, self.position, now);
            if runs && let Some(video) = &mut self.video {
                video.play(turn)?;
            }
        }
        self.locked = sealed.due();
        Ok(())
    }

    /// Whether the clock has to wait for a picture or a sound that is not clear yet. The rest of `movie`
    /// would only find out when a decoder has nothing left.
    pub(super) fn is_locked(&self) -> bool {
        let first = self.locked.first();
        first.is_some_and(|pts| pts.saturating_sub(self.position) < LOW) || self.is_sound_shut()
    }

    /// Whether some of the movie waits for the sealed side and not for room, also while somebody has
    /// paused it. `sealed` has a limit for that.
    pub fn waits_for_key(&self) -> bool {
        self.locked.first().is_some()
    }
}

/// The pieces of a picture that anybody can read. Without a seal that is all of it.
fn readable<'a>(seal: Option<&'a Seal>, picture: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
    let clear = seal.map(|seal| seal.clear(picture));
    let all = seal.is_none().then_some(picture);
    all.into_iter().chain(clear.into_iter().flatten())
}

#[cfg(test)]
mod tests {
    use super::super::super::sealed::Due;
    use super::*;
    use lumo_line::cast::seal::Part;
    use std::os::unix::net::UnixStream;

    fn movie(code: Code) -> Movie {
        let mut movie = Movie::new(3, 0, false);
        movie.code = code;
        movie.is_protected = true;
        movie
    }

    fn picture() -> Message {
        let mut message = Message::new(3, Kind::Picture, 0);
        message.data = vec![0, 0, 1, 0x65, 1, 2, 3, 4];
        message
    }

    fn sealed_picture() -> Message {
        let mut message = picture();
        let parts = vec![Part {
            clear: 4,
            sealed: 4,
        }];
        let seal = Seal::new(b"key", &[1; 16], parts, message.data.len()).unwrap();
        message.data.extend(seal.to_bytes());
        message.is_sealed = true;
        message
    }

    #[test]
    fn a_seal_comes_off_once_however_often_its_picture_has_to_wait() {
        let mut movie = Movie::new(3, 0, false);
        let mut message = sealed_picture();
        movie.take_seal(&mut message).unwrap();
        assert!(movie.is_protected && !message.is_sealed && message == picture());
        // It counts the byte that the start code gets, and only once.
        assert_eq!(movie.seal.as_ref().unwrap().parts()[0].clear, 4);
        for _ in 0..2 {
            movie.lengthen(&mut message.data).unwrap();
            assert_eq!(message.data, [0, 0, 0, 1, 0x65, 1, 2, 3, 4]);
            assert_eq!(movie.seal.as_ref().unwrap().parts()[0].clear, 5);
        }
        // One without its seal is an error and no clear picture.
        message.is_sealed = true;
        assert!(movie.take_seal(&mut message).is_err());
    }

    #[test]
    fn the_clock_waits_for_a_late_key_and_goes_on_by_itself() {
        let mut movie = movie(Code::H264);
        let (a, b) = UnixStream::pair().unwrap();
        let mut sender = Link::new(a).unwrap();
        let mut reader = Link::new(b).unwrap();
        let start = Instant::now();
        let mut look = |movie: &mut Movie, ms| {
            let now = start + Duration::from_millis(ms);
            // There is always enough of everything else.
            movie.supply.sound(movie.position + 1_000_000, now);
            let mut decoder = Decoder::new(None);
            let result = movie.follow(&mut sender, &mut decoder, None, now, Turn::start());
            result.unwrap();
            let answers = std::iter::from_fn(|| reader.take().unwrap());
            answers.map(|m| (m.kind, m.pts)).collect::<Vec<_>>()
        };
        movie.stage = Stage::Filling(start);
        assert_eq!(look(&mut movie, 0), [(Kind::Clock, 0)]);
        // The next picture is encrypted, but not due yet.
        movie.locked.picture = Some(300_000);
        assert_eq!(look(&mut movie, 100), [(Kind::Clock, 100_000)]);
        assert_eq!(look(&mut movie, 200), [(Kind::Held, 200_000)]);
        assert_eq!(look(&mut movie, 5200), [(Kind::Held, 200_000)]);
        movie.locked = Due::default();
        assert_eq!(look(&mut movie, 5300), [(Kind::Clock, 200_000)]);
        assert_eq!(look(&mut movie, 5400), [(Kind::Clock, 300_000)]);
    }

    #[test]
    fn the_end_of_a_movie_waits_for_the_last_key_also_in_a_pause() {
        let mut movie = movie(Code::H264);
        movie.paused = true;
        movie.locked.picture = Some(900_000);
        assert!(movie.waits_for_key() && !movie.is_locked());
        let mut end = Message::new(3, Kind::VideoEnd, 1_000_000);
        let is_over = movie.put(&mut end, &mut Decoder::new(None), None, Turn::start());
        assert!(!is_over.unwrap());
        assert!(movie.end.is_none());
    }

    #[test]
    fn a_protected_movie_ends_where_another_one_goes_to_the_player() {
        let turn = Turn::start();
        let mut other = Movie::new(3, 0, false);
        other.code = Code::H264;
        // There is no decoder here.
        let mut decoder = Decoder::new(None);
        assert!(other.put(&mut picture(), &mut decoder, None, turn).unwrap());
        assert!(!other.is_for_decoder());
        let mut movie = movie(Code::H264);
        assert!(movie.put(&mut picture(), &mut decoder, None, turn).is_err());
        assert!(movie.is_for_decoder() && movie.answer.is_none());
        // The player has the clear start of the other one, but nothing encrypted goes there.
        let mut sealed = sealed_picture();
        assert!(other.put(&mut sealed, &mut decoder, None, turn).is_err());
    }

    #[test]
    fn no_protected_movie_begins_in_a_form_that_changes_its_bytes() {
        for (code, is_possible) in [
            (Code::H264, true),
            (Code::Hevc, true),
            (Code::Vp9, false),
            (Code::Vp8, false),
        ] {
            let form = movie(code).form(&picture().data);
            assert_eq!(form.is_ok(), is_possible, "{code:?}");
        }
    }

    /// The head of a picture in HEVC, and a description without which it means nothing.
    const HEAD: [u8; 6] = [0, 0, 0, 1, 2, 1];
    const LIGHT: [u8; 11] = [0, 0, 0, 1, 0x7c, 1, 0x19, 8, 9, 0, 0x80];

    #[test]
    fn a_clear_description_does_not_make_an_encrypted_slice_header_readable() {
        let mut movie = movie(Code::Hevc);
        let mut decoder = Decoder::new(None);
        for (clear, expected) in [(4, ErrorKind::NotFound), (6, ErrorKind::Unsupported)] {
            let mut data = [&HEAD[..], &LIGHT].concat();
            let parts = vec![
                Part {
                    clear,
                    sealed: 6 - clear,
                },
                Part {
                    clear: 11,
                    sealed: 0,
                },
            ];
            movie.seal = Some(Seal::new(b"key", &[1; 16], parts, data.len()).unwrap());
            assert!(movie.is_described(&data));
            // Only a visible slice header can signal the change of format. Otherwise
            // the attempt reaches the missing chip in this test.
            let error = movie
                .write_protected((0, &mut data), &mut decoder, Instant::now())
                .unwrap_err();
            assert_eq!(error.kind(), expected);
        }
    }

    #[test]
    fn a_start_code_has_to_be_in_the_clear() {
        let mut movie = movie(Code::Hevc);
        let mut data = HEAD.to_vec();
        let parts = vec![Part {
            clear: 3,
            sealed: 3,
        }];
        movie.seal = Some(Seal::new(b"key", &[1; 16], parts, data.len()).unwrap());
        assert_eq!(
            movie.lengthen(&mut data).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(data, HEAD);
    }

    #[test]
    fn encrypted_bytes_are_no_description_whatever_they_look_like() {
        let mut movie = movie(Code::Hevc);
        let data = [&HEAD[..], &LIGHT].concat();
        let sealed = |clear, sealed| {
            let parts = vec![Part { clear, sealed }, Part::default()];
            Seal::new(b"key", &[1; 16], parts, data.len())
        };
        movie.seal = sealed(6, 11);
        assert!(movie.seal.is_some() && !movie.is_described(&data));
        assert!(movie.form(&data).is_ok());
        // One that anybody can read counts, before and behind the encrypted part.
        movie.seal = sealed(17, 0);
        assert!(movie.is_described(&data) && movie.form(&data).is_err());
        let data = [&HEAD[..], &LIGHT, &LIGHT].concat();
        let parts = [(6, 11), (11, 0)].map(|(clear, sealed)| Part { clear, sealed });
        movie.seal = Seal::new(b"key", &[1; 16], parts.to_vec(), data.len());
        assert!(movie.seal.is_some() && movie.is_described(&data));
        // Without a seal all of the picture is clear.
        movie.seal = None;
        assert!(movie.is_described(&data));
    }

    #[test]
    fn a_protected_movie_ends_when_it_goes_on_in_a_form_for_another_decoder() {
        let mut movie = movie(Code::Hevc);
        let mut decoder = Decoder::new(None);
        let mut data = [&HEAD[..], &LIGHT].concat();
        let result = movie.write_protected((0, &mut data), &mut decoder, Instant::now());
        assert!(result.unwrap_err().to_string().contains("Dolby Vision"));

        // The header of a picture that needs 16 others is too much for this decoder.
        let mut movie = Movie::new(3, 0, false);
        movie.expect_pictures(Code::H264, None, &mut decoder);
        movie.protect();
        let mut picture = Message::new(3, Kind::Picture, 0);
        picture.data = vec![
            0, 0, 0, 1, 103, 100, 0, 51, 172, 76, 34, 3, 192, 17, 63, 46, 2,
        ];
        let result = movie.put(&mut picture, &mut decoder, None, Turn::start());
        assert!(result.unwrap_err().to_string().contains("16 reference"));
        assert!(!movie.refused && movie.answer.is_none());
    }

    #[test]
    fn encrypted_bytes_do_not_decide_what_happens_to_a_picture() {
        let mut decoder = Decoder::new(None);
        // After a seek nobody needs this picture, which no other one is made from. In its encrypted
        // part there is something like a header, one for a decoder with 16 pictures.
        let mut data = vec![0, 0, 0, 1, 0x01, 0x9a, 0, 0];
        data.extend([
            0, 0, 0, 1, 103, 100, 0, 51, 172, 76, 34, 3, 192, 17, 63, 46, 2,
        ]);
        let seal = |clear: u32, all: usize| {
            let sealed = all as u32 - clear;
            Seal::new(b"key", &[1; 16], vec![Part { clear, sealed }], all).unwrap()
        };
        let mut movie = Movie::new(3, 1_000_000, false);
        movie.expect_pictures(Code::H264, None, &mut decoder);
        movie.output = Some(Default::default());
        let mut message = Message::new(3, Kind::Picture, 900_000).sealed();
        message.data = data.clone();
        message.data.extend(seal(8, data.len()).to_bytes());
        let result = movie.put(&mut message, &mut decoder, None, Turn::start());
        assert!(result.unwrap());
        // It is over, together with its seal, and nothing of it waits for a key.
        assert!(movie.seal.is_none() && !movie.waits_for_key() && message.data == data);

        // The same for HEVC, with a picture that leans on one from before the seek.
        let mut movie = Movie::new(3, 0, false);
        movie.expect_pictures(Code::Hevc, None, &mut decoder);
        movie.output = Some(Default::default());
        let key = [0, 0, 0, 1, 0x2a, 1, 0xaf, 0];
        assert!(!movie.entry.misses(&key, true));
        let data = [0, 0, 0, 1, 0x10, 1, 0xd0, 0, 0, 0, 1, 0x02, 1, 0];
        let mut message = Message::new(3, Kind::Picture, 0).sealed();
        message.data = data.to_vec();
        message.data.extend(seal(8, data.len()).to_bytes());
        let result = movie.put(&mut message, &mut decoder, None, Turn::start());
        assert!(result.unwrap() && movie.seal.is_none() && !movie.waits_for_key());
    }

    #[test]
    fn a_picture_that_waits_for_its_key_is_the_first_one_already() {
        let mut movie = movie(Code::Hevc);
        assert!(movie.is_first());
        movie.locked.picture = Some(0);
        assert!(!movie.is_first());
        movie.locked = Due::default();
        movie.preroll.note(1, false);
        assert!(!movie.is_first());
    }
}
