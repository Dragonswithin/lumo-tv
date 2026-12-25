// SPDX-License-Identifier: GPL-2.0-or-later
//! The way to the internet: the router, a name server, and a server far away.
//!
//! `Way::walk` goes along it until something does not answer. Each part needs the one
//! before, so the first that does not work is the one to repair. Every part has to answer
//! what it is there for, and nobody else hears a question. The server far away is a public
//! one for the time.
use crate::clock;
use crate::link::Hardware;
use crate::neighbor;
use crate::system::random;
use lumo_line::json::Value;
use std::io::{Error, ErrorKind};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

/// The port of a server that knows names.
const PORT: u16 = 53;
/// The questions for a name go out again after this time, because a radio network can lose
/// them. The programs of the TV do the same, see `names`.
const PAUSE: Duration = Duration::from_secs(1);
const ATTEMPTS: u32 = 4;
/// How many of the servers behind the public name are tried. Each one can take 5 seconds.
const FAR_SERVERS: usize = 2;

/// A way that the TV can take, beginning with its own place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    /// The interface, and the address of the TV there.
    pub index: u32,
    pub hardware: Hardware,
    pub own: Ipv4Addr,
    pub router: Option<Ipv4Addr>,
    pub names: Vec<Ipv4Addr>,
    /// The name of the server far away.
    pub far: String,
}

/// The parts of the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Router,
    Names,
    Internet,
}

impl Part {
    /// In their order.
    pub const ALL: [Self; 3] = [Self::Router, Self::Names, Self::Internet];

    fn word(self) -> &'static str {
        match self {
            Self::Router => "router",
            Self::Names => "names",
            Self::Internet => "internet",
        }
    }
}

/// What is wrong with a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The network does not say where it is.
    Missing,
    Silent,
    /// The name server answers, but does not find the server far away.
    NotFound,
}

/// An error says why no answer can come. For the way that makes no difference.
impl From<Error> for Fault {
    fn from(error: Error) -> Self {
        eprintln!("test: {error}");
        Self::Silent
    }
}

impl Fault {
    fn word(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Silent => "silent",
            Self::NotFound => "not found",
        }
    }
}

/// How far the TV gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Nobody knows yet. The test is at this part.
    Testing(Part),
    Broken(Part, Fault),
    Everything,
}

impl Reach {
    /// What is known about a part. `None` stands for one that the test has not finished.
    pub fn part(self, part: Part) -> Option<Result<(), Fault>> {
        let (end, fault) = match self {
            Self::Everything => return Some(Ok(())),
            Self::Testing(end) => (end, None),
            Self::Broken(end, fault) => (end, Some(Err(fault))),
        };
        match part < end {
            true => Some(Ok(())),
            false => fault.filter(|_| part == end),
        }
    }

    pub fn is_running(self) -> bool {
        matches!(self, Self::Testing(_))
    }

    /// The state of the program has these fields: whether the test still runs, and a word
    /// for each part that it has finished.
    pub fn fields(self) -> Vec<(&'static str, Value)> {
        let mut fields = vec![("running", self.is_running().into())];
        for part in Part::ALL {
            let word = self.part(part);
            let word = word.map(|result| result.map_or_else(Fault::word, |()| "works"));
            fields.extend(word.map(|word| (part.word(), word.into())));
        }
        fields
    }
}

impl Way {
    /// Go along the way, and say before each part that it is the next. This takes up to 20
    /// seconds.
    pub fn walk(&self, mut next: impl FnMut(Part)) -> Reach {
        let mut far = Vec::new();
        for part in Part::ALL {
            next(part);
            if let Err(fault) = self.ask(part, &mut far) {
                return Reach::Broken(part, fault);
            }
        }
        Reach::Everything
    }

    /// Ask a part to do its work. The name server finds the servers `far` away.
    fn ask(&self, part: Part, far: &mut Vec<SocketAddr>) -> Result<(), Fault> {
        match part {
            Part::Router => {
                let router = self.router.ok_or(Fault::Missing)?;
                let owner = neighbor::find(self.index, self.hardware, self.own, router)?;
                owner.map(drop).ok_or(Fault::Silent)
            }
            Part::Names => {
                let servers = self.names.iter().map(|server| (*server, PORT).into());
                look_up(&servers.collect::<Vec<_>>(), &self.far)?;
                // The programs of the TV ask in another way, and it has to work for them.
                let found = clock::servers(&self.far).map_err(|error| {
                    eprintln!("test: {error}");
                    Fault::NotFound
                })?;
                far.extend(found.take(FAR_SERVERS));
                Ok(())
            }
            Part::Internet => Ok(clock::ask_any(far.iter().copied()).map(drop)?),
        }
    }
}

/// A question for the addresses that belong to a name (RFC 1035).
fn question(id: [u8; 2], name: &str) -> Result<Vec<u8>, Error> {
    // The server may ask others for it. There is one question and nothing else.
    let mut question = [&id[..], &[1, 0, 0, 1, 0, 0, 0, 0, 0, 0]].concat();
    for part in name.split('.') {
        let length = u8::try_from(part.len()).ok();
        let length = length.filter(|length| (1..64).contains(length));
        question.push(length.ok_or(ErrorKind::InvalidInput)?);
        question.extend(part.as_bytes());
    }
    // The end of the name, an address of IP version 4, the internet.
    question.extend([0, 0, 1, 0, 1]);
    Ok(question)
}

/// Whether a server has found the name. `None` if this is no answer to the question.
fn has_found(answer: &[u8], id: [u8; 2]) -> Option<bool> {
    let head = answer.get(..12)?;
    let is_answer = head[..2] == id && head[2] & 0x80 != 0;
    let is_good = head[3] & 15 == 0 && head[6..8] != [0, 0];
    is_answer.then_some(is_good)
}

