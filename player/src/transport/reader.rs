// SPDX-License-Identifier: GPL-2.0-or-later
//! Only this thread waits on film data. Each packet needs one credit
//! and every credit belongs to a particular generation. A blocked
//! read cannot create more readers when the owner changes titles.
//!
//! It reads a film ahead of Base, up to `AHEAD` bytes, so that a slow
//! moment of a server or a drive does not stop the picture. What goes
//! wrong that far ahead has to wait until everything before it is
//! delivered. A song needs little, and unpacking much of it at once
//! would only keep the processor busy.
//!
//! The generations are counted here. The number of a stream would not
//! do, because songs that follow each other are one stream. The end of
//! the one before must not end the next.
use crate::feed::{self, DecoderLimit, Feed, song::Song};
use crate::work;
use lumo_line::{
    cast::media::Message,
    mailbox::{Mailbox, Slot, mailbox},
};
use std::collections::VecDeque;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};
use std::time::Duration;

/// Packets that are asked for at the same time. Of a song also those that wait for Base.
const CREDIT: usize = 3;
/// About four seconds of a disc with 100 Mbit/s, the most that fits through the network socket of the
/// TV. Up to `CREDIT` packets more can be on their way. Base gives Player 128 MiB of addresses in
/// `base/src/parts.rs`, and the largest photo and index need about half of that.
const AHEAD: usize = 48 << 20;
/// What a packet needs besides its data, rounded up. A film without a picture for a while has many
/// small ones.
const RECORD: usize = 256;

fn size(message: &Message) -> usize {
    message.data.capacity() + RECORD
}

pub(super) enum Source {
    Film(Box<Feed>),
    Song(Box<Song>),
    /// A film of made-up messages.
    #[cfg(test)]
    Script(Box<dyn FnMut(u32) -> Result<Option<Message>> + Send>, u32),
}

impl Source {
    fn message(&mut self) -> Result<Option<Message>> {
        match self {
            Self::Film(feed) => feed.message(),
            Self::Song(song) => song.message(),
            #[cfg(test)]
            Self::Script(next, number) => next(*number),
        }
    }

    /// Only the file of a film has other places. A song is opened again.
    fn seek(&mut self, number: u32, to: Duration) -> Result<()> {
        match self {
            Self::Film(feed) => feed.seek(number, to),
            Self::Song(_) => Err(ErrorKind::Unsupported.into()),
            #[cfg(test)]
            Self::Script(_, now) => {
                *now = number;
                Ok(())
            }
        }
    }
}

enum Task {
    Load(Source),
    /// To this place, as the stream with this number.
    Jump(u32, Duration),
    Read,
    Close,
}

/// What to do, and for which generation.
struct Work(u32, Task);
enum Answer {
    Data(u32, Result<Option<Message>>),
    UnsupportedJump(u32),
}

pub(super) enum Refusal {
    Jump(u32),
    Video(u32, DecoderLimit),
    Interrupted(u32),
}

fn run(jobs: work::Receiver<Work>, mut output: Slot<Answer>, wanted: Arc<AtomicU32>) {
    let mut source: Option<Source> = None;
    let mut playing = 0;
    let mut done = true;
    while let Some(Work(turn, task)) = jobs.recv() {
        // Preserve the file through an intervening jump. A new Load
        // always precedes any credit that can refer to its bytes.
        if matches!(task, Task::Close) {
            source = None;
            playing = 0;
            done = true;
            continue;
        }
        if let Task::Load(feed) = task {
            source = Some(feed);
            playing = turn;
            done = false;
            continue;
        }
        if turn != wanted.load(Ordering::Acquire) {
            continue;
        }
        let Some(feed) = &mut source else {
            continue;
        };
        if let Task::Jump(number, to) = task {
            playing = turn;
            match feed.seek(number, to) {
                Ok(()) => done = false,
                Err(e) => {
                    done = true;
                    // An unsupported seek has its own recovery path.
                    output.put(if e.kind() == ErrorKind::Unsupported {
                        Answer::UnsupportedJump(turn)
                    } else {
                        Answer::Data(turn, Err(e))
                    });
                }
            }
        } else if turn == playing && !done {
            let result = feed.message();
            done = !matches!(result, Ok(Some(_)));
            if result.as_ref().is_err_and(feed::lost) {
                // The server stops working on it once the connection is gone.
                source = None;
            }
            if turn == wanted.load(Ordering::Acquire) {
                output.put(Answer::Data(turn, result));
            }
        }
    }
}

pub(super) struct Reader {
    jobs: work::Sender<Work>,
    answers: Mailbox<Answer>,
    wanted: Arc<AtomicU32>,
    ready: VecDeque<Message>,
    /// The bytes of `ready`.
    held: usize,
    /// Credits without an answer.
    asked: usize,
    is_film: bool,
    /// Why nothing comes after `ready`.
    failure: Option<Error>,
    /// The stream that is read, or zero.
    number: u32,
    /// The generation of everything that belongs to it now, or zero, and the last one so far.
    turn: u32,
    last_turn: u32,
    done: bool,
}

