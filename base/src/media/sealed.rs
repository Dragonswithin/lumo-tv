// SPDX-License-Identifier: GPL-2.0-or-later
//! The pictures and the sound of a protected movie that are written, and that no decoder knows about.
//!
//! `pictures` and `ring` have put them into the queues of the two decoders, still encrypted, and an
//! order for each of them is in the ring of `orders`. The sealed side of the processor decrypts them
//! there. A piece leaves this line only when the sealed side is behind its order, and never before the
//! one in front of it. So no decoder gets an encrypted byte, which it would take for a part of the
//! movie. The first seconds of such a movie can be clear. Those pieces need no order, only their turn.
//! There is one ring for both decoders, because the sealed side has only been seen with one.
//!
//! The sealed side works when it is asked, and a program of its own does that for us, because such a
//! call can take long or never come back. The chips thread does not wait for the answer. There is
//! one question at a time, for everything that is there by then.
//!
//! A refusal is not the end. A key can expire in the middle of a movie, and the receiver gets
//! another one for it. So the same question comes again after a while. If nothing goes on for
//! `LIMIT`, the movie is over. It is over at once if that program ends, which had the keys.
//!
//! The sound can close long before the movie does, for example when somebody chooses HDMI. Then
//! `leave_sound` takes its pieces out of the line, and `is_sound_free` says when another one may open.
//!
//! The decoder queue belongs to this movie until the last question has an answer. If an answer
//! is lost, wait until the chip finishes that batch or until the helper's socket hangs up. The
//! helper calls the driver synchronously. It can close this socket between calls, and its threads
//! share the descriptor table until exit. An empty message or a deadline proves neither condition.
use super::orders::Orders;
use super::pictures::Place;
use super::ring::Packet;
use crate::note;
use lumo_line::cast::seal::{KeyName, Open, Opened, Opener, Seal};
use lumo_line::wait;
use std::collections::VecDeque;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsFd, AsRawFd};
use std::time::{Duration, Instant};

/// How long to wait after a refusal. The question keeps the receiver from the keys while it lasts, so
/// one after the other could keep out the new key that all of them wait for. The movie has a third of
/// a second and more ahead, so nobody notices one such wait.
const PAUSE: Duration = Duration::from_millis(50);
/// How long the first picture may wait. The receiver has to ask a service for a new key and gets it
/// after a second or two, or much later over a bad line. After this, somebody in front of the TV would
/// rather read what is wrong than look at a picture that stands still.
const LIMIT: Duration = Duration::from_secs(10);

/// One piece that waits.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Waiting {
    pub what: What,
    /// Its time in the movie, and its bytes.
    pub pts: i64,
    pub bytes: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum What {
    /// With its time for the decoder.
    Picture { place: Place, ticks: u64 },
    /// It has its time in it.
    Sound(Packet),
    /// Nobody wants it any more, but its order still has to take its turn.
    Nothing,
}

impl What {
    /// Where it begins, as our processor counts.
    fn start(&self) -> u32 {
        match self {
            Self::Picture { place, .. } => place.start(),
            Self::Sound(packet) => packet.start,
            Self::Nothing => 0,
        }
    }
}

/// The time of the piece that is due first among those that wait, for each decoder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Due {
    pub picture: Option<i64>,
    pub sound: Option<i64>,
}

impl Due {
    pub fn first(self) -> Option<i64> {
        self.picture.into_iter().chain(self.sound).min()
    }
}

pub(super) struct Sealed {
    orders: Orders,
    /// The way to the program that has the keys.
    opener: Option<Opener>,
    /// A bad reply ends the movie. Keep the old socket only to observe its final hangup.
    failed: Option<Opener>,
    /// In the order of the movie, each with the length of its order. That is 0 for a clear picture.
    waiting: VecDeque<(u32, Waiting)>,
    /// Where the order of the first one begins, and since when that one is the first.
    first: u32,
    since: Instant,
    /// Where the sealed side was before the last question.
    before: u32,
    /// No other one before this time.
    again: Option<Instant>,
    /// What the last answers said, as long as nothing goes on.
    refused: Option<Opened>,
    /// The question is about pictures that nobody wants any more.
    is_stale: bool,
    /// The end sent in the last unanswered question. Later pictures may have joined the ring.
    /// Keep this even if the connection fails. A new connection cannot answer an old question.
    requested: Option<u32>,
    /// That question was also about sound whose decoder has closed since.
    has_old_sound: bool,
    /// An answer about it that nobody has heard yet.
    untold: Option<KeyName>,
}

