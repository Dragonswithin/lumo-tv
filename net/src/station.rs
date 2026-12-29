// SPDX-License-Identifier: GPL-2.0-or-later
//! Decides in which radio network the TV is, and brings it there.
//!
//! `Station` looks for the known networks, joins the best one (`choice`) and starts again
//! when that is gone. A network that somebody wants to join comes first. It becomes a
//! known one only after it has worked, and otherwise everything stays as it was.
//!
//! `Station` never waits. The caller passes on what the radio says and calls `tick` when
//! `next` is reached. Everything that the radio does goes through `Air`. An error comes
//! back only if the radio is gone. Then the caller starts with a new one.
use crate::choice::{Attempt, choose};
use crate::handshake::{Action, GroupKey, Handshake, ManagementKey, Nonce};
use crate::link::Hardware;
use crate::network::{Network, Security};
use crate::order::{Failure, Outcome, State};
use crate::radio::Event;
use crate::store::{Known, Store};
use std::collections::VecDeque;
use std::io::{Error, ErrorKind, Result};
use std::mem::take;
use std::time::{Duration, Instant};

/// How long the radio and the access point can take.
const SEARCH: Duration = Duration::from_secs(15);
const CONNECT: Duration = Duration::from_secs(10);
const EXCHANGE: Duration = Duration::from_secs(10);
const CANCEL: Duration = Duration::from_secs(3);
/// Between two connections, the events of the old one arrive.
const CHANGE: Duration = Duration::from_millis(500);
/// The pauses between searches while no known network can be joined.
const PAUSES: [u64; 5] = [5, 10, 20, 40, 60];
/// Results can be used this long without a new search.
const FRESH: Duration = Duration::from_secs(20);
/// The radio takes ten names in one search, and the first one stands for everybody.
const HIDDEN: usize = 9;
/// The messages about keys that can arrive before the news of the connection.
const EARLY: usize = 4;

/// The radio, as far as a station needs it.
pub trait Air {
    /// Look for all networks, and for those that hide these names. An event tells when
    /// that is over. `ResourceBusy` means that a search is running already.
    fn search(&mut self, hidden: &[&[u8]]) -> Result<()>;
    /// What the last searches have found.
    fn networks(&mut self) -> Result<Vec<Network>>;
    /// Begin to connect to an access point. An event tells how it went.
    fn connect(&mut self, network: &Network, name: &[u8]) -> Result<()>;
    /// Leave the network, if there is one.
    fn disconnect(&mut self) -> Result<()>;
    /// Send a message about keys.
    fn send(&mut self, to: Hardware, message: &[u8]) -> Result<()>;
    /// Encrypt the packets between the TV and the access point.
    fn set_pair_key(&mut self, point: Hardware, key: &[u8; 16]) -> Result<()>;
    /// Open the packets to everybody. The length of the key tells the kind.
    fn set_group_key(&mut self, key: &GroupKey) -> Result<()>;
    /// Check the management packets to everybody.
    fn set_management_key(&mut self, key: &ManagementKey) -> Result<()>;
    /// Let all packets pass after the keys are in place.
    fn authorize(&mut self, point: Hardware);
    /// How strong the access point is received now, in dBm.
    fn signal(&mut self, point: Hardware) -> Option<i32>;
    /// A number for one exchange of keys.
    fn random(&mut self) -> Result<Nonce>;
}

/// Something for the rest of the program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// The state or the list of known networks is different.
    Changed,
    /// A search is over.
    Found(Vec<Network>),
    /// How the order of this client has ended, with the word of the order.
    Answer(u64, &'static str, Outcome),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Do the next thing at this time, if there is one.
    Rest(Option<Instant>),
    /// The radio is connecting, at most until then.
    Connect(Instant),
    /// The same, but nobody wants that connection any more. A driver that is interrupted
    /// here can miss the result of the next connection, so it may finish this one.
    Cancel(Instant),
    /// The keys are missing. If the radio has only changed to another access point, `old`
    /// is the one before, and for everybody else the TV is still in the network.
    Exchange {
        end: Instant,
        old: Option<Hardware>,
    },
    Joined,
}