impl AsFd for Reader {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.answers.as_fd()
    }
}

impl Reader {
    pub fn new() -> Result<Self> {
        let (jobs, inbox) = work::channel();
        let (output, answers) = mailbox()?;
        let wanted = Arc::new(AtomicU32::new(0));
        let current = wanted.clone();
        std::thread::Builder::new()
            .name("film reader".into())
            .spawn(move || run(inbox, output, current))?;
        Ok(Self {
            jobs,
            answers,
            wanted,
            ready: VecDeque::new(),
            held: 0,
            asked: 0,
            is_film: false,
            failure: None,
            number: 0,
            turn: 0,
            last_turn: 0,
            done: true,
        })
    }

    pub fn release(&mut self) {
        self.wanted.store(0, Ordering::Release);
        self.forget();
        if self.number != 0 {
            let _ = self.jobs.change(|jobs| {
                jobs.clear();
                jobs.push_back(Work(0, Task::Close));
                Ok(())
            });
        }
        self.number = 0;
        self.turn = 0;
        self.done = true;
    }

    fn forget(&mut self) {
        self.ready.clear();
        self.held = 0;
        self.asked = 0;
        self.failure = None;
    }

    fn begin(&mut self, number: u32, task: Task) -> Result<()> {
        self.forget();
        self.asked = CREDIT;
        self.number = number;
        // A turn can only meet itself again after four billion others.
        self.last_turn = self.last_turn.checked_add(1).unwrap_or(1);
        self.turn = self.last_turn;
        self.done = false;
        self.wanted.store(self.turn, Ordering::Release);
        self.jobs.change(|jobs| {
            // A queued Load owns the only copy of the open file. Keep
            // it across jumps but replace all stale reads and targets.
            if matches!(task, Task::Jump(..)) {
                jobs.retain(|work| matches!(work.1, Task::Load(_)));
            } else {
                jobs.clear();
            }
            jobs.push_back(Work(self.turn, task));
            jobs.extend((0..CREDIT).map(|_| Work(self.turn, Task::Read)));
            Ok(())
        })
    }

    pub fn jump(&mut self, number: u32, to: Duration) -> Result<()> {
        self.begin(number, Task::Jump(number, to))
    }

    pub fn load(&mut self, number: u32, source: Source) -> Result<()> {
        self.is_film = !matches!(source, Source::Song(_));
        self.begin(number, Task::Load(source))
    }

    /// Asks for more while there is room.
    fn ask(&mut self) -> Result<()> {
        let most = match self.is_film {
            true if self.held < AHEAD => CREDIT,
            true => 0,
            false => CREDIT.saturating_sub(self.ready.len()),
        };
        let more = most.saturating_sub(self.asked);
        if self.done || more == 0 {
            return Ok(());
        }
        self.asked += more;
        self.jobs.change(|jobs| {
            jobs.extend((0..more).map(|_| Work(self.turn, Task::Read)));
            Ok(())
        })
    }

    /// Return only a current refusal, once everything before it is
    /// delivered. Ordinary read errors still end the film, including
    /// unsupported or malformed container records.
    pub(super) fn arrive(&mut self) -> Result<Option<Refusal>> {
        while let Some(answer) = self.answers.take() {
            match answer {
                Answer::UnsupportedJump(turn) if turn == self.turn => {
                    self.done = true;
                    return Ok(Some(Refusal::Jump(self.number)));
                }
                Answer::Data(turn, result) if turn == self.turn => {
                    self.asked = self.asked.saturating_sub(1);
                    match result {
                        Ok(Some(msg)) if msg.number == self.number => {
                            self.held += size(&msg);
                            self.ready.push_back(msg);
                        }
                        Ok(Some(_)) => return Err(ErrorKind::InvalidData.into()),
                        Ok(None) => self.done = true,
                        Err(error) => {
                            self.done = true;
                            self.failure = Some(error);
                        }
                    }
                }
                _ => {}
            }
        }
        self.ask()?;
        if !self.ready.is_empty() {
            return Ok(None);
        }
        let Some(error) = self.failure.take() else {
            return Ok(None);
        };
        if let Some(limit) = error
            .get_ref()
            .and_then(|e| e.downcast_ref::<DecoderLimit>())
        {
            return Ok(Some(Refusal::Video(self.number, *limit)));
        }
        if feed::lost(&error) {
            return Ok(Some(Refusal::Interrupted(self.number)));
        }
        Err(error)
    }

