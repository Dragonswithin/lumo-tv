// SPDX-License-Identifier: GPL-2.0-or-later
//! The window that shows Lumo Home on the TV.
//!
//! Only the TV's own graphics library can put a picture over the one of an input or an
//! app. A small program with that library (parts/window.c, which also describes the
//! messages) gets whole pictures and says when each one is on the screen. It starts with
//! the first picture and then stays, hidden, because its start takes a while.
//!
//! Nothing here waits for that program. A picture is larger than what the connection
//! holds, so it goes over in pieces, each time the program has taken some.
//!
//! The TV works without it. A program that ends or is late is stopped, which also takes
//! its window off the screen, and the next picture starts a new one. After `TRIES`
//! failures in a row it rests for a while, and Lumo Home does not open.
//! A program that fails while it takes the TV's connection is never asked for that again,
//! because Home also works without it.
use lumo_wait::Group;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long an order may take. The first one includes the start of the graphics library.
const LIMIT: Duration = Duration::from_secs(10);
const TRIES: u8 = 3;
const PAUSE: Duration = Duration::from_secs(60);
const SHOW: u8 = b'S';
const HIDE: u8 = b'H';
const TAKE_OVER: u8 = b'T';

/// Where Home's pictures go. It takes one order at a time. After an error in any of
/// these, the caller has to `stop` it.
pub trait Window {
    /// Whether it can take orders at all now.
    fn usable(&self, now: Instant) -> bool;
    /// When the answer to an order has to be there. `None` if no order is open.
    fn due(&self) -> Option<Instant>;
    /// Show a complete picture.
    fn show(&mut self, revision: u32, picture: Vec<u8>, now: Instant) -> io::Result<()>;
    fn hide(&mut self, now: Instant) -> io::Result<()>;
    /// Take the TV's only connection for picture and sound, as each of its apps does. This
    /// changes nothing on the screen if no input is shown.
    fn take_over(&mut self, now: Instant) -> io::Result<()>;
    /// Go on with the open order. Returns the picture that has reached the screen, if
    /// one has.
    fn answer(&mut self, now: Instant) -> io::Result<Option<u32>>;
    /// Take the window off the screen and forget it.
    fn stop(&mut self, now: Instant);
}

struct Running {
    /// It never waits.
    link: UnixStream,
    /// The kind of the last order, and when its answer has to be there.
    kind: u8,
    due: Option<Instant>,
    /// The picture of the open order, until the program has all of it.
    picture: Vec<u8>,
    /// How much of it the program has.
    taken: usize,
    /// Ends the program when this is dropped.
    _program: Group,
}

impl Running {
    /// Hand over as much of the picture as fits into the connection now.
    fn hand_over(&mut self) -> io::Result<()> {
        while !self.picture.is_empty() {
            match self.link.write(&self.picture[self.taken..]) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(size) => self.taken += size,
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) => return Err(error),
            }
            if self.taken == self.picture.len() {
                // A new one also gives the memory back.
                self.picture = Vec::new();
            }
        }
        Ok(())
    }
}

/// `parts/window.c` as a process of its own.
pub struct Program {
    /// The file and its environment.
    command: Box<dyn Fn() -> Command>,
    running: Option<Running>,
    failures: u8,
    rest: Option<Instant>,
    /// Whether it can take the TV's connection, as far as anyone knows.
    takes: bool,
}

impl Program {
    pub fn new(command: impl Fn() -> Command + 'static) -> Self {
        Self {
            command: Box::new(command),
            running: None,
            failures: 0,
            rest: None,
            takes: true,
        }
    }

    /// `answer` has to be called when this is ready (lumo_wait::ready).
    pub fn source(&self) -> Option<(BorrowedFd<'_>, bool)> {
        let running = self.running.as_ref()?;
        Some((running.link.as_fd(), !running.picture.is_empty()))
    }

    fn start(&self) -> io::Result<Running> {
        let (link, theirs) = UnixStream::pair()?;
        link.set_nonblocking(true)?;
        let mut command = (self.command)();
        let command = command.stdin(OwnedFd::from(theirs));
        Ok(Running {
            link,
            kind: HIDE,
            due: None,
            picture: Vec::new(),
            taken: 0,
            _program: Group::start(command.stdout(Stdio::null()).stderr(Stdio::null()))?,
        })
    }

    fn order(&mut self, kind: u8, revision: u32, picture: Vec<u8>, now: Instant) -> io::Result<()> {
        let running = match &mut self.running {
            Some(running) => running,
            None => {
                let running = self.start()?;
                self.running.insert(running)
            }
        };
        let [a, b, c, d] = revision.to_le_bytes();
        // It has taken everything before this order, so there is room.
        running.link.write_all(&[kind, a, b, c, d])?;
        (running.picture, running.taken) = (picture, 0);
        (running.kind, running.due) = (kind, Some(now + LIMIT));
        running.hand_over()
    }
}

impl Window for Program {
    fn usable(&self, now: Instant) -> bool {
        self.rest.is_none_or(|end| now >= end)
    }

    fn due(&self) -> Option<Instant> {
        self.running.as_ref()?.due
    }

    fn show(&mut self, revision: u32, picture: Vec<u8>, now: Instant) -> io::Result<()> {
        self.order(SHOW, revision, picture, now)
    }

    fn hide(&mut self, now: Instant) -> io::Result<()> {
        self.order(HIDE, 0, Vec::new(), now)
    }

    fn take_over(&mut self, now: Instant) -> io::Result<()> {
        match self.takes {
            true => self.order(TAKE_OVER, 0, Vec::new(), now),
            false => Ok(()),
        }
    }

    fn answer(&mut self, now: Instant) -> io::Result<Option<u32>> {
        let running = self.running.as_mut().ok_or(ErrorKind::NotConnected)?;
        running.hand_over()?;
        let mut answer = [0; 5];
        match running.link.read(&mut answer) {
            Ok(5) => {}
            Ok(_) => return Err(ErrorKind::UnexpectedEof.into()),
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                // An answer that has waited here while the TV was slow still counts, so
                // the time comes second.
                let late = running.due.is_some_and(|due| now >= due);
                return if late {
                    Err(ErrorKind::TimedOut.into())
                } else {
                    Ok(None)
                };
            }
            Err(error) => return Err(error),
        }
        // An answer without an order, or to half a picture, means that the two no longer
        // agree.
        if running.due.take().is_none() || !running.picture.is_empty() {
            return Err(ErrorKind::InvalidData.into());
        }
        self.failures = 0;
        let [kind, revision @ ..] = answer;
        Ok((kind == SHOW).then(|| u32::from_le_bytes(revision)))
    }

    fn stop(&mut self, now: Instant) {
        if let Some(running) = self.running.take() {
            self.takes &= running.kind != TAKE_OVER || running.due.is_none();
        }
        self.failures = self.failures.saturating_add(1);
        self.rest = (self.failures >= TRIES).then(|| now + PAUSE);
    }
}