impl Sealed {
    pub fn new(orders: Orders) -> Self {
        Self {
            first: orders.end(),
            before: orders.end(),
            orders,
            opener: None,
            failed: None,
            waiting: VecDeque::new(),
            since: Instant::now(),
            again: None,
            refused: None,
            is_stale: false,
            requested: None,
            has_old_sound: false,
            untold: None,
        }
    }

    /// Another run of the receiver has its own program for the keys. The one before may still have to
    /// answer. Then this one has to wait, see `come_to_rest`.
    pub fn connect(&mut self, opener: &mut Option<Opener>) {
        if self.requested.is_none() && opener.is_some() {
            self.opener = opener.take();
        }
    }

    /// Whether there is room for the order of a piece with this seal.
    pub fn has_room(&self, seal: &Seal) -> bool {
        self.orders.has_room(self.first, seal.parts().len())
    }

    /// Another piece is between these two addresses of its queue. Without a seal it is clear. The
    /// sealed side writes wherever the order says, so the seal has to be exactly as long as the
    /// piece. A picture can have some zeros more, up to a whole word.
    pub fn add(
        &mut self,
        piece: Waiting,
        queue: [u32; 2],
        seal: Option<&Seal>,
        now: Instant,
    ) -> Result<()> {
        if self.is_stale {
            return Err(Error::other("the sealed side is still at the movie before"));
        }
        if let Some(seal) = seal {
            let parts = seal.parts().iter();
            let bytes: u64 = parts
                .map(|part| u64::from(part.clear) + u64::from(part.sealed))
                .sum();
            if bytes.next_multiple_of(4) != piece.bytes as u64 {
                let what = "the seal of another piece";
                return Err(Error::new(ErrorKind::InvalidData, what));
            }
            if self.opener.is_none() {
                return Err(Error::new(ErrorKind::NotConnected, "nobody has the keys"));
            }
        }
        // What nobody wants any more says nothing about how long this one waits.
        if self.due().first().is_none() {
            self.since = now;
        }
        let place = piece.what.start();
        let length = seal.map_or(0, |seal| self.orders.add(seal, queue, place));
        self.waiting.push_back((length, piece));
        Ok(())
    }

    /// Hear what became of the last question, and ask again if there is something to do. The answer is
    /// the name of a key whose time is over, once until the movie goes on.
    pub fn look(&mut self, now: Instant) -> Result<Option<KeyName>> {
        let expired = self.hear(now)?.or(self.untold.take());
        let is_too_early = self.again.is_some_and(|again| now < again);
        let [read, end] = [self.orders.read(), self.orders.end()];
        if read != end
            && !is_too_early
            && let Some(opener) = self.opener.as_mut().filter(|it| !it.is_asking())
        {
            self.before = read;
            let list = self.orders.address();
            opener.ask(Open { list, end })?;
            self.requested = Some(end);
        }
        Ok(expired)
    }

    fn hear(&mut self, now: Instant) -> Result<Option<KeyName>> {
        let Some(opener) = self.opener.as_mut().filter(|it| it.is_asking()) else {
            return Ok(None);
        };
        let answer = opener.answer();
        let answer = match answer {
            Ok(Some(answer)) => answer,
            Ok(None) => return Ok(None),
            Err(_) => {
                self.failed = self.opener.take();
                self.is_stale = true;
                return Err(Error::other("nobody has the keys any more"));
            }
        };
        self.requested = None;
        self.has_old_sound = false;
        if self.is_stale {
            // It says nothing about the next movie.
            self.is_stale = false;
            self.rest();
            return Ok(None);
        }
        // An answer after which nothing has moved is as good as a refusal.
        if answer == Opened::All && self.orders.read() != self.before {
            if self.refused.take().is_some() {
                note!("media: the sealed side goes on");
            }
            self.again = None;
            return Ok(None);
        }
        self.again = Some(now + PAUSE);
        // It can repeat this twenty times per second.
        if self.refused.replace(answer).is_some() {
            return Ok(None);
        }
        note!("media: the sealed side stops: {answer:?}");
        Ok(match answer {
            Opened::Expired(name) => Some(name),
            Opened::All | Opened::Failed(_) => None,
        })
    }

