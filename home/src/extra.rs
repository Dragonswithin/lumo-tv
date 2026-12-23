// SPDX-License-Identifier: GPL-2.0-or-later
//! One optional part of Lumo, such as home/assistant, and its program.
//!
//! Only the base system is required (docs/board.md, The base and the extras).
//! An extra is a folder with a program and `extra.json`, which holds its name
//! and the ID of the client that it serves. The base works the same when that
//! folder is missing, when the owner has turned the extra off and when its
//! program fails. This module knows no particular extra. The caller deletes
//! the folder and the client's permission when the owner removes one.
//!
//! The program gets only requests of its own client, after the caller has
//! checked that client's permission. The two sides exchange one JSON value per
//! line over the program's standard input and output;
//! home/assistant/src/main.rs shows the messages. The program starts in its own
//! folder with an empty environment and is handed nothing else. The caller answers
//! its questions with the rights that the client has anyway.
//!
//! The owner turns an extra on or off and removes it on the page in
//! extra/page.rs. `Extra::row` is its line there.
//!
//! The caller serves other clients too, so a request waits at most `PATIENCE`
//! for the program in total, and writing to it never blocks. A program that is
//! late, ends or breaks the format is stopped, with all that it has started
//! itself. So is one that has said more than its answer, as soon as the next
//! request comes, because Lumo could take that for the next answer. The request
//! after a failure starts the program again, but after `TRIES` failures in a
//! row it gets a `PAUSE` before each further try. A program that was only slow
//! recovers by itself that way, and a broken one costs the other clients next
//! to nothing.
pub mod page;

use lumo_wait::Group;
use page::{Name, Row, Sentence};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, ErrorKind, Read, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub const PATIENCE: Duration = Duration::from_millis(500);
pub const PAUSE: Duration = Duration::from_secs(600);
pub const TRIES: u8 = 3;
/// Questions that one request may need.
const QUESTIONS: usize = 4;
const LINE: usize = 65536;

/// `extra.json`, checked.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct About {
    pub name: Name,
    /// The two sentences for the owner. `Row` says where they appear.
    does: Sentence,
    without: Sentence,
    /// The `DEVICE_ID` with which its client pairs.
    pub serves: String,
    /// A file name in the same folder.
    program: String,
}

pub struct Extra {
    folder: PathBuf,
    on: bool,
    failures: u8,
    /// No further try before this moment.
    rest: Option<Instant>,
    running: Option<Running>,
}

/// It holds nothing worth saving, so it can be dropped at any point.
struct Running {
    program: Group,
    /// The program's standard input and output.
    link: UnixStream,
    /// Read, but not yet used.
    buffer: Vec<u8>,
}

impl Running {
    /// `program` is a file name in `folder`. The way there may lead through an open
    /// file of this process, which ends when the program starts. A script finds itself
    /// all the same, because its folder is the current one.
    fn start(folder: &Path, program: &str) -> io::Result<Self> {
        let (link, theirs) = UnixStream::pair()?;
        link.set_nonblocking(true)?;
        let program = Group::start(
            Command::new(Path::new(".").join(program))
                .env_clear()
                .current_dir(folder)
                .stdin(OwnedFd::from(theirs.try_clone()?))
                .stdout(OwnedFd::from(theirs))
                .stderr(Stdio::null()),
        )?;
        Ok(Self {
            program,
            link,
            buffer: Vec::new(),
        })
    }

    /// Fails if the program has said anything since its last answer.
    fn silent(&mut self) -> io::Result<()> {
        let more = self.link.read(&mut [0]);
        let nothing = matches!(&more, Err(error) if error.kind() == ErrorKind::WouldBlock);
        let silent = nothing && self.buffer.is_empty();
        silent.then_some(()).ok_or(ErrorKind::InvalidData.into())
    }

    /// Fails at once if the program has left too many earlier lines unread.
    fn send(&mut self, value: &Value) -> io::Result<()> {
        let line = format!("{value}\n");
        if line.len() > LINE {
            return Err(ErrorKind::InvalidData.into());
        }
        self.link.write_all(line.as_bytes())
    }

