// SPDX-License-Identifier: GPL-2.0-or-later
//! Only this thread waits on film data. Each packet needs one credit
//! and every credit belongs to a particular generation. A blocked
//! read cannot create more readers when the owner changes titles.
use crate::feed::Feed;
use lumo_line::{
    cast::media::Message,
    mailbox::{Mailbox, Slot, mailbox},
};
use std::collections::VecDeque;
use std::io::{self, Error, ErrorKind, Result};
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
    mpsc::{Receiver, SyncSender, sync_channel},
};
use std::time::Duration;

// At most two packets in addition to the one waiting for Base.
const CREDIT: usize = 3;

enum Task {
    Load(Box<Feed>),
    Jump(Duration),
    Read,
    Close,
}

struct Work(u32, Task);
struct Answer(u32, Result<Option<Message>>);

fn run(jobs: Receiver<Work>, mut output: Slot<Answer>, wanted: Arc<AtomicU32>) {
    let mut source: Option<Box<Feed>> = None;
    let mut playing = 0;
    let mut done = true;
    while let Ok(Work(number, task)) = jobs.recv() {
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
            playing = number;
            done = false;
            continue;
        }
        if number != wanted.load(Ordering::Acquire) {
            continue;
        }
        let Some(feed) = &mut source else {
            continue;
        };
        if let Task::Jump(to) = task {
            playing = number;
            match feed.seek(number, to) {
                Ok(()) => done = false,
                Err(e) => {
                    done = true;
                    output.put(Answer(number, Err(e)));
                }
            }
        } else if number == playing && !done {
            let result = feed.message();
            done = !matches!(result, Ok(Some(_)));
            if number == wanted.load(Ordering::Acquire) {
                output.put(Answer(number, result));
            }
        }
    }
}

pub(super) struct Reader {
    jobs: SyncSender<Work>,
    answers: Mailbox<Answer>,
    wanted: Arc<AtomicU32>,
    ready: VecDeque<Message>,
    number: u32,
    done: bool,
}

impl AsFd for Reader {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.answers.as_fd()
    }
}

impl Reader {
    pub fn new() -> Result<Self> {
        let (jobs, inbox) = sync_channel(3 * (1 + CREDIT) + 1);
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
            done: true,
        })
    }

    fn send(&self, task: Task) -> Result<()> {
        self.jobs
            .try_send(Work(self.number, task))
            .map_err(|_| Error::from(ErrorKind::BrokenPipe))
    }

    pub fn release(&mut self) {
        self.wanted.store(0, Ordering::Release);
        self.ready.clear();
        if self.number != 0 {
            let _ = self.send(Task::Close);
        }
        self.number = 0;
        self.done = true;
    }

    fn begin(&mut self, number: u32, task: Task) -> Result<()> {
        self.ready.clear();
        self.number = number;
        self.done = false;
        self.wanted.store(number, Ordering::Release);
        self.send(task)?;
        for _ in 0..CREDIT {
            self.send(Task::Read)?;
        }
        Ok(())
    }

    pub fn jump(&mut self, number: u32, to: Duration) -> Result<()> {
        self.begin(number, Task::Jump(to))
    }

    pub fn load(&mut self, number: u32, feed: Feed) -> Result<()> {
        self.begin(number, Task::Load(Box::new(feed)))
    }

    pub fn arrive(&mut self) -> Result<()> {
        while let Some(Answer(number, result)) = self.answers.take() {
            if number == self.number {
                match result? {
                    Some(msg) if msg.number == self.number && self.ready.len() < CREDIT => {
                        self.ready.push_back(msg)
                    }
                    Some(_) => return Err(io::ErrorKind::InvalidData.into()),
                    None => self.done = true,
                }
            }
        }
        Ok(())
    }

    pub fn next(&mut self, accept: impl FnOnce(&Message) -> bool) -> Result<Option<Message>> {
        if self.ready.front().is_some_and(accept) {
            if !self.done {
                self.send(Task::Read)?;
            }
            Ok(self.ready.pop_front())
        } else {
            Ok(None)
        }
    }
}