    /// The next piece for its decoder, if it is clear by now.
    pub fn take(&mut self, now: Instant) -> Result<Option<Waiting>> {
        loop {
            match self.next(now)? {
                Some(piece) if piece.what == What::Nothing => {}
                piece => return Ok(piece),
            }
        }
    }

    fn next(&mut self, now: Instant) -> Result<Option<Waiting>> {
        let Some((length, _)) = self.waiting.front() else {
            return Ok(None);
        };
        let all = self.waiting.iter().map(|(length, _)| length).sum();
        if self.orders.done(self.first, all)? < *length {
            if now.saturating_duration_since(self.since) >= LIMIT {
                let what = "the sealed side does not decrypt the movie";
                return Err(Error::new(ErrorKind::TimedOut, what));
            }
            return Ok(None);
        }
        self.first = self.orders.after(self.first, *length);
        self.since = now;
        Ok(self.waiting.pop_front().map(|(_, piece)| piece))
    }

    /// What is due first among those that wait.
    pub fn due(&self) -> Due {
        let mut due = Due::default();
        for (_, piece) in &self.waiting {
            let first = match piece.what {
                What::Picture { .. } => &mut due.picture,
                What::Sound(_) => &mut due.sound,
                What::Nothing => continue,
            };
            *first = Some(first.map_or(piece.pts, |pts| pts.min(piece.pts)));
        }
        due
    }

    /// Whether anything waits or an answer is still to come.
    pub fn is_busy(&self) -> bool {
        !self.waiting.is_empty() || self.requested.is_some()
    }

    /// The decoder of the sound closes. The pictures stay in the line. If the sealed side is at work,
    /// it can still finish the piece that it has begun.
    pub fn leave_sound(&mut self) {
        let mut place = self.first;
        for (length, piece) in &mut self.waiting {
            if matches!(piece.what, What::Sound(_)) {
                if *length != 0 {
                    self.orders.cancel(place);
                    self.has_old_sound |= self.requested.is_some();
                }
                piece.what = What::Nothing;
            }
            place = self.orders.after(place, *length);
        }
    }

    /// Whether no picture of an earlier movie waits or can still be written after so much time at most.
    /// The sound of the next movie can be here before its pictures, and stays.
    pub fn are_pictures_free(&mut self, time: Duration) -> bool {
        !self.is_stale && self.due().picture.is_none() || self.come_to_rest(time)
    }

    /// Whether nothing can write into the queue of the sound any more after so much time at most. Until
    /// then no other sound may open.
    pub fn is_sound_free(&mut self, time: Duration) -> bool {
        if self.is_stale {
            return self.come_to_rest(time);
        }
        let end = Instant::now() + time;
        while self.has_old_sound {
            // An error ends the movie with its next piece.
            let expired = self.hear(Instant::now()).unwrap_or_default();
            self.untold = expired.or(self.untold);
            let left = end.saturating_duration_since(Instant::now());
            match &self.opener {
                Some(opener) if self.has_old_sound && !left.is_zero() => {
                    let _ = wait(&[opener.as_fd()], left);
                }
                _ => break,
            }
        }
        !self.has_old_sound
    }

    /// Nobody wants what waits any more. The answer is whether the sealed side is at rest after so much
    /// time at most. If not, it can still write into the queue.
    pub fn come_to_rest(&mut self, time: Duration) -> bool {
        let end = Instant::now() + time;
        loop {
            self.forget();
            let now = Instant::now();
            let left = end.saturating_duration_since(now);
            if !self.is_stale || left.is_zero() {
                return !self.is_stale;
            }
            if let Some(opener) = &self.opener {
                // Whatever the answer is, and also if there is none any more.
                let _ = wait(&[opener.as_fd()], left);
            } else {
                // A failed socket can stay readable. Check it and the ring on the next open.
                return false;
            }
        }
    }

    /// If the sealed side is at work, it can still finish the picture that it has begun. The orders
    /// behind that one only take their turn. No old order stays a real one, whether or not it is at work.
    fn forget(&mut self) {
        let now = Instant::now();
        let _ = self.hear(now);
        if let (Some(failed), Some(end)) = (&self.failed, self.requested)
            && (self.orders.reached(end) || hung_up(failed))
        {
            self.requested = None;
            self.failed = None;
        }
        self.untold = None;
        let is_at_work = self.requested.is_some();
        let mut place = self.first;
        for (length, _) in self.waiting.drain(..) {
            if length != 0 {
                self.orders.cancel(place);
            }
            place = self.orders.after(place, length);
        }
        self.is_stale = is_at_work;
        if !is_at_work {
            self.has_old_sound = false;
            self.rest();
        }
    }