    /// One line. The time spent waiting for it is taken off `left`.
    fn receive(&mut self, left: &mut Duration) -> io::Result<Value> {
        let began = Instant::now();
        let end = loop {
            if let Some(end) = self.buffer.iter().position(|&byte| byte == b'\n') {
                break end;
            }
            if self.buffer.len() > LINE {
                return Err(ErrorKind::InvalidData.into());
            }
            let ready = lumo_wait::readable([self.link.as_fd()], Some(began + *left))?;
            ready.ok_or(ErrorKind::TimedOut)?;
            let mut chunk = [0; 4096];
            let read = self.link.read(&mut chunk)?;
            if read == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            self.buffer.extend_from_slice(&chunk[..read]);
        };
        *left = left.saturating_sub(began.elapsed());
        let line: Vec<u8> = self.buffer.drain(..=end).collect();
        Ok(serde_json::from_slice(&line)?)
    }

    fn answer(
        &mut self,
        request: &Value,
        base: &mut impl FnMut(&Value) -> Value,
    ) -> io::Result<Value> {
        let mut left = PATIENCE;
        self.silent()?;
        self.send(request)?;
        for _ in 0..=QUESTIONS {
            let mut message = self.receive(&mut left)?;
            if let Some(reply) = message.get_mut("reply") {
                return Ok(reply.take());
            }
            let question = message.get("ask").ok_or(ErrorKind::InvalidData)?;
            let reply = base(question);
            self.send(&reply)?;
        }
        Err(ErrorKind::InvalidData.into())
    }
}

impl Extra {
    /// Starts nothing yet. `on` is the owner's saved choice.
    pub fn new(folder: PathBuf, on: bool) -> Self {
        Self {
            folder,
            on,
            failures: 0,
            rest: None,
            running: None,
        }
    }

    /// Read from the folder each time, so it is never out of date. `None` means
    /// that the extra is not installed, or not completely.
    pub fn about(&self) -> Option<About> {
        let text = fs::read(self.folder.join("extra.json")).ok()?;
        let about: About = serde_json::from_slice(&text).ok()?;
        let plain = !about.serves.is_empty() && !about.program.contains('/');
        (plain && self.folder.join(&about.program).is_file()).then_some(about)
    }

    /// Its line on the page for extras.
    pub fn row(&self, now: Instant) -> Option<Row> {
        let about = self.about()?;
        Some(Row {
            name: about.name,
            does: about.does,
            without: about.without,
            on: self.on,
            works: !self.on || self.available(now),
        })
    }

    /// Whether a client with this ID belongs to it, even while it is off.
    pub fn serves(&self, id: &str) -> bool {
        self.about().is_some_and(|about| about.serves == id)
    }

    /// Whether a request would reach it: installed, turned on and not resting.
    pub fn available(&self, now: Instant) -> bool {
        self.program(now).is_some()
    }

    fn program(&self, now: Instant) -> Option<String> {
        let ready = self.on && self.rest.is_none_or(|end| now >= end);
        Some(ready.then(|| self.about()).flatten()?.program)
    }

    /// The process number, for checks that nothing is left running.
    pub fn process(&self) -> Option<u32> {
        self.running.as_ref().map(|running| running.program.id())
    }

    /// The owner's switch. Off stops the program and its helpers at once. On
    /// also ends a rest.
    pub fn turn(&mut self, on: bool) {
        self.on = on;
        self.failures = 0;
        self.rest = None;
        self.running = None;
    }

    /// Let the program answer one request of its client. `None` means that it
    /// is missing, off, resting or has failed. The caller then has to decline.
    pub fn answer(
        &mut self,
        now: Instant,
        method: &str,
        path: &str,
        body: &Value,
        mut base: impl FnMut(&Value) -> Value,
    ) -> Option<Value> {
        let running = self.running.take();
        let program = self.program(now)?;
        let request = json!({"method":method,"path":path,"body":body});
        let running = running.map_or_else(|| Running::start(&self.folder, &program), Ok);
        let result = running.and_then(|mut running| {
            let reply = running.answer(&request, &mut base)?;
            Ok((running, reply))
        });
        match result {
            Ok((running, reply)) => {
                self.failures = 0;
                self.running = Some(running);
                Some(reply)
            }
            Err(_) => {
                self.failures = self.failures.saturating_add(1);
                self.rest = (self.failures >= TRIES).then(|| now + PAUSE);
                None
            }
        }
    }
}