    pub fn next(&mut self, accept: impl FnOnce(&Message) -> bool) -> Result<Option<Message>> {
        if !self.ready.front().is_some_and(accept) {
            return Ok(None);
        }
        let message = self.ready.pop_front();
        self.held -= message.as_ref().map_or(0, size);
        self.ask()?;
        Ok(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::song::tests::sound;
    use crate::library;
    use crate::wire::StreamLost;
    use lumo_line::cast::media::Kind;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    const PICTURE: usize = 1 << 20;

    /// Counts what is read of it, and ends after so many pictures as the last argument says.
    fn film(
        read: &Arc<AtomicUsize>,
        pictures: usize,
        end: fn() -> Result<Option<Message>>,
    ) -> Source {
        let read = read.clone();
        let next = move |number| {
            let n = read.fetch_add(1, Ordering::SeqCst);
            if n == pictures {
                return end();
            }
            let mut message = Message::new(number, Kind::Picture, n as i64);
            message.data = vec![0; PICTURE];
            Ok(Some(message))
        };
        Source::Script(Box::new(next), 1)
    }

    /// Lets the thread work until nothing more comes for a while.
    fn settle(reader: &mut Reader) -> Result<Option<Refusal>> {
        let mut quiet = Instant::now();
        while quiet.elapsed() < Duration::from_millis(60) {
            let before = (reader.held, reader.done);
            if let Some(refusal) = reader.arrive()? {
                return Ok(Some(refusal));
            }
            if before != (reader.held, reader.done) {
                quiet = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(None)
    }

    #[test]
    fn a_film_is_read_ahead_up_to_a_number_of_bytes() {
        let read = Arc::new(AtomicUsize::new(0));
        let mut reader = Reader::new().unwrap();
        reader
            .load(1, film(&read, usize::MAX, || Ok(None)))
            .unwrap();
        settle(&mut reader).unwrap();
        let full = read.load(Ordering::SeqCst);
        assert!((AHEAD / PICTURE..=AHEAD / PICTURE + CREDIT).contains(&full));
        assert!(reader.held <= AHEAD + CREDIT * (PICTURE + RECORD));
        // Nobody takes anything while the film is paused.
        assert!(reader.next(|_| false).unwrap().is_none());
        settle(&mut reader).unwrap();
        assert_eq!(read.load(Ordering::SeqCst), full);
        for n in 0..10 {
            assert_eq!(reader.next(|_| true).unwrap().unwrap().pts, n);
        }
        settle(&mut reader).unwrap();
        assert_eq!(read.load(Ordering::SeqCst), 10 + reader.ready.len());
        assert!((AHEAD..=AHEAD + CREDIT * (PICTURE + RECORD)).contains(&reader.held));
        // After a jump only the new stream counts.
        reader.jump(2, Duration::ZERO).unwrap();
        assert!(reader.held == 0 && reader.ready.is_empty());
        settle(&mut reader).unwrap();
        assert!(reader.held >= AHEAD && reader.ready.iter().all(|m| m.number == 2));
        reader.release();
        assert_eq!(reader.held, 0);
    }

    #[test]
    fn what_goes_wrong_far_ahead_waits_for_its_turn() {
        let lost = || Err(Error::new(ErrorKind::TimedOut, StreamLost));
        for (is_lost, end) in [
            (true, lost as fn() -> _),
            (false, || Err(ErrorKind::InvalidData.into())),
        ] {
            let read = Arc::new(AtomicUsize::new(0));
            let mut reader = Reader::new().unwrap();
            reader.load(1, film(&read, 5, end)).unwrap();
            for n in 0..5 {
                assert!(settle(&mut reader).unwrap().is_none());
                assert_eq!(reader.next(|_| true).unwrap().unwrap().pts, n);
            }
            match settle(&mut reader) {
                Ok(Some(Refusal::Interrupted(1))) => assert!(is_lost),
                Err(e) => assert!(!is_lost && e.kind() == ErrorKind::InvalidData),
                _ => panic!("the end of the film is missing"),
            }
            assert_eq!(read.load(Ordering::SeqCst), 6);
        }
    }

    #[test]
    fn a_song_stays_a_few_packets_ahead() {
        let stream = Box::new(std::io::Cursor::new(sound(500)));
        let song = library::Song::aac(stream, Duration::ZERO);
        let song = Song::new(song, Duration::ZERO, 1).unwrap();
        let mut reader = Reader::new().unwrap();
        reader.load(1, Source::Song(Box::new(song))).unwrap();
        settle(&mut reader).unwrap();
        assert_eq!(reader.ready.len(), CREDIT);
        let mut count = 0;
        while !(reader.done && reader.ready.is_empty()) {
            reader.arrive().unwrap();
            count += usize::from(reader.next(|_| true).unwrap().is_some());
            assert!(reader.ready.len() <= CREDIT);
        }
        // The start, the frames and the end.
        assert_eq!(count, 502);
    }
}