    /// The ring is empty and begins at its start.
    fn rest(&mut self) {
        self.orders.clear();
        self.first = self.orders.end();
        (self.again, self.refused) = (None, None);
    }
}

/// A zero-length record and a peer that has only stopped sending also make recv return zero.
/// The helper never calls shutdown. It drops the socket after the call or on process exit.
fn hung_up(opener: &Opener) -> bool {
    let mut socket = libc::pollfd {
        fd: opener.as_fd().as_raw_fd(),
        events: 0,
        revents: 0,
    };
    // SAFETY: the one descriptor stays borrowed and the result fits in this pollfd.
    let count = unsafe { libc::poll(&mut socket, 1, 0) };
    count == 1 && socket.revents & libc::POLLHUP != 0
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::orders::tests::{Other, orders};
    use super::*;
    use lumo_line::cast::seal::Part;
    use std::os::unix::net::UnixDatagram;

    /// The program that has the keys.
    pub(in crate::media) struct Keeper(UnixDatagram);

    impl Keeper {
        fn connect(sealed: &mut Sealed) -> Self {
            let (opener, other) = Opener::pair().unwrap();
            sealed.connect(&mut Some(opener));
            Self::new(other)
        }

        fn new(end: std::os::fd::OwnedFd) -> Self {
            let end = UnixDatagram::from(end);
            end.set_nonblocking(true).unwrap();
            Self(end)
        }

        /// The question that is there now: the address of the ring, and up to where to go in it.
        pub fn question(&self) -> Option<Open> {
            let mut bytes = [0; Open::BYTES];
            let length = self.0.recv(&mut bytes).ok()?;
            Some(Open::read(&bytes[..length]).unwrap())
        }

        pub fn answer(&self, answer: Opened) {
            self.0.send(&answer.to_bytes()).unwrap();
        }
    }

    pub(in crate::media) fn sealed() -> (Sealed, Other, Keeper) {
        let (orders, other) = orders();
        let mut sealed = Sealed::new(orders);
        let keeper = Keeper::connect(&mut sealed);
        (sealed, other, keeper)
    }

    fn picture(pts: i64) -> Waiting {
        Waiting {
            what: What::Picture {
                place: Place::default(),
                ticks: 0,
            },
            pts,
            bytes: 16,
        }
    }

    const QUEUE: [u32; 2] = [0, 4095];

    fn seal(clear: u32, sealed: u32) -> Seal {
        let parts = vec![Part { clear, sealed }];
        Seal::new(&[1; 16], &[2; 16], parts, (clear + sealed) as usize).unwrap()
    }

    fn add(sealed: &mut Sealed, pts: i64, is_clear: bool, now: Instant) {
        let seal = (!is_clear).then(|| seal(0, 16));
        let result = sealed.add(picture(pts), QUEUE, seal.as_ref(), now);
        result.unwrap();
    }

    fn sound(pts: i64) -> Waiting {
        let mut ring = super::super::ring::tests::sound().0;
        let packet = ring.write(&[0; 16]).unwrap().unwrap();
        Waiting {
            what: What::Sound(packet),
            pts,
            bytes: 16,
        }
    }

    #[test]
    fn finished_orders_belong_to_their_pieces_until_taken() {
        let (mut sealed, other, keeper) = sealed();
        let now = Instant::now();
        let part = Part {
            clear: 0,
            sealed: 1,
        };
        let seal = Seal::new(b"a", &[2; 16], vec![part; 512], 512).unwrap();
        let mut count = 0;
        // A batch can finish between adding pieces and releasing them.
        while sealed.has_room(&seal) {
            let mut piece = picture(count);
            piece.bytes = 512;
            sealed.add(piece, QUEUE, Some(&seal), now).unwrap();
            count += 1;
        }
        assert!(count > 1);
        sealed.look(now).unwrap();
        let end = keeper.question().unwrap().end;
        assert!(other.work(end).unwrap().is_real);
        // No room to wrap over the first entry while leave_sound or
        // forget can still cancel it at the original address.
        assert!(!sealed.has_room(&seal));
        assert_eq!(sealed.take(now).unwrap().unwrap().pts, 0);
        assert!(sealed.has_room(&seal));
    }

    #[test]
    fn the_sound_closes_and_the_pictures_keep_their_turn() {
        let (mut sealed, other, keeper) = sealed();
        let now = Instant::now();
        let seal = seal(0, 16);
        let mut add = |piece, seal| sealed.add(piece, QUEUE, seal, now).unwrap();
        add(sound(10), Some(&seal));
        add(picture(20), Some(&seal));
        add(sound(30), Some(&seal));
        add(sound(40), None);
        add(picture(50), None);
        let due = |sealed: &Sealed| (sealed.due().picture, sealed.due().sound);
        assert_eq!(due(&sealed), (Some(20), Some(10)));
        sealed.look(now).unwrap();
        let end = keeper.question().unwrap().end;
        sealed.leave_sound();
        assert_eq!(due(&sealed), (Some(20), None));
        // It can have begun with the first one, so nobody may use that queue again yet.
        assert!(!sealed.is_sound_free(Duration::ZERO));
        let orders: Vec<_> = std::iter::from_fn(|| other.work(end)).collect();
        let is_real: Vec<_> = orders.iter().map(|order| order.is_real).collect();
        assert_eq!(is_real, [false, true, false]);
        assert_eq!(take(&mut sealed, now), [20, 50]);
        assert!(!sealed.is_sound_free(Duration::from_millis(1)));
        keeper.answer(Opened::All);
        assert!(sealed.is_sound_free(Duration::ZERO) && !sealed.is_busy());
        // Without a question on its way, the next one can open at once.
        sealed.add(sound(60), QUEUE, Some(&seal), now).unwrap();
        sealed.leave_sound();
        assert!(sealed.is_sound_free(Duration::ZERO));
    }

    #[test]
    fn a_bad_answer_to_old_sound_keeps_both_queues_until_hangup() {
        let (mut sealed, _other, keeper) = sealed();
        let now = Instant::now();
        sealed
            .add(sound(0), QUEUE, Some(&seal(0, 16)), now)
            .unwrap();
        sealed.look(now).unwrap();
        keeper.question().unwrap();
        sealed.leave_sound();
        keeper.0.send(&[1]).unwrap();
        assert!(!sealed.is_sound_free(Duration::ZERO));
        assert!(!sealed.are_pictures_free(Duration::ZERO));
        assert!(!sealed.is_sound_free(Duration::ZERO));
        drop(keeper);
        assert!(sealed.is_sound_free(Duration::ZERO));
        assert!(sealed.are_pictures_free(Duration::ZERO));
        assert!(!sealed.is_busy());
    }

    #[test]
    fn an_old_key_is_still_told_after_the_sound_has_closed() {
        let (mut sealed, _other, keeper) = sealed();
        let now = Instant::now();
        let seal = seal(0, 16);
        sealed.add(sound(0), QUEUE, Some(&seal), now).unwrap();
        sealed.look(now).unwrap();
        let name = KeyName::new(b"a key").unwrap();
        keeper.answer(Opened::Expired(name));
        sealed.leave_sound();
        assert!(sealed.is_sound_free(Duration::ZERO));
        assert_eq!(sealed.look(now).unwrap(), Some(name));
        assert_eq!(sealed.look(now).unwrap(), None);
        // If the movie is over, the next one has nothing to do with that key.
        sealed.add(sound(0), QUEUE, Some(&seal), now).unwrap();
        let later = now + PAUSE;
        sealed.look(later).unwrap();
        keeper.answer(Opened::Expired(KeyName::new(b"another").unwrap()));
        sealed.leave_sound();
        assert!(sealed.is_sound_free(Duration::ZERO) && sealed.come_to_rest(Duration::ZERO));
        assert_eq!(sealed.look(later).unwrap(), None);
    }

    #[test]
    fn pictures_can_open_while_the_sound_of_their_movie_waits_already() {
        let (mut sealed, other, _keeper) = sealed();
        let now = Instant::now();
        let seal = seal(0, 16);
        sealed.add(sound(0), QUEUE, Some(&seal), now).unwrap();
        assert!(sealed.are_pictures_free(Duration::ZERO));
        assert_eq!(sealed.due().sound, Some(0));
        sealed.add(picture(0), QUEUE, Some(&seal), now).unwrap();
        // This one would be of a movie before.
        assert!(sealed.are_pictures_free(Duration::ZERO));
        assert!(!sealed.is_busy() && other.work(sealed.orders.end()).is_none());
    }

    #[test]
    fn what_nobody_wants_any_more_takes_no_time_from_the_next_sound() {
        let (mut sealed, _other, _keeper) = sealed();
        let now = Instant::now();
        let seal = seal(0, 16);
        sealed.add(sound(0), QUEUE, Some(&seal), now).unwrap();
        sealed.leave_sound();
        let later = now + 2 * LIMIT;
        sealed.add(sound(5), QUEUE, Some(&seal), later).unwrap();
        assert!(take(&mut sealed, later).is_empty());
        let error = sealed.take(later + LIMIT).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TimedOut);
    }

    /// The times of all pieces that may go to their decoder now.
    fn take(sealed: &mut Sealed, now: Instant) -> Vec<i64> {
        std::iter::from_fn(|| sealed.take(now).unwrap().map(|picture| picture.pts)).collect()
    }

    #[test]
    fn only_the_seal_of_a_picture_itself_makes_an_order() {
        let (mut sealed, other, _keeper) = sealed();
        let now = Instant::now();
        let mut fits = |clear, encrypted| {
            let seal = seal(clear, encrypted);
            sealed.add(picture(0), QUEUE, Some(&seal), now).is_ok()
        };
        // The last word of the picture can have up to three zeros.
        assert!(fits(3, 10) && fits(16, 0) && fits(0, 16));
        assert!(!fits(3, 9) && !fits(16, 1) && !fits(1, 0));
        let end = sealed.orders.end();
        assert_eq!(std::iter::from_fn(|| other.work(end)).count(), 3);
    }

    #[test]
    fn a_picture_leaves_only_when_it_is_decrypted_and_a_clear_one_in_its_turn() {
        let (mut sealed, other, keeper) = sealed();
        let now = Instant::now();
        // The clear start of a movie needs nobody.
        for pts in [0, 40] {
            add(&mut sealed, pts, true, now);
        }
        sealed.look(now).unwrap();
        assert!(keeper.question().is_none());
        assert_eq!(take(&mut sealed, now), [0, 40]);
        for (pts, is_clear) in [(120, false), (80, true), (160, false), (200, true)] {
            add(&mut sealed, pts, is_clear, now);
        }
        assert!(take(&mut sealed, now).is_empty() && sealed.due().first() == Some(80));
        sealed.look(now).unwrap();
        let end = keeper.question().unwrap().end;
        // The sealed side does one after the other, and each counts at once.
        assert!(other.work(end).unwrap().is_real);
        assert_eq!(take(&mut sealed, now), [120, 80]);
        assert!(other.work(end).unwrap().is_real && other.work(end).is_none());
        assert_eq!(take(&mut sealed, now), [160, 200]);
        assert_eq!(sealed.due().first(), None);
    }

    #[test]
    fn one_question_at_a_time_and_a_refused_one_comes_again_after_a_pause() {
        let (mut sealed, other, keeper) = sealed();
        let now = Instant::now();
        add(&mut sealed, 0, false, now);
        sealed.look(now).unwrap();
        let first = keeper.question().unwrap();
        assert_eq!(first.list, sealed.orders.address());
        add(&mut sealed, 40, false, now);
        sealed.look(now + LIMIT).unwrap();
        assert!(keeper.question().is_none());
        other.work(first.end).unwrap();
        keeper.answer(Opened::All);
        // The next one follows at once and has the later picture in it.
        sealed.look(now).unwrap();
        let second = keeper.question().unwrap();
        assert!(second.list == first.list && second.end != first.end);
        for answer in [Opened::Failed(13), Opened::All] {
            // Nothing has happened, whatever the answer says.
            keeper.answer(answer);
            for early in [Duration::ZERO, PAUSE / 2] {
                sealed.look(now + early).unwrap();
                assert!(keeper.question().is_none());
            }
            sealed.look(now + PAUSE).unwrap();
            assert_eq!(keeper.question(), Some(second));
        }
        other.work(second.end).unwrap();
        keeper.answer(Opened::All);
        sealed.look(now).unwrap();
        assert_eq!(take(&mut sealed, now), [0, 40]);
        sealed.look(now + LIMIT).unwrap();
        assert!(keeper.question().is_none());
    }

    #[test]
    fn a_movie_ends_when_nothing_is_decrypted_for_too_long() {
        let (mut sealed, other, keeper) = sealed();
        let start = Instant::now();
        for pts in [0, 40] {
            add(&mut sealed, pts, false, start);
        }
        sealed.look(start).unwrap();
        let late = start + LIMIT - Duration::from_millis(1);
        assert!(take(&mut sealed, late).is_empty());
        other.work(keeper.question().unwrap().end).unwrap();
        assert_eq!(take(&mut sealed, late), [0]);
        // The next one has its own time.
        assert!(take(&mut sealed, start + LIMIT).is_empty());
        assert!(sealed.take(late + LIMIT).is_err());
    }

    #[test]
    fn a_key_whose_time_is_over_is_told_once_until_the_movie_goes_on() {
        let (mut sealed, other, keeper) = sealed();
        let name = seal(0, 16).name();
        let mut now = Instant::now();
        for pts in [0, 40] {
            add(&mut sealed, pts, false, now);
            assert_eq!(sealed.look(now).unwrap(), None);
            for told in [Some(name), None, None] {
                keeper.question().unwrap();
                keeper.answer(Opened::Expired(name));
                assert_eq!(sealed.look(now).unwrap(), told);
                now += PAUSE;
                assert_eq!(sealed.look(now).unwrap(), None);
            }
            other.work(keeper.question().unwrap().end).unwrap();
            keeper.answer(Opened::All);
            assert_eq!(sealed.look(now).unwrap(), None);
            assert_eq!(take(&mut sealed, now), [pts]);
        }
    }

    #[test]
    fn without_the_program_that_has_the_keys_the_movie_ends_at_once() {
        let (orders, other) = orders();
        let mut sealed = Sealed::new(orders);
        let now = Instant::now();
        // The clear start of a movie does not need it.
        add(&mut sealed, 0, true, now);
        let seal = seal(0, 16);
        let result = sealed.add(picture(40), QUEUE, Some(&seal), now);
        assert_eq!(result.unwrap_err().kind(), ErrorKind::NotConnected);
        let keeper = Keeper::connect(&mut sealed);
        add(&mut sealed, 40, false, now);
        sealed.look(now).unwrap();
        let end = keeper.question().unwrap().end;
        drop(keeper);
        assert!(sealed.look(now).is_err());
        // The movie is over, and nothing is left at work for the next one.
        assert!(sealed.add(picture(80), QUEUE, None, now).is_err());
        assert!(sealed.come_to_rest(Duration::ZERO));
        // Whoever looked at the old order would find nothing to do. This moves on in the ring.
        assert!(!other.work(end).unwrap().is_real);
        assert!(sealed.come_to_rest(Duration::ZERO));
        // Another run of the receiver brings another one.
        let keeper = Keeper::connect(&mut sealed);
        add(&mut sealed, 80, false, now);
        sealed.look(now).unwrap();
        assert!(keeper.question().is_some());
    }

    #[test]
    fn losing_a_reply_requires_completion_of_the_submitted_batch() {
        let (mut sealed, other, keeper) = sealed();
        let now = Instant::now();
        for pts in [0, 40] {
            add(&mut sealed, pts, false, now);
        }
        sealed.look(now).unwrap();
        let end = keeper.question().unwrap().end;
        // A later order was never sent to the chip.
        add(&mut sealed, 80, false, now);
        assert_ne!(end, sealed.orders.end());
        // Nobody can read this answer, and the program goes on.
        keeper.0.send(&[1]).unwrap();
        assert!(sealed.look(now).is_err());
        // Neither time nor a new connection is evidence that the chip stopped writing.
        assert!(!sealed.come_to_rest(Duration::from_millis(400)));
        let (opener, _later) = Opener::pair().unwrap();
        let mut opener = Some(opener);
        sealed.connect(&mut opener);
        assert!(opener.is_some());
        assert!(!other.work(end).unwrap().is_real);
        assert!(!sealed.come_to_rest(Duration::ZERO));
        assert!(!other.work(end).unwrap().is_real);
        assert!(sealed.come_to_rest(Duration::ZERO));
        sealed.connect(&mut opener);
        assert!(opener.is_none());
    }

    #[test]
    fn a_program_that_ends_before_it_has_read_the_question_leaves_the_decoder_free() {
        for is_read in [false, true] {
            let (mut sealed, _other, keeper) = sealed();
            let now = Instant::now();
            add(&mut sealed, 0, false, now);
            sealed.look(now).unwrap();
            if is_read {
                keeper.question().unwrap();
            }
            // The chip never begins with this order, or has refused it.
            drop(keeper);
            assert!(sealed.come_to_rest(Duration::ZERO));
            let keeper = Keeper::connect(&mut sealed);
            add(&mut sealed, 40, false, now);
            sealed.look(now).unwrap();
            assert!(keeper.question().is_some());
        }
    }

    #[test]
    fn a_bad_packet_is_not_a_hangup_and_does_not_hide_a_later_one() {
        for bad in [&[][..], &[1][..]] {
            let (mut sealed, _other, keeper) = sealed();
            let now = Instant::now();
            add(&mut sealed, 0, false, now);
            sealed.look(now).unwrap();
            keeper.question().unwrap();
            let last = keeper.0.try_clone().unwrap();
            keeper.0.send(bad).unwrap();
            assert!(sealed.look(now).is_err());
            assert!(!sealed.come_to_rest(Duration::ZERO));
            drop(keeper);
            assert!(!sealed.come_to_rest(Duration::ZERO));
            drop(last);
            assert!(sealed.come_to_rest(Duration::ZERO));
        }
    }

    #[test]
    fn a_half_closed_connection_cannot_give_the_decoder_back() {
        let (mut sealed, other, keeper) = sealed();
        let now = Instant::now();
        add(&mut sealed, 0, false, now);
        sealed.look(now).unwrap();
        let end = keeper.question().unwrap().end;
        keeper.0.shutdown(std::net::Shutdown::Write).unwrap();
        assert!(!sealed.come_to_rest(Duration::ZERO));
        assert!(!other.work(end).unwrap().is_real);
        assert!(sealed.come_to_rest(Duration::ZERO));
    }

    #[test]
    fn a_seek_waits_for_the_sealed_side_and_nothing_old_is_decrypted_after_it() {
        let (mut sealed, other, keeper) = sealed();
        let now = Instant::now();
        let start = sealed.first;
        for pts in [0, 40, 80] {
            add(&mut sealed, pts, false, now);
        }
        // Nobody is at work yet.
        assert!(sealed.come_to_rest(Duration::ZERO));
        assert_eq!((sealed.first, sealed.due().first()), (start, None));
        for pts in [0, 40, 80] {
            add(&mut sealed, pts, false, now);
        }
        sealed.look(now).unwrap();
        let end = keeper.question().unwrap().end;
        assert!(other.work(end).unwrap().is_real);
        for _ in 0..2 {
            assert!(!sealed.come_to_rest(Duration::ZERO));
        }
        // The next movie has to wait, and the rest of the last one only takes its turn.
        assert!(sealed.add(picture(0), QUEUE, None, now).is_err());
        assert!(!other.work(end).unwrap().is_real && !other.work(end).unwrap().is_real);
        // What the answer says about the last movie does not count for the next one.
        keeper.answer(Opened::Expired(seal(0, 16).name()));
        assert!(sealed.come_to_rest(Duration::ZERO) && sealed.first == start);
        add(&mut sealed, 500, false, now);
        assert_eq!(sealed.look(now).unwrap(), None);
        assert!(other.work(keeper.question().unwrap().end).unwrap().is_real);
        assert_eq!(take(&mut sealed, now), [500]);
    }

    #[test]
    fn the_next_movie_begins_when_the_sealed_side_has_answered() {
        let (mut sealed, _other, keeper) = sealed();
        let now = Instant::now();
        add(&mut sealed, 0, false, now);
        sealed.look(now).unwrap();
        // The program of another run has to wait as well.
        let (opener, later) = Opener::pair().unwrap();
        let (mut opener, later) = (Some(opener), Keeper::new(later));
        sealed.connect(&mut opener);
        assert!(opener.is_some() && !sealed.come_to_rest(Duration::from_millis(1)));
        let answer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            keeper.answer(Opened::All);
            keeper
        });
        assert!(sealed.come_to_rest(LIMIT) && now.elapsed() < LIMIT);
        sealed.connect(&mut opener);
        assert!(opener.is_none());
        drop(answer.join().unwrap());
        add(&mut sealed, 0, false, now);
        sealed.look(now).unwrap();
        assert!(later.question().is_some());
    }
}