pub struct Station<A> {
    air: A,
    own: Hardware,
    store: Store,
    phase: Phase,
    /// What the radio is trying or has joined, as long as somebody wants that.
    current: Option<Attempt>,
    /// It goes on after joining, because the access point changes keys from time to time.
    handshake: Option<Handshake>,
    /// Messages about keys that came too early.
    early: VecDeque<(Hardware, Vec<u8>)>,
    /// What to try next.
    attempts: VecDeque<Attempt>,
    /// The network that a client wants to join.
    wanted: Option<(u64, Known)>,
    /// A search is running, at most until then.
    search: Option<Instant>,
    /// The clients that wait for a search.
    asked: Vec<u64>,
    found: Vec<Network>,
    found_at: Option<Instant>,
    failed: Option<(Vec<u8>, Failure)>,
    pauses: usize,
    reports: Vec<Report>,
}

/// Is the radio gone? All other errors belong to one request.
fn is_gone(error: &Error) -> bool {
    let codes = [libc::ENODEV, libc::ENXIO, libc::ENETDOWN];
    error
        .raw_os_error()
        .is_some_and(|code| codes.contains(&code))
}

impl<A: Air> Station<A> {
    /// Begin with a radio that is in no network. `own` is its hardware address.
    pub fn new(air: A, own: Hardware, store: Store, now: Instant) -> Self {
        let mut station = Self {
            air,
            own,
            store,
            phase: Phase::Rest(None),
            current: None,
            handshake: None,
            early: VecDeque::new(),
            attempts: VecDeque::new(),
            wanted: None,
            search: None,
            asked: Vec::new(),
            found: Vec::new(),
            found_at: None,
            failed: None,
            pauses: 0,
            reports: Vec::new(),
        };
        station.rest(now);
        station
    }

