// SPDX-License-Identifier: GPL-2.0-or-later
//! How the colors of the picture on the screen reach the TV, and which picture mode shapes
//! them (`lumo_home::tv::COLOR`).
//!
//! `lumo_home::settings` has to know both, because one setting breaks the picture of a PC.
//! The TV's settings service says neither, so a small program with another library of the TV
//! asks for them (parts/color.c, which also describes the messages). It starts with the first
//! question and ends by itself when nobody has asked for a while.
//!
//! Nothing depends on that program. Its library may wait for the TV without an end, and
//! somebody waits for the answer here, so a question takes `LIMIT` at most. After a failure
//! nobody asks again for a while. Lumo then knows neither, and the TV works as it does
//! without Lumo.
use lumo_home::status::Refusal;
use lumo_home::tv::Reading;
use lumo_wait::Group;
use serde_json::json;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long an answer may take. The first one includes the start of the program.
pub const LIMIT: Duration = Duration::from_secs(3);
/// How long nobody asks after a failure.
pub const PAUSE: Duration = Duration::from_secs(60);
/// Encodings below this number are RGB and 4:4:4, with a color for each pixel. In all others
/// neighbors share one.
const SHARED: u8 = 6;
/// The picture mode Computer.
const COMPUTER: u8 = 5;
/// Stands for either number if the TV does not say it.
const UNKNOWN: u8 = 255;

struct Running {
    link: UnixStream,
    /// Ends the program when this is dropped.
    _program: Group,
}

impl Running {
    fn start(mut command: Command) -> io::Result<Self> {
        let (link, theirs) = UnixStream::pair()?;
        link.set_read_timeout(Some(LIMIT))?;
        let program = command
            .stdin(OwnedFd::from(theirs))
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Ok(Self {
            link,
            _program: Group::start(program)?,
        })
    }

    fn ask(&mut self) -> io::Result<[u8; 2]> {
        let mut answer = [0; 2];
        self.link.write_all(b"?")?;
        self.link.read_exact(&mut answer)?;
        Ok(answer)
    }
}

pub struct Color {
    /// The file and its environment.
    command: Box<dyn Fn() -> Command>,
    running: Option<Running>,
    /// Until when nobody asks.
    rest: Option<Instant>,
}

impl Color {
    pub fn new(command: impl Fn() -> Command + 'static) -> Self {
        Self {
            command: Box::new(command),
            running: None,
            rest: None,
        }
    }

    fn ask(&mut self) -> io::Result<[u8; 2]> {
        // After an error the program that has just been asked is not needed any more.
        if let Some(mut running) = self.running.take() {
            match running.ask() {
                Ok(answer) => {
                    self.running = Some(running);
                    return Ok(answer);
                }
                // It is stuck.
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Err(error),
                // It has ended by itself since the last question.
                Err(_) => {}
            }
        }
        let mut running = Running::start((self.command)())?;
        let answer = running.ask()?;
        self.running = Some(running);
        Ok(answer)
    }

    /// What the TV says now, in the form of any other reading.
    pub fn read(&mut self, now: Instant) -> Result<Reading, Refusal> {
        if self.rest.is_some_and(|end| now < end) {
            return Err(Refusal::FAILURE);
        }
        let answer = self.ask();
        self.rest = answer.is_err().then(|| now + PAUSE);
        let [encoding, mode] = answer.map_err(|_| Refusal::FAILURE)?;
        let known = |number: u8, yes: bool| (number != UNKNOWN).then_some(yes);
        let value = json!({
            "FULL_COLOR": known(encoding, encoding < SHARED),
            "COMPUTER": known(mode, mode == COMPUTER),
        });
        Ok(value.into())
    }
}
