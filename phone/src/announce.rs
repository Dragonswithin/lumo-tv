// SPDX-License-Identifier: GPL-2.0-or-later
//! Lets programs in the home network find this TV.
//!
//! `responder` decides what there is to say, and the socket for it is here. The address
//! comes from `lumo-net`, which says at once when it is different. The base knows the name
//! of the TV and does not say when somebody changes it, so this asks from time to time.
//! Until both are known, nobody hears of the TV.
//!
//! If `lumo-net` ends, the TV keeps its address, so the last one counts until the program
//! is back.
use crate::device::MODEL;
use crate::dns::{self, Message};
use crate::responder::{Responder, Service};
use crate::system::group_socket;
use lumo_line::client::listen;
use lumo_line::lines::Lines;
use serde_json::Value;
use std::io::{ErrorKind, Result};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Everybody in a home network who speaks multicast DNS.
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
pub const PORT: u16 = 5353;
/// How long to wait before trying again, and before asking whether the name is the same.
const SOON: Duration = Duration::from_secs(1);
const SOMETIMES: Duration = Duration::from_secs(10);
/// So many messages are looked at before the phones have their turn.
const MOST: usize = 8;

/// The TV's address and the size of its network.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    address: Ipv4Addr,
    size: u32,
}

impl Place {
    /// Read the address from the state of `lumo-net`.
    fn read(state: &Value) -> Option<Self> {
        let used = &state[state["used"].as_str()?];
        let (address, size) = used["address"].as_str()?.split_once('/')?;
        Some(Self {
            address: address.parse().ok()?,
            size: size.parse().ok().filter(|size| *size <= 32)?,
        })
    }

    fn is_near(&self, other: Ipv4Addr) -> bool {
        let different = u32::from(self.address) ^ u32::from(other);
        different.checked_shr(32 - self.size).unwrap_or(0) == 0
    }
}

/// The TV in one network under one name.
struct Voice {
    socket: UdpSocket,
    group: SocketAddr,
    place: Place,
    responder: Responder,
}

impl Voice {
    /// Read what has come in, and answer those who want an answer for themselves.
    fn hear(&mut self, now: Instant) {
        let mut buffer = [0; dns::LONGEST];
        for _ in 0..MOST {
            let (length, sender) = match self.socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return,
                Err(_) => continue,
            };
            let is_near = match sender {
                SocketAddr::V4(sender) => self.place.is_near(*sender.ip()),
                SocketAddr::V6(_) => false,
            };
            let Some(message) = Message::read(&buffer[..length]).filter(|_| is_near) else {
                continue;
            };
            let is_single = sender.port() != self.group.port();
            if let Some(answer) = self.responder.hear(&message, is_single, now) {
                self.say(&answer, sender);
            }
        }
    }

    /// What is lost here is as good as lost on its way, and nobody relies on one message.
    fn say(&self, message: &Message, to: SocketAddr) {
        let _ = self.socket.send_to(&message.write(), to);
    }

    fn end(&self) {
        if let Some(message) = self.responder.end() {
            self.say(&message, self.group);
        }
    }
}

pub struct Options {
    /// The folder with the socket of `lumo-net`.
    pub net: PathBuf,
    /// The TV's name in the network, without `.local`.
    pub host: String,
    /// The port that phones use.
    pub port: u16,
    /// The port for the announcement.
    pub own_port: u16,
}

pub struct Announcement {
    options: Options,
    news: Option<Lines>,
    /// When to look for `lumo-net` if it does not run.
    look: Instant,
    place: Option<Place>,
    name: Option<String>,
    /// When to ask for the name.
    ask: Instant,
    voice: Option<Voice>,
    /// For pauses that are not the same for all TVs.
    chance: u32,
}

impl Announcement {
    pub fn new(options: Options, chance: u32, now: Instant) -> Self {
        Self {
            options,
            news: None,
            look: now,
            place: None,
            name: None,
            ask: now,
            voice: None,
            chance,
        }
    }

