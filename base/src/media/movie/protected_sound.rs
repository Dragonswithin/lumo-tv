// SPDX-License-Identifier: GPL-2.0-or-later
//! What is different for a movie whose sound comes encrypted.
//!
//! `feed_sound` writes a frame into the queue of its decoder, with an order for the sealed side of the
//! processor, and `release` in `protected` gives it to the decoder when it is clear. As long as one waits
//! like that, all later ones wait behind it, also clear ones. The clock waits for the sound as it does
//! for the pictures, see `is_locked`.
//!
//! The pictures of such a movie do not have to be protected. They can even be with the player.
//!
//! The decoder of the sound closes more often than that of the pictures: for HDMI, for another form of
//! the sound, and when its queue is full of old packets. `drop_sound` takes the orders back first, and
//! `open_sound` only opens the next one when none of them can be at work any more. What nobody has heard
//! yet waits in `Unheard`, still encrypted, and goes the same way again.
use super::super::sealed::{Sealed, Waiting, What};
use super::super::sound_queue::SoundQueue;
use super::*;

impl Movie {
    /// Bring a piece into the queue of its decoder. No if there is no room for it now.
    pub(super) fn feed_sound(
        &mut self,
        piece: &Piece,
        ticks: u64,
        lead: Option<Lead>,
        decoder: &mut Decoder,
    ) -> Result<bool> {
        let (queue, lead) = self.sound_queue(lead)?;
        if piece.seal.is_none() && !queue.is_waiting() {
            return queue.put(piece, ticks, lead);
        }
        let sealed = decoder.sealed()?;
        let is_written = write(queue, sealed, (piece, ticks, lead), Instant::now())?;
        self.locked = sealed.due();
        Ok(is_written)
    }

    /// The queue of the sound that is open, and `lead` as long as nothing of it has begun.
    pub(super) fn sound_queue(
        &mut self,
        lead: Option<Lead>,
    ) -> Result<(&mut SoundQueue, Option<Lead>)> {
        #[cfg(test)]
        if let Some(queue) = self.output.as_mut().and_then(|out| out.sound.as_mut()) {
            return Ok((queue, lead));
        }
        let audio = self.audio.as_mut().ok_or(ErrorKind::NotConnected)?;
        Ok(audio.queue(lead))
    }

    /// Whether the sound is open and its decoder has nothing to start with, see `SoundQueue::is_shut`.
    pub(super) fn is_sound_shut(&self) -> bool {
        #[cfg(test)]
        if let Some(queue) = self.output.as_ref().and_then(|out| out.sound.as_ref()) {
            return queue.is_shut();
        }
        self.audio.as_ref().is_some_and(Audio::is_shut)
    }

    /// Close the decoder of the sound, if there is one. The sealed side writes no other frame into its
    /// queue.
    pub(super) fn drop_sound(&mut self, decoder: &mut Decoder) {
        decoder.leave_sound();
        #[cfg(test)]
        if let Some(out) = &mut self.output {
            out.sound = None;
        }
        self.audio = None;
        self.locked.sound = None;
    }
}