    pub fn air(&self) -> &A {
        &self.air
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Everything that has happened since the last call.
    pub fn reports(&mut self) -> Vec<Report> {
        take(&mut self.reports)
    }

    pub fn state(&mut self) -> State {
        let Some(Attempt { network, known }) = &self.current else {
            return match self.store.radio() {
                true => State::Alone(self.failed.clone()),
                false => State::Off,
            };
        };
        let name = known.name.clone();
        let point = match self.phase {
            Phase::Joined => network.point,
            Phase::Exchange { old: Some(old), .. } => old,
            _ => return State::Joining(name),
        };
        State::Joined {
            name,
            point,
            frequency: network.frequency,
            signal: self.air.signal(point).unwrap_or(network.signal),
            security: network.security,
        }
    }

    /// When `tick` has something to do.
    pub fn next(&self) -> Option<Instant> {
        let phase = match self.phase {
            Phase::Rest(time) => time,
            Phase::Connect(end) | Phase::Cancel(end) | Phase::Exchange { end, .. } => Some(end),
            Phase::Joined => None,
        };
        [phase, self.search].into_iter().flatten().min()
    }

    pub fn tick(&mut self, now: Instant) -> Result<()> {
        if self.search.is_some_and(|end| end <= now) {
            self.event(Event::NotFound, now)?;
        }
        match self.phase {
            Phase::Rest(Some(time)) if time <= now => match self.attempts.pop_front() {
                Some(attempt) => self.connect(attempt, now),
                None => self.start_search(now),
            },
            Phase::Connect(end) | Phase::Exchange { end, .. } if end <= now => {
                self.fail(Failure::NoAnswer, now)
            }
            Phase::Cancel(end) if end <= now => self.cut(now),
            _ => Ok(()),
        }
    }

    /// Look for networks because a client wants to see them.
    pub fn search(&mut self, client: u64, now: Instant) -> Result<()> {
        self.asked.push(client);
        if !self.store.radio() {
            self.answer_searches(&Err(Failure::NoRadio));
        }
        self.search_if_asked(now)
    }

    /// Can the radio look for networks now? Most cannot do that while they connect.
    fn is_free(&self) -> bool {
        matches!(self.phase, Phase::Rest(_) | Phase::Joined)
    }

    fn search_if_asked(&mut self, now: Instant) -> Result<()> {
        if self.asked.is_empty() || !self.is_free() || self.search.is_some() {
            return Ok(());
        }
        self.start_search(now)
    }

    /// Join a network that perhaps is not known yet. The last order counts.
    pub fn join(&mut self, client: u64, known: Known, now: Instant) -> Result<()> {
        if let Some((earlier, _)) = self.wanted.take() {
            self.answer_join(earlier, Err(Failure::Replaced));
        }
        let there = self.phase == Phase::Joined && self.is_current(&known);
        if there || !self.store.radio() {
            self.answer_join(client, there.then_some(()).ok_or(Failure::NoRadio));
            return Ok(());
        }
        self.wanted = Some((client, known));
        let fresh = self.found_at.is_some_and(|time| now - time < FRESH);
        if self.search.is_some() {
            Ok(())
        } else if fresh && !self.choose().is_empty() {
            self.change(now)
        } else if self.is_free() {
            self.start_search(now)
        } else {
            self.leave(now)
        }
    }

    /// Forget a network, and leave it. The answer is whether it was known.
    pub fn forget(&mut self, name: &[u8], now: Instant) -> Result<bool> {
        let known = self.store.remove(name).unwrap_or_else(|e| {
            eprintln!("known networks: {e}");
            true
        });
        self.failed.take_if(|(failed, _)| failed == name);
        self.attempts.retain(|attempt| attempt.known.name != name);
        self.reports.push(Report::Changed);
        if self.current.as_ref().is_some_and(|c| c.known.name == name) {
            self.leave(now)?;
        }
        Ok(known)
    }

    /// Switch the radio on or off. While it is off, it is in no network and looks for none.
    pub fn switch(&mut self, on: bool, now: Instant) -> Result<()> {
        if on == self.store.radio() {
            return Ok(());
        }
        if let Err(e) = self.store.set_radio(on) {
            eprintln!("known networks: {e}");
        }
        self.failed = None;
        self.refuse_all();
        self.leave(now)
    }

    /// Tell all waiting clients that there is no radio any more.
    fn refuse_all(&mut self) {
        self.answer_searches(&Err(Failure::NoRadio));
        if let Some((client, _)) = self.wanted.take() {
            self.answer_join(client, Err(Failure::NoRadio));
        }
    }

    /// The radio is gone. These are the last reports.
    pub fn end(mut self) -> Vec<Report> {
        self.refuse_all();
        self.reports.retain(|report| *report != Report::Changed);
        self.reports
    }

    fn is_current(&self, known: &Known) -> bool {
        self.current.as_ref().is_some_and(|c| c.known == *known)
    }

    fn answer_join(&mut self, client: u64, outcome: Outcome) {
        self.reports.push(Report::Answer(client, "join", outcome));
    }

    /// Tell all clients that wait for a search how it went.
    fn answer_searches(&mut self, outcome: &Outcome) {
        for client in take(&mut self.asked) {
            let answer = Report::Answer(client, "scan", outcome.clone());
            self.reports.push(answer);
        }
    }

    /// End the connection and begin again.
    fn leave(&mut self, now: Instant) -> Result<()> {
        self.attempts.clear();
        self.pauses = 0;
        self.give_up(now)
    }

    /// End the connection as soon as the radio is ready for that, and go on.
    fn give_up(&mut self, now: Instant) -> Result<()> {
        let end = match self.phase {
            Phase::Connect(end) => end.min(now + CANCEL),
            Phase::Cancel(end) => end,
            _ => return self.cut(now),
        };
        self.rest(now);
        self.phase = Phase::Cancel(end);
        Ok(())
    }

    /// End the connection now, and go on a little later.
    fn cut(&mut self, now: Instant) -> Result<()> {
        self.rest(now + CHANGE);
        self.air.disconnect().or_else(|e| match is_gone(&e) {
            true => Err(e),
            false => Ok(()),
        })
    }

    /// Be in no network, and do the next thing at this time if there is one.
    fn rest(&mut self, time: Instant) {
        let work = !self.attempts.is_empty()
            || !self.asked.is_empty()
            || self.wanted.is_some()
            || !self.store.networks().is_empty();
        self.phase = Phase::Rest((work && self.store.radio()).then_some(time));
        self.current = None;
        self.handshake = None;
        self.reports.push(Report::Changed);
    }

    fn start_search(&mut self, now: Instant) -> Result<()> {
        let wanted = self.wanted.iter().map(|(_, known)| known);
        let known = wanted.chain(self.store.networks());
        let hidden = known.filter(|known| known.hidden).take(HIDDEN);
        let hidden: Vec<_> = hidden.map(|known| known.name.as_slice()).collect();
        // The results of a search that runs already are as good.
        let done = self.air.search(&hidden).or_else(|e| match e.kind() {
            ErrorKind::ResourceBusy => Ok(()),
            _ => Err(e),
        });
        if let Err(e) = done {
            if is_gone(&e) {
                return Err(e);
            }
            let failure = Failure::Other(e.to_string());
            self.answer_searches(&Err(failure.clone()));
            return self.go_on(Some(failure), now);
        }
        self.search = Some(now + SEARCH);
        if let Phase::Rest(time) = &mut self.phase {
            *time = None;
        }
        Ok(())
    }

    fn choose(&self) -> VecDeque<Attempt> {
        match &self.wanted {
            Some((_, wanted)) => choose(&self.found, std::slice::from_ref(wanted)),
            None => choose(&self.found, self.store.networks()),
        }
    }

    /// Leave the network and try the best ones of the last search.
    fn change(&mut self, now: Instant) -> Result<()> {
        self.attempts = self.choose();
        if let Phase::Rest(_) = self.phase {
            self.rest(now);
            return Ok(());
        }
        self.give_up(now)
    }

    /// A search is over.
    fn use_results(&mut self, now: Instant) -> Result<()> {
        self.reports.push(Report::Found(self.found.clone()));
        self.answer_searches(&Ok(()));
        let idle = self.current.is_none() && self.store.radio();
        if !idle && self.wanted.is_none() {
            return Ok(());
        }
        if !self.choose().is_empty() {
            return self.change(now);
        }
        let failure = self.wanted.as_ref().map(|(_, wanted)| {
            match self.found.iter().any(|n| n.name == wanted.name) {
                true => Failure::Protection,
                false => Failure::NotFound,
            }
        });
        self.go_on(failure, now)
    }

    fn connect(&mut self, attempt: Attempt, now: Instant) -> Result<()> {
        let done = self.air.connect(&attempt.network, &attempt.known.name);
        self.early.clear();
        self.current = Some(attempt);
        self.phase = Phase::Connect(now + CONNECT);
        self.reports.push(Report::Changed);
        done.or_else(|e| self.fail(Failure::Other(e.to_string()), now))
    }

    /// The attempt has failed. Try the next one.
    fn fail(&mut self, mut failure: Failure, now: Instant) -> Result<()> {
        let answered = self.handshake.as_ref().is_some_and(Handshake::has_answered);
        if let Some(current) = self.current.take() {
            let name = current.known.name;
            if answered && failure != Failure::Contradiction {
                // All access points of the network have the same passphrase.
                failure = Failure::WrongPassphrase;
                self.attempts.retain(|next| next.known.name != name);
            }
            self.failed = Some((name, failure));
        }
        self.cut(now)?;
        self.go_on(None, now)
    }

    /// Try the next network, or wait for a while. `failure` belongs to a wanted network
    /// for which nothing could be tried.
    fn go_on(&mut self, failure: Option<Failure>, now: Instant) -> Result<()> {
        let resting = self.current.is_none();
        if self.search.is_some() {
            // Its results decide.
        } else if !self.attempts.is_empty() {
            self.rest(now + CHANGE);
        } else if let Some((client, wanted)) = self.wanted.take() {
            let tried = self.failed.take_if(|(name, _)| *name == wanted.name);
            let failure = failure.or(tried.map(|(_, failure)| failure));
            self.answer_join(client, Err(failure.unwrap_or(Failure::NoAnswer)));
            // Back to the known networks, if the TV has left one for this.
            if resting {
                self.rest(now + CHANGE);
            }
        } else if resting {
            let pause = PAUSES[self.pauses.min(PAUSES.len() - 1)];
            self.pauses += 1;
            self.rest(now + Duration::from_secs(pause));
        }
        Ok(())
    }

    /// React to something that the radio has noticed.
    pub fn event(&mut self, event: Event, now: Instant) -> Result<()> {
        match event {
            Event::Found | Event::NotFound => {
                if self.search.take().is_some() {
                    self.found = self.air.networks()?;
                    self.found_at = (event == Event::Found).then_some(now);
                    self.use_results(now)?;
                }
            }
            Event::Connected { .. } | Event::Refused(_)
                if matches!(self.phase, Phase::Cancel(_)) =>
            {
                self.cut(now)?;
            }
            Event::Connected { point, wish } => {
                if let Phase::Connect(_) = self.phase {
                    self.exchange(point, wish, None, now)?;
                }
            }
            Event::Moved { point, wish } => match self.phase {
                Phase::Joined => {
                    let old = self.current.as_ref().map(|c| c.network.point);
                    self.exchange(point, wish, old, now)?;
                }
                Phase::Exchange { old, .. } => self.exchange(point, wish, old, now)?,
                _ => {}
            },
            Event::Refused(status) => {
                if let Phase::Connect(_) = self.phase {
                    // The drivers say 1 for all that they cannot explain. Mostly nobody
                    // has answered.
                    let failure = match status {
                        1 => Failure::NoAnswer,
                        _ => Failure::Refused(status),
                    };
                    self.fail(failure, now)?;
                }
            }
            Event::Gone(reason) => match self.phase {
                Phase::Exchange { .. } => self.fail(Failure::Refused(reason), now)?,
                Phase::Joined => self.leave(now)?,
                // This belongs to the connection before.
                Phase::Rest(_) | Phase::Connect(_) | Phase::Cancel(_) => {}
            },
        }
        self.search_if_asked(now)
    }

    /// The radio is connected to an access point. Now the keys are missing, unless the
    /// network is open. `sent` is what the radio has asked for.
    fn exchange(
        &mut self,
        point: Hardware,
        sent: Option<Vec<u8>>,
        old: Option<Hardware>,
        now: Instant,
    ) -> Result<()> {
        let Some(current) = &mut self.current else {
            return Ok(());
        };
        if point != current.network.point {
            // It is another access point than expected. What does this one announce?
            let networks = self.air.networks()?;
            if let Some(network) = networks.into_iter().find(|n| n.point == point) {
                current.network = network;
            }
            current.network.point = point;
        }
        let network = &current.network;
        let open = network.security == Security::Open;
        match (
            current.known.key,
            network.security.wish(),
            &network.protection,
        ) {
            (None, None, _) if open => return self.finish(),
            (Some(key), Some(wish), Some(announced)) => {
                let (wish, nonce) = (sent.unwrap_or(wish), self.air.random()?);
                let announced = announced.clone();
                let handshake = Handshake::new(key, self.own, point, wish, announced, nonce);
                self.handshake = Some(handshake);
            }
            _ => return self.fail(Failure::Protection, now),
        }
        let end = now + EXCHANGE;
        self.phase = Phase::Exchange { end, old };
        self.reports.push(Report::Changed);
        for (from, message) in take(&mut self.early) {
            self.message(from, &message, now)?;
        }
        Ok(())
    }

    /// The TV is in the network.
    fn finish(&mut self) -> Result<()> {
        self.phase = Phase::Joined;
        self.attempts.clear();
        self.failed = None;
        self.pauses = 0;
        let is_wanted = |(_, known): &(u64, Known)| self.is_current(known);
        let wanted = match self.wanted.as_ref().is_some_and(is_wanted) {
            true => self.wanted.take(),
            false => None,
        };
        let client = wanted.map(|(client, known)| {
            // Without a memory the network still works until the TV is switched off.
            if let Err(e) = self.store.add(known) {
                eprintln!("known networks: {e}");
            }
            client
        });
        self.reports.push(Report::Changed);
        if let Some(client) = client {
            self.answer_join(client, Ok(()));
        }
        Ok(())
    }

    /// Read a message about keys.
    pub fn message(&mut self, from: Hardware, message: &[u8], now: Instant) -> Result<()> {
        let expected = self
            .current
            .as_ref()
            .is_some_and(|c| c.network.point == from);
        let connected = matches!(self.phase, Phase::Joined | Phase::Exchange { .. });
        if !(expected && connected) {
            self.early.push_back((from, message.to_vec()));
            if self.early.len() > EARLY {
                self.early.pop_front();
            }
            return Ok(());
        }
        let fresh = self.air.random()?;
        let actions = self.handshake.as_mut().map(|h| h.take(message, fresh));
        for action in actions.unwrap_or_default() {
            let done = match action {
                Action::Send(answer) => self.air.send(from, &answer),
                Action::UsePairKey(key) => self.air.set_pair_key(from, &key),
                Action::UseGroupKey(key) => self.air.set_group_key(&key),
                Action::UseManagementKey(key) => self.air.set_management_key(&key),
                Action::Joined => {
                    self.air.authorize(from);
                    if self.phase != Phase::Joined {
                        self.finish()?;
                    }
                    Ok(())
                }
                Action::Leave => return self.fail(Failure::Contradiction, now),
            };
            if let Err(e) = done {
                return self.fail(Failure::Other(e.to_string()), now);
            }
        }
        self.search_if_asked(now)
    }
}