    /// The files to wait for.
    pub fn files(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        let news = self.news.iter().map(AsFd::as_fd);
        news.chain(self.voice.iter().map(|voice| voice.socket.as_fd()))
    }

    /// When there is something to do even if nothing comes in.
    pub fn deadline(&self) -> Option<Instant> {
        let look = self.news.is_none().then_some(self.look);
        let voice = self
            .voice
            .as_ref()
            .and_then(|voice| voice.responder.deadline());
        [look, Some(self.ask), voice].into_iter().flatten().min()
    }

    /// `name` asks the base for the TV's name.
    pub fn go_on(&mut self, now: Instant, name: impl FnOnce() -> Option<String>) {
        self.listen(now);
        if self.ask <= now {
            let name = name();
            // The base may have taken its time.
            self.ask = Instant::now() + if name.is_some() { SOMETIMES } else { SOON };
            self.name = name.or(self.name.take());
        }
        if let Err(e) = self.follow(now) {
            eprintln!("announcement: {e}");
            // Perhaps the address is gone already. Then `lumo-net` has a new state.
            (self.news, self.place, self.look) = (None, None, now + SOON);
        }
        let Some(voice) = &mut self.voice else {
            return;
        };
        voice.hear(now);
        for message in voice.responder.tick(now) {
            voice.say(&message, voice.group);
        }
    }

    /// Hear from `lumo-net` which address the TV has.
    fn listen(&mut self, now: Instant) {
        if self.news.is_none() && self.look <= now {
            self.news = listen(&self.options.net).ok();
            self.look = now + SOON;
        }
        let Some(news) = &mut self.news else {
            return;
        };
        let lines = news.take().into_iter();
        let mut lines = lines.filter_map(|line| serde_json::from_str::<Value>(&line).ok());
        if let Some(line) = lines.rfind(|line| !line["state"].is_null()) {
            self.place = Place::read(&line["state"]);
        }
        if news.is_over() {
            self.news = None;
        }
    }

    /// Say goodbye and begin again if the address or the name is different.
    fn follow(&mut self, now: Instant) -> Result<()> {
        let service = self
            .place
            .zip(self.name.as_ref())
            .map(|(place, name)| Service {
                title: name.clone(),
                host: self.options.host.clone(),
                address: place.address,
                port: self.options.port,
                fields: vec![
                    "dt=0".into(),
                    format!("mdl={MODEL}"),
                    format!("name={name}"),
                ],
            });
        if self.voice.as_ref().map(|voice| &voice.responder.service) == service.as_ref() {
            // The network can have another size around the same address.
            if let Some((voice, place)) = self.voice.as_mut().zip(self.place) {
                voice.place = place;
            }
            return Ok(());
        }
        self.end();
        if let Some((place, service)) = self.place.zip(service) {
            let port = self.options.own_port;
            self.chance = self.chance.wrapping_add(1);
            self.voice = Some(Voice {
                socket: group_socket(GROUP, port, place.address)?,
                group: (GROUP, port).into(),
                place,
                responder: Responder::new(service, self.chance, now),
            });
        }
        Ok(())
    }