/// Ask all servers for a name at the same time. One that finds it is enough.
fn look_up(servers: &[SocketAddr], name: &str) -> Result<(), Fault> {
    if servers.is_empty() {
        return Err(Fault::Missing);
    }
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    let id = random()?;
    let question = question(id, name)?;
    // Those that have answered without finding it.
    let mut lost = Vec::new();
    for _ in 0..ATTEMPTS {
        for server in servers {
            // One that cannot be reached is as good as silent.
            let _ = socket.send_to(&question, server);
        }
        let end = Instant::now() + PAUSE;
        while let Some(rest) = end.checked_duration_since(Instant::now()) {
            // A time of zero would mean without an end.
            socket.set_read_timeout(Some(rest.max(Duration::from_millis(1))))?;
            let mut answer = [0; 512];
            let (length, from) = match socket.recv_from(&mut answer) {
                Ok(answer) => answer,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
                Err(e) => return Err(e.into()),
            };
            if !servers.contains(&from) || lost.contains(&from) {
                continue;
            }
            match has_found(&answer[..length], id) {
                Some(true) => return Ok(()),
                Some(false) => lost.push(from),
                None => {}
            }
            if lost.len() == servers.len() {
                return Err(Fault::NotFound);
            }
        }
    }
    Err(if lost.is_empty() {
        Fault::Silent
    } else {
        Fault::NotFound
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::dice::{Dice, rounds};

    const ID: [u8; 2] = [7, 9];

    #[test]
    fn a_question_has_the_form_of_the_standard() {
        let expected = b"\x07\x09\x01\0\0\x01\0\0\0\0\0\0\x04time\x04lumo\x04test\0\0\x01\0\x01";
        assert_eq!(question(ID, "time.lumo.test").unwrap(), expected);
        for wrong in ["", "a..b", &"a".repeat(64)] {
            assert!(question(ID, wrong).is_err(), "{wrong}");
        }
    }

    /// The head of an answer with this result and this number of addresses.
    fn answer(id: &[u8], result: u8, count: u8) -> Vec<u8> {
        [id, &[0x81, 0x80 | result, 0, 1, 0, count, 0, 0, 0, 0]].concat()
    }

    #[test]
    fn only_an_address_is_a_good_answer() {
        assert_eq!(has_found(&answer(&ID, 0, 4), ID), Some(true));
        assert_eq!(has_found(&answer(&ID, 0, 0), ID), Some(false), "no address");
        assert_eq!(has_found(&answer(&ID, 2, 0), ID), Some(false), "a failure");
        assert_eq!(
            has_found(&answer(&ID, 3, 0), ID),
            Some(false),
            "no such name"
        );
        assert_eq!(
            has_found(&answer(&[7, 8], 0, 4), ID),
            None,
            "another answer"
        );
        assert_eq!(has_found(&question(ID, "test").unwrap(), ID), None);
        let mut dice = Dice::new();
        for _ in 0..rounds(20_000) {
            let mut message = answer(&ID, 0, 4);
            dice.damage(&mut message);
            has_found(&message, ID);
        }
    }

    /// A name server on this computer that gives every question this result. Without one it
    /// is silent.
    fn server(result: Option<u8>) -> SocketAddr {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let address = socket.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut question = [0; 100];
            while let Ok((_, from)) = socket.recv_from(&mut question) {
                if let Some(result) = result {
                    let answer = answer(&question[..2], result, u8::from(result == 0));
                    socket.send_to(&answer, from).unwrap();
                }
            }
        });
        address
    }

    fn look_up(results: &[Option<u8>]) -> Result<(), Fault> {
        let servers = results.iter().map(|result| server(*result));
        super::look_up(&servers.collect::<Vec<_>>(), "time.lumo.test")
    }

    #[test]
    fn one_good_name_server_is_enough() {
        let start = Instant::now();
        assert_eq!(look_up(&[Some(0)]), Ok(()));
        assert_eq!(look_up(&[None, Some(2), Some(0)]), Ok(()));
        assert_eq!(look_up(&[Some(2), Some(3)]), Err(Fault::NotFound));
        assert_eq!(look_up(&[]), Err(Fault::Missing));
        assert!(start.elapsed() < PAUSE, "nobody waits for the silent one");
    }

    #[test]
    fn a_silent_name_server_gets_some_time() {
        let start = Instant::now();
        assert_eq!(look_up(&[None]), Err(Fault::Silent));
        assert!(start.elapsed() >= PAUSE * ATTEMPTS);
    }

    #[test]
    fn an_answer_counts_more_than_silence() {
        assert_eq!(look_up(&[None, Some(2)]), Err(Fault::NotFound));
    }

    #[test]
    fn the_first_broken_part_ends_the_way() {
        let line = |reach: Reach| Value::Object(reach.fields()).to_string();
        let running = Reach::Testing(Part::Names);
        assert_eq!(line(running), r#"{"running":true,"router":"works"}"#);
        let broken = Reach::Broken(Part::Names, Fault::NotFound);
        let expected = r#"{"running":false,"router":"works","names":"not found"}"#;
        assert_eq!(line(broken), expected);
        let expected = r#"{"running":false,"router":"works","names":"works","internet":"works"}"#;
        assert_eq!(line(Reach::Everything), expected);
        let way = Way {
            index: 0,
            hardware: [2; 6],
            own: [192, 0, 2, 7].into(),
            router: None,
            names: Vec::new(),
            far: "time.lumo.test".into(),
        };
        let mut parts = Vec::new();
        let reach = way.walk(|part| parts.push(part));
        assert_eq!(reach, Reach::Broken(Part::Router, Fault::Missing));
        assert_eq!(parts, [Part::Router]);
    }
}