/// Write a frame with an order for the sealed side, or without one behind others that have one.
fn write(
    queue: &mut SoundQueue,
    sealed: &mut Sealed,
    (piece, ticks, lead): (&Piece, u64, Option<Lead>),
    now: Instant,
) -> Result<bool> {
    if (piece.seal.as_ref()).is_some_and(|seal| !sealed.has_room(seal)) {
        return Ok(false);
    }
    let Some((packet, bytes, seal)) = queue.write(piece, ticks, lead)? else {
        return Ok(false);
    };
    let waiting = Waiting {
        what: What::Sound(packet),
        pts: piece.pts,
        bytes,
    };
    sealed.add(waiting, queue.place()?, seal.as_ref(), now)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::super::super::orders::tests::Other;
    use super::super::super::sealed::tests::{Keeper, sealed};
    use super::super::super::sound_queue::tests::queue;
    use super::super::super::supply::LOW;
    use super::super::super::unheard::tests::{dolby, sealed_dolby};
    use super::super::tests::TestOutput;
    use super::*;
    use crate::memory::Shared;
    use lumo_line::cast::seal::{KeyName, Opened};
    use lumo_line::cast::sound::Code;
    use std::os::unix::net::UnixStream;

    /// A movie with open sound and pictures that anybody can read, and everybody around it.
    struct Trial {
        movie: Movie,
        decoder: Decoder,
        chip: Other,
        keeper: Keeper,
        head: Shared,
        link: Link,
        sender: Link,
    }

    impl Trial {
        fn new() -> Self {
            let (sealed, chip, keeper) = sealed();
            let (a, b) = UnixStream::pair().unwrap();
            let mut trial = Self {
                movie: Movie::new(3, 0, false),
                decoder: Decoder::sealing(sealed),
                chip,
                keeper,
                head: Shared::blank(4),
                link: Link::new(a).unwrap(),
                sender: Link::new(b).unwrap(),
            };
            trial.open();
            trial
        }

        fn open(&mut self) {
            let (queue, head) = queue(Code::DolbyDigital);
            self.head = head;
            let mut output = TestOutput::default();
            output.sound = Some(queue);
            self.movie.output = Some(output);
        }

        fn feed(&mut self, piece: &Piece) -> bool {
            let ticks = 9000 + piece.pts as u64 * 9 / 100;
            let result = (self.movie).feed_sound(piece, ticks, None, &mut self.decoder);
            result.unwrap()
        }

        /// How much its decoder has got after another look of the movie.
        fn written(&mut self) -> u32 {
            let (link, decoder) = (&mut self.link, &mut self.decoder);
            let result = (self.movie).release(link, decoder, Instant::now(), Turn::start());
            result.unwrap();
            self.head.get(2) - self.head.get(0)
        }
    }

    #[test]
    fn encrypted_sound_goes_to_its_decoder_when_it_is_clear() {
        let mut t = Trial::new();
        // Its pictures are none of this, and with the player.
        assert!(!t.movie.is_protected && t.movie.video.is_none());
        assert!(t.movie.is_locked() && !t.movie.waits_for_key());
        assert!(t.feed(&sealed_dolby(0)) && t.feed(&dolby(32_000)));
        assert!(t.movie.is_locked() && t.movie.waits_for_key());
        assert_eq!(t.written(), 0);
        let end = t.keeper.question().unwrap().end;
        let order = t.chip.work(end).unwrap();
        assert!(order.is_real && order.parts[0].sealed == 1792);
        assert_eq!(order.place[2], t.head.get(0));
        assert!(t.chip.work(end).is_none());
        // The clear one behind it comes with it.
        let both = t.written();
        assert!(both > 2 * 1792);
        assert!(!t.movie.is_locked() && !t.movie.waits_for_key());
        t.keeper.answer(Opened::All);
        assert!(t.written() == both && !t.decoder.is_sealing());
        // From here on clear sound needs nobody.
        assert!(t.feed(&dolby(64_000)));
        assert!(t.keeper.question().is_none() && t.head.get(2) - t.head.get(0) > both);
    }

    #[test]
    fn whole_frames_wait_through_wraps_of_both_queues() {
        let mut t = Trial::new();
        let [start, last, _, _] = t.head.read();
        let size = last - start + 1;
        let (mut written, mut previous_end) = (0, 0);
        let (mut orders_wrapped, mut sound_wrapped) = (false, false);
        // 79.2 seconds of synthetic frames, in groups of 352 ms.
        // A clear frame trails each group. No decoder reads the payload.
        for group in 0..225 {
            for i in 0..10 {
                assert!(t.feed(&sealed_dolby((group * 11 + i) * 32_000)));
            }
            assert!(t.feed(&dolby((group * 11 + 10) * 32_000)));
            assert_eq!(t.written(), written);
            let end = t.keeper.question().unwrap().end;
            orders_wrapped |= end < previous_end;
            previous_end = end;
            for i in 0..10 {
                let order = t.chip.work(end).unwrap();
                assert!(order.is_real);
                assert_eq!(order.place, [start, last, start + written]);
                let packet = order.parts[0].clear + order.parts[0].sealed;
                let next = (written + packet * if i == 9 { 2 } else { 1 }) % size;
                sound_wrapped |= next < written;
                assert_eq!(t.written(), next);
                written = next;
                t.head.set(3, start + written);
            }
            assert!(t.chip.work(end).is_none());
            t.keeper.answer(Opened::All);
            assert_eq!(t.written(), written);
            assert!(!t.decoder.is_sealing() && !t.movie.is_locked());
        }
        assert!(orders_wrapped && sound_wrapped);
    }

    #[test]
    fn a_late_audio_reply_cannot_reach_the_next_movie_without_chip_video() {
        let mut t = Trial::new();
        assert!(t.feed(&sealed_dolby(0)));
        assert_eq!(t.written(), 0);
        assert!(t.keeper.question().is_some());
        assert!(t.movie.video.is_none());
        t.movie.leave(&mut t.decoder);

        // The last request of an audio-only title can fail after Stop.
        t.keeper
            .answer(Opened::Expired(KeyName::new(b"previous").unwrap()));
        t.movie = Movie::new(4, 0, false);
        assert!(t.decoder.is_sound_free());
        t.open();
        assert!(t.feed(&dolby(0)));
        assert!(t.written() > 1792);
        assert!(t.sender.take().unwrap().is_none());
        assert!(!t.decoder.is_sealing());
    }

    #[test]
    fn a_late_key_for_the_sound_stops_the_clock_before_it_is_due() {
        let mut t = Trial::new();
        t.feed(&dolby(0));
        assert!(!t.movie.is_locked());
        t.feed(&sealed_dolby(300_000));
        // The decoder has something, so the movie can go on up to there.
        assert!(t.movie.waits_for_key() && !t.movie.is_locked());
        t.movie.position = 300_000 - LOW + 1;
        assert!(t.movie.is_locked());
        // Its sender hears about the key, although no picture has one.
        t.written();
        let name = KeyName::new(b"key").unwrap();
        t.keeper.answer(Opened::Expired(name));
        t.written();
        let message = t.sender.take().unwrap().unwrap();
        assert_eq!(message, Message::of_key(3, name));
    }

    #[test]
    fn closed_sound_leaves_no_order_and_its_frames_go_the_whole_way_again() {
        let mut t = Trial::new();
        t.feed(&sealed_dolby(0));
        t.written();
        let end = t.keeper.question().unwrap().end;
        t.movie.drop_sound(&mut t.decoder);
        assert!(!t.movie.is_locked() && !t.movie.waits_for_key());
        assert!(!t.chip.work(end).unwrap().is_real);
        t.keeper.answer(Opened::All);
        assert!(t.decoder.is_sound_free());
        t.open();
        assert!(t.feed(&sealed_dolby(0)) && t.written() == 0);
        let end = t.keeper.question().unwrap().end;
        assert!(t.chip.work(end).unwrap().is_real && t.written() > 1792);
    }
}
