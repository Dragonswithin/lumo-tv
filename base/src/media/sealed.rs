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
//! PlayReady's program takes one order per question, see `orders`. If only one went out each time that
//! the thread comes by, they could be too few for a movie with many pictures. So `look` stays for `TURN`
//! with those answers that come at once.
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
use lumo_line::cast::seal::{KeyName, Open, OpenNamed, Opened, Opener, Seal};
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
/// How long one look may take for orders that have a question each. The thread comes by every 10 ms
/// while a movie plays, and this leaves it half of that for its other work.
const TURN: Duration = Duration::from_millis(5);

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
        if self.requested.is_none()
            && let Some(opener) = opener.take()
        {
            self.orders.serve(opener.keys());
            self.opener = Some(opener);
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
        let mut expired = self.hear(now)?.or(self.untold.take());
        self.ask(now)?;
        let end = Instant::now() + TURN;
        while self.orders.go_one_by_one() && self.is_answered(end) {
            expired = self.hear(now)?.or(expired);
            self.ask(now)?;
        }
        Ok(expired)
    }

    /// Ask for what is there, unless an answer is still to come.
    fn ask(&mut self, now: Instant) -> Result<()> {
        let is_too_early = self.again.is_some_and(|again| now < again);
        let opener = self.opener.as_mut().filter(|it| !it.is_asking());
        if let Some(opener) = opener.filter(|_| !is_too_early)
            && let Some(batch) = self.orders.next_batch()
        {
            self.before = self.orders.read();
            let list = self.orders.address();
            let open = Open {
                list,
                end: batch.end,
            };
            match &batch.key {
                None => opener.ask(open)?,
                Some(key) => opener.ask_named(OpenNamed {
                    open,
                    name: key.as_bytes(),
                })?,
            }
            self.requested = Some(batch.end);
        }
        Ok(())
    }

    /// Wait for the answer to a question that is on its way, until then at most.
    fn is_answered(&self, end: Instant) -> bool {
        let left = end.saturating_duration_since(Instant::now());
        match self.opener.as_ref().filter(|it| it.is_asking()) {
            Some(opener) if !left.is_zero() => {
                wait(&[opener.as_fd()], left).is_ok_and(|files| files[0])
            }
            _ => false,
        }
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
pub(super) mod tests;
