// SPDX-License-Identifier: GPL-2.0-or-later
//! The connection to the TV's settings service.
//!
//! Only the TV's own library knows the way there, so a small program with that library
//! makes the calls (parts/bridge.c, which also describes the messages). `Bridge` starts
//! it and is Lumo's `Tv`. One reading does not come from that service, and color.rs gets it
//! in another way.
//!
//! The TV asks for a sign of life every ten seconds, and restarts a manager that does
//! not answer. The question comes all the way here, so the TV notices a manager that is
//! stuck. `notice` answers it. That answer is a change like any other, and the library can
//! only make one at a time. While the TV takes its time for one, the question waits.
//!
//! The TV's interface program carries changes out one after the other. They line up while
//! it is busy, and when there is no more room, the TV drops the next one without a word.
//! The library then waits 30 seconds for nothing, and the TV gets no sign of life. So no
//! change may come at two times:
//!
//! - The TV takes its manager before its interface program runs. If it starts into standby,
//!   that program first stands still for a while. The TV answers questions meanwhile, but
//!   every change is refused as `BUSY` (`starting`). It could wait, but the phone would have
//!   given up by then, and nobody expects five late steps of the volume. Only what the TV
//!   itself wants open does wait (`event`), because the TV asks once. The TV says that the
//!   program runs just before there is room again, so the first change waits a `MOMENT`.
//! - The program also stands still while the TV falls asleep. When asked, the TV already
//!   says that it is off a moment before the program goes on. Once it has gone on, the TV
//!   says so by itself. A change that comes in between waits for that (`settle`).
//!
//! If the program with the library ends, breaks the format or takes longer than `LIMIT`,
//! `lost` says so. Every later call fails, and the manager has to end. The TV then starts
//! its service again (home/starter).
use crate::color::Color;
use crate::event::Event;
use crate::television::{Host, POWER};
use lumo_home::apps::List;
use lumo_home::status::Refusal;
use lumo_home::tv::{COLOR, Reading, Tv};
use lumo_wait::{Group, readable};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(40);
/// The two kinds of calls.
const QUESTION: u8 = b'G';
const CHANGE: u8 = b'S';
/// The largest value to send, the largest answer, and the largest event with its first
/// letter. The program ends if a value is larger.
const VALUE: usize = 8192;
const ANSWER: usize = 65_536;
const NOTICE: usize = 8193;
/// Events that can wait here. If there are more, everything is read again instead.
const WAITING: usize = 64;
/// How long a change waits for the TV's own word that it is off. In the guest the TV took
/// up to a second.
pub const SETTLE: Duration = Duration::from_secs(5);
/// How long the TV's interface program may take to start once the TV has its manager. In
/// the guest it was up to about 34 seconds. After that, changes go to the TV even if it
/// does not seem to run.
pub const OPENING: Duration = Duration::from_secs(40);
/// How often to look whether it runs, if an event waits for that.
const AGAIN: Duration = Duration::from_millis(250);
/// How long the first change waits once it runs. In a slow start of the guest it took what
/// had lined up in about a second, so there is room much earlier.
pub const MOMENT: Duration = Duration::from_millis(250);
/// The number of the first notice, when the library is ready.
const STARTED: [u8; 4] = [255; 4];
/// The TV's status for a question that it does not answer now.
const REFUSED: i32 = -1;

/// How far the TV has accepted this manager.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Stage {
    /// The library is still starting.
    Starting,
    /// The TV knows that its manager is there.
    Ready,
    /// It has asked for a sign of life since then and taken it.
    Trusted,
}

/// What the TV has said about its power so far.
#[derive(Clone, Copy, PartialEq)]
enum Power {
    On,
    /// It was on, and says that it is off when asked, but has not said so by itself.
    Leaving,
    /// It is off, or nobody knows.
    Off,
}

pub struct Bridge {
    /// Ends the program when this is dropped.
    _program: Group,
    color: Color,
    calls: UnixStream,
    notices: UnixDatagram,
    events: VecDeque<Event>,
    /// Whether the program has asked its own first question.
    greeted: bool,
    stage: Stage,
    /// When the TV has taken this manager.
    ready: Option<Instant>,
    /// Whether the TV's interface program runs.
    runs: Box<dyn Fn() -> bool>,
    /// Whether a change has waited for its `MOMENT`.
    begun: bool,
    power: Power,
    /// The TV's own answer to the last call. `None` if the call itself has failed.
    status: Option<i32>,
    lost: Option<io::Error>,
}