    /// Tell everybody that the TV goes.
    pub fn end(&mut self) {
        if let Some(voice) = self.voice.take() {
            voice.end();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dns::{ADDRESS, ANY, Name, PLACE, POINTER, Question, TEXT};
    use crate::store::tests::Scratch;
    use lumo_line::server::Server;
    use serde_json::json;

    const HERE: Ipv4Addr = Ipv4Addr::LOCALHOST;

    /// A TV whose network ends in this computer.
    struct Lab {
        net: Server,
        state: Value,
        name: Option<&'static str>,
        announcement: Announcement,
        /// A program that hears everything.
        ear: UdpSocket,
        port: u16,
        /// How often somebody has connected to `lumo-net`.
        clients: usize,
        scratch: Scratch,
    }

    impl Lab {
        fn new(name: &str) -> Self {
            let scratch = Scratch::new(name);
            let _ = scratch.folder();
            let net = Server::open(scratch.path()).unwrap();
            let free = UdpSocket::bind((HERE, 0)).unwrap();
            let port = free.local_addr().unwrap().port();
            drop(free);
            let options = Options {
                net: scratch.path().into(),
                host: "lumo-tv-1".into(),
                port: 7345,
                own_port: port,
            };
            Self {
                net,
                state: json!({"used": "cable", "cable": {"address": "127.0.0.1/8"}}),
                name: Some("Küche"),
                announcement: Announcement::new(options, 5, Instant::now()),
                ear: group_socket([224, 0, 0, 251].into(), port, HERE).unwrap(),
                port,
                clients: 0,
                scratch,
            }
        }

        fn say_state(&mut self) {
            self.net
                .say_to_all(&json!({"state": self.state}).to_string());
        }

        /// Let the TV work until somebody hears an answer, for a short time.
        fn hear(&mut self, ear: &UdpSocket) -> Option<Message> {
            let end = Instant::now() + Duration::from_millis(1500);
            let mut buffer = [0; dns::LONGEST];
            while Instant::now() < end {
                for client in self.net.news().clients {
                    self.clients += 1;
                    let state = json!({"state": self.state}).to_string();
                    self.net.say(client, &state);
                }
                let name = || self.name.map(Into::into);
                self.announcement.go_on(Instant::now(), name);
                while let Ok((length, _)) = ear.recv_from(&mut buffer) {
                    let message = Message::read(&buffer[..length]).unwrap();
                    if message.is_answer {
                        return Some(message);
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            None
        }

        fn hear_all(&mut self) -> Option<Message> {
            let ear = self.ear.try_clone().unwrap();
            self.hear(&ear)
        }
    }

    #[test]
    fn everybody_hears_of_the_tv_as_long_as_it_is_there() {
        let mut lab = Lab::new("announce-all");
        let told = lab.hear_all().unwrap();
        let [service, place, text, address, _] = &told.answers[..] else {
            panic!("{told:?}");
        };
        let title = Name::new(&["Küche", "_viziocast", "_tcp", "local"]);
        assert_eq!((service.kind, &service.data), (POINTER, &title.bytes()));
        assert_eq!((place.kind, &place.data[4..6]), (PLACE, &[0x1c, 0xb1][..]));
        let fields = "\u{4}dt=0\u{a}mdl=M60-D1\u{b}name=Küche";
        assert_eq!((text.kind, &text.data[..]), (TEXT, fields.as_bytes()));
        assert_eq!(
            (address.kind, &address.data[..]),
            (ADDRESS, &[127, 0, 0, 1][..])
        );
        // Another name: the old one is taken back first.
        lab.name = Some("Bad");
        lab.announcement.ask = Instant::now();
        let end = lab.hear_all().unwrap();
        assert_eq!(
            (end.answers[0].life, &end.answers[0].data),
            (0, &title.bytes())
        );
        let told = lab.hear_all().unwrap();
        assert_eq!(
            told.answers[1].name,
            Name::new(&["Bad", "_viziocast", "_tcp", "local"])
        );
        // The cable is out.
        lab.state = json!({"used": null, "cable": {"link": false}});
        lab.say_state();
        assert_eq!(lab.hear_all().unwrap().answers[0].life, 0);
        assert_eq!(lab.hear_all(), None);
        lab.state = json!({"used": "radio", "radio": {"address": "127.0.0.1/8"}});
        lab.say_state();
        assert!(lab.hear_all().unwrap().answers[0].life > 0);
        lab.announcement.end();
        assert_eq!(lab.hear_all().unwrap().answers[0].life, 0);
        assert_eq!(lab.clients, 1);
    }

    #[test]
    fn the_program_sleeps_while_nothing_happens() {
        let mut lab = Lab::new("announce-sleep");
        lab.hear_all().unwrap();
        let now = Instant::now();
        lab.announcement.look = now;
        assert!(lab.announcement.deadline().unwrap() > now);
        // Without `lumo-net` it wakes up to look for it.
        lab.net = Server::open(lab.scratch.path()).unwrap();
        lab.announcement.listen(now);
        assert_eq!(lab.announcement.deadline(), Some(now));
    }

    #[test]
    fn a_program_that_asks_only_once_gets_an_answer() {
        let mut lab = Lab::new("announce-one");
        lab.hear_all().unwrap();
        let single = UdpSocket::bind((HERE, 0)).unwrap();
        single.set_nonblocking(true).unwrap();
        let question = Message {
            id: 9,
            questions: vec![Question {
                name: Name::new(&["_viziocast", "_tcp", "local"]),
                kind: ANY,
                is_private: false,
            }],
            ..Message::default()
        };
        single.send_to(b"rubbish", (HERE, lab.port)).unwrap();
        single.send_to(&question.write(), (HERE, lab.port)).unwrap();
        let answer = lab.hear(&single).unwrap();
        assert_eq!((answer.id, answer.questions), (9, question.questions));
        assert_eq!((answer.answers.len(), answer.additions.len()), (1, 5));
    }

    #[test]
    fn a_network_that_has_grown_is_heard_at_the_same_address() {
        let mut lab = Lab::new("announce-grown");
        lab.state = json!({"used": "cable", "cable": {"address": "127.0.0.1/31"}});
        lab.hear_all().unwrap();
        let single = UdpSocket::bind(("127.0.0.2", 0)).unwrap();
        single.set_nonblocking(true).unwrap();
        let question = Message {
            questions: vec![Question {
                name: Name::new(&["_viziocast", "_tcp", "local"]),
                kind: ANY,
                is_private: false,
            }],
            ..Message::default()
        };
        single.send_to(&question.write(), (HERE, lab.port)).unwrap();
        assert_eq!(lab.hear(&single), None);
        lab.state = json!({"used": "cable", "cable": {"address": "127.0.0.1/8"}});
        lab.say_state();
        single.send_to(&question.write(), (HERE, lab.port)).unwrap();
        assert!(lab.hear(&single).is_some());
    }

    #[test]
    fn nobody_hears_of_a_tv_without_a_name_or_an_address() {
        let mut lab = Lab::new("announce-nothing");
        lab.name = None;
        assert_eq!(lab.hear_all(), None);
        lab.name = Some("TV");
        assert!(lab.hear_all().is_some());
        // The TV has kept its address, and `lumo-net` is back a little later.
        lab.net = Server::open(lab.scratch.path()).unwrap();
        lab.name = None;
        lab.announcement.ask = Instant::now();
        while lab.hear_all().is_some() {}
        assert!(lab.announcement.voice.is_some() && lab.announcement.news.is_some());
    }

    #[test]
    fn a_network_has_a_size() {
        let place = |text: &str| Place::read(&json!({"used": "cable", "cable": {"address": text}}));
        let near = |text: &str, other: [u8; 4]| place(text).unwrap().is_near(other.into());
        assert!(near("10.0.2.15/24", [10, 0, 2, 200]) && !near("10.0.2.15/24", [10, 0, 3, 200]));
        assert!(near("10.0.2.15/20", [10, 0, 3, 200]) && near("10.0.2.15/0", [1, 1, 1, 1]));
        assert!(near("10.0.2.15/32", [10, 0, 2, 15]) && !near("10.0.2.15/32", [10, 0, 2, 14]));
        for text in ["10.0.2.15", "10.0.2/24", "10.0.2.15/33", "/", ""] {
            assert!(place(text).is_none(), "{text}");
        }
        assert!(Place::read(&json!({"used": null})).is_none());
    }
}
