// SPDX-License-Identifier: GPL-2.0-or-later
//! Only this thread waits on film data. Each packet needs one credit
//! and every credit belongs to a particular generation. A blocked
//! read cannot create more readers when the owner changes titles.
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
use std::io::{ErrorKind, Result};
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};
use std::time::Duration;

// At most two packets in addition to the one waiting for Base.
const CREDIT: usize = 3;

pub(super) enum Source {
    Film(Box<Feed>),
    Song(Box<Song>),
}

impl Source {
    fn message(&mut self) -> Result<Option<Message>> {
        match self {
            Self::Film(feed) => feed.message(),
            Self::Song(song) => song.message(),
        }
    }

    /// Only the file of a film has other places. A song is opened again.
    fn seek(&mut self, number: u32, to: Duration) -> Result<()> {
        match self {
            Self::Film(feed) => feed.seek(number, to),
            Self::Song(_) => Err(ErrorKind::Unsupported.into()),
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
            number: 0,
            turn: 0,
            last_turn: 0,
            done: true,
        })
    }

    pub fn release(&mut self) {
        self.wanted.store(0, Ordering::Release);
        self.ready.clear();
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

    fn begin(&mut self, number: u32, task: Task) -> Result<()> {
        self.ready.clear();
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
        self.begin(number, Task::Load(source))
    }

    /// Return only a current refusal. Ordinary read errors still end
    /// the film, including unsupported or malformed container records.
    pub(super) fn arrive(&mut self) -> Result<Option<Refusal>> {
        while let Some(answer) = self.answers.take() {
            match answer {
                Answer::UnsupportedJump(turn) if turn == self.turn => {
                    self.done = true;
                    return Ok(Some(Refusal::Jump(self.number)));
                }
                Answer::Data(turn, Err(error)) if turn == self.turn => {
                    self.done = true;
                    if let Some(limit) = error
                        .get_ref()
                        .and_then(|e| e.downcast_ref::<DecoderLimit>())
                    {
                        return Ok(Some(Refusal::Video(self.number, *limit)));
                    }
                    if feed::lost(&error) {
                        return Ok(Some(Refusal::Interrupted(self.number)));
                    }
                    return Err(error);
                }
                Answer::Data(turn, result) if turn == self.turn => match result? {
                    Some(msg) if msg.number == self.number && self.ready.len() < CREDIT => {
                        self.ready.push_back(msg)
                    }
                    Some(_) => return Err(ErrorKind::InvalidData.into()),
                    None => self.done = true,
                },
                _ => {}
            }
        }
        Ok(None)
    }

    pub fn next(&mut self, accept: impl FnOnce(&Message) -> bool) -> Result<Option<Message>> {
        if self.ready.front().is_some_and(accept) {
            if !self.done {
                self.jobs.change(|jobs| {
                    jobs.push_back(Work(self.turn, Task::Read));
                    Ok(())
                })?;
            }
            Ok(self.ready.pop_front())
        } else {
            Ok(None)
        }
    }
}