impl Bridge {
    /// Start the program. The caller has chosen its file and its environment, and knows how
    /// to find out whether the TV's interface program runs.
    pub fn start(
        command: &mut Command,
        color: Color,
        runs: impl Fn() -> bool + 'static,
    ) -> io::Result<Self> {
        let (notices, theirs) = UnixDatagram::pair()?;
        let (calls, commands) = UnixStream::pair()?;
        notices.set_write_timeout(Some(LIMIT))?;
        for limit in [UnixStream::set_read_timeout, UnixStream::set_write_timeout] {
            limit(&calls, Some(LIMIT))?;
        }
        let program = Group::start(
            command
                .stdin(OwnedFd::from(theirs))
                .stdout(OwnedFd::from(commands))
                .stderr(Stdio::null()),
        )?;
        Ok(Self {
            _program: program,
            color,
            calls,
            notices,
            events: VecDeque::new(),
            greeted: false,
            stage: Stage::Starting,
            ready: None,
            runs: Box::new(runs),
            begun: false,
            power: Power::Off,
            status: None,
            lost: None,
        })
    }

    /// `notice` has to be called when one of them can be read.
    pub fn sources(&self) -> [BorrowedFd<'_>; 2] {
        [self.notices.as_fd(), self.calls.as_fd()]
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// Whether the TV has its manager, but its interface program is still starting.
    pub fn starting(&self, now: Instant) -> bool {
        self.ready.is_some_and(|ready| now < ready + OPENING) && !(self.runs)()
    }

    /// The next event that can be handled now. If the TV starts with an app, it wants that
    /// app open before it takes the changes that this needs.
    pub fn event(&mut self) -> Option<Event> {
        let now = Instant::now();
        let can = |event: &Event| !matches!(event, Event::Open(_)) || !self.starting(now);
        let next = self.events.iter().position(can)?;
        self.events.remove(next)
    }

    /// When to ask for an event again, if one is still waiting.
    pub fn deadline(&self) -> Option<Instant> {
        (!self.events.is_empty()).then(|| Instant::now() + AGAIN)
    }

    /// Why the connection is gone, if it is.
    pub fn lost(&self) -> Option<&io::Error> {
        self.lost.as_ref()
    }

    /// Take what the program has sent on its own.
    pub fn notice(&mut self) {
        if let Err(error) = self.listen(Instant::now() + LIMIT) {
            self.lost.get_or_insert(error);
        }
    }

    /// Wait for one notice. Returns whether there was one in time. Outside of a call, the
    /// program says nothing on the other connection, unless it has ended.
    fn listen(&mut self, until: Instant) -> io::Result<bool> {
        match readable(self.sources(), Some(until))? {
            Some(0) => self.hear().map(|()| true),
            Some(_) => Err(ErrorKind::UnexpectedEof.into()),
            None => Ok(false),
        }
    }

    /// Wait until the TV has room for a change.
    fn settle(&mut self) -> io::Result<()> {
        if !self.begun {
            let until = Instant::now() + MOMENT;
            while self.listen(until)? {}
            self.begun = true;
        }
        let until = Instant::now() + SETTLE;
        while self.power == Power::Leaving {
            if !self.listen(until)? {
                self.power = Power::Off;
            }
        }
        Ok(())
    }

    fn hear(&mut self) -> io::Result<()> {
        let mut notice = [0; NOTICE + 1];
        let size = self.notices.recv(&mut notice)?;
        match &notice[..size] {
            [b'E', text @ ..] if size <= NOTICE => {
                if let Some(event) = Event::read(text) {
                    self.remember(event);
                }
            }
            &[b'P', a, b, c, d, missed] => {
                let number = [a, b, c, d];
                if (number == STARTED) == self.greeted {
                    return Err(ErrorKind::InvalidData.into());
                }
                self.greeted = true;
                self.notices.send(&number)?;
                if missed != 0 {
                    self.remember(Event::Missed);
                }
            }
            &[b'A', a, b, c, d] if self.greeted => {
                self.stage = match [a, b, c, d] {
                    STARTED => Stage::Ready,
                    _ => Stage::Trusted,
                };
                self.ready.get_or_insert_with(Instant::now);
            }
            _ => return Err(ErrorKind::InvalidData.into()),
        }
        Ok(())
    }

    fn remember(&mut self, event: Event) {
        match event {
            Event::Power(true) => self.power = Power::On,
            Event::Power(false) => {
                self.power = Power::Off;
                // Nobody is waiting for that app any more.
                self.events.retain(|event| !matches!(event, Event::Open(_)));
            }
            _ => {}
        }
        if self.events.len() == WAITING {
            // The oldest ones are out of date by now.
            self.events.clear();
            self.events.push_back(Event::Missed);
        }
        // Several changes in a row need only one look, but each key counts.
        let key = matches!(event, Event::Home | Event::Keys(_));
        if key || self.events.back() != Some(&event) {
            self.events.push_back(event);
        }
    }

    /// Send a call and wait for the TV's status and the value. There is no status if the
    /// library could not make the call.
    fn exchange(&mut self, call: &[u8]) -> io::Result<(Option<i32>, Vec<u8>)> {
        self.calls.write_all(call)?;
        let until = Instant::now() + LIMIT;
        loop {
            // The answer comes first. What the TV says by itself may be newer.
            let [notices, calls] = self.sources();
            match readable([calls, notices], Some(until))? {
                Some(0) => break,
                Some(_) => self.hear()?,
                None => return Err(ErrorKind::TimedOut.into()),
            }
        }
        let mut head = [0; 9];
        self.calls.read_exact(&mut head)?;
        let [result, status @ .., a, b, c, d] = head;
        let size = u32::from_le_bytes([a, b, c, d]) as usize;
        if size > ANSWER {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut value = vec![0; size];
        self.calls.read_exact(&mut value)?;
        Ok(((result == 0).then_some(i32::from_le_bytes(status)), value))
    }

    fn call(&mut self, kind: u8, path: &str, value: &str) -> Result<Vec<u8>, Refusal> {
        self.status = None;
        if self.lost.is_some() {
            return Err(Refusal::FAILURE);
        }
        let length = u8::try_from(path.len()).map_err(|_| Refusal::URI_NOT_FOUND)?;
        let size = u32::try_from(value.len()).map_err(|_| Refusal::INVALID_PARAMETER)?;
        if value.len() > VALUE {
            return Err(Refusal::INVALID_PARAMETER);
        }
        if kind == CHANGE && self.starting(Instant::now()) {
            return Err(Refusal::BUSY);
        }
        let mut call = vec![kind, length];
        call.extend(size.to_le_bytes());
        call.extend(path.as_bytes());
        call.extend(value.as_bytes());
        let ready = if kind == CHANGE {
            self.settle()
        } else {
            Ok(())
        };
        let value = match ready.and_then(|()| self.exchange(&call)) {
            Ok((status, value)) => {
                self.status = status;
                value
            }
            Err(error) => {
                self.lost = Some(error);
                return Err(Refusal::FAILURE);
            }
        };
        match self.status {
            Some(0) => Ok(value),
            Some(status) => Err(Refusal::from_code(status.into())),
            None => Err(Refusal::FAILURE),
        }
    }

    /// Whether the TV itself says that it is not on. In the standby of Quick Start it
    /// says so. In Eco Mode it refuses the question while it turns itself off. A failed
    /// call or a damaged answer says nothing about the TV.
    pub fn resting(&mut self) -> bool {
        match self.read(POWER) {
            Ok(power) => power.value == 0,
            Err(_) => self.status == Some(REFUSED),
        }
    }
}

impl Tv for Bridge {
    fn read(&mut self, path: &str) -> Result<Reading, Refusal> {
        if path == COLOR {
            return self.color.read(Instant::now());
        }
        let reply = self.call(QUESTION, path, "")?;
        let reading =
            Reading::parse(&serde_json::from_slice(&reply).map_err(|_| Refusal::FAILURE)?)?;
        if path == POWER {
            self.power = match self.power {
                _ if reading.value == 1 => Power::On,
                Power::On => Power::Leaving,
                known => known,
            };
        }
        Ok(reading)
    }

    fn write(&mut self, path: &str, kind: &str, value: &Value) -> Result<(), Refusal> {
        let value = json!({"TYPE": kind, "VALUE": value}).to_string();
        self.call(CHANGE, path, &value).map(drop)
    }

    fn press(&mut self, keys: &Value) -> Result<(), Refusal> {
        self.call(CHANGE, "key_command", &keys.to_string())
            .map(drop)
    }

    fn apps(&mut self) -> List {
        List::read(Path::new("/"))
    }
}

impl Host for Bridge {
    fn give_back(&mut self, keys: &Value) -> Result<(), Refusal> {
        self.call(CHANGE, "app/key/delegate", &keys.to_string())
            .map(drop)
    }
}
