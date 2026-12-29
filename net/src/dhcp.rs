// SPDX-License-Identifier: GPL-2.0-or-later
//! Gets an address from the network and keeps it.
//!
//! `Client` is only the conversation. It decides what to say and when, and what an
//! answer means. The caller sends what `Client` hands out, passes on what arrives, and
//! calls `tick` when `next` is reached. So the whole conversation runs in a test
//! without a network and without waiting.
//!
//! An address is lent for some time. After half of it the client asks the same server
//! again. After seven eighths it asks everybody. When the time is over, it gives the
//! address up and starts again. A client that already had an address, for example
//! before the cable was pulled, first asks for the same one.
use crate::lease::{Answer, DISCOVER, GRANTED, Lease, OFFER, Question, REFUSED, RELEASE, REQUEST};
use crate::link::Hardware;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

const NOBODY: Ipv4Addr = Ipv4Addr::UNSPECIFIED;

/// The first question can get lost while a switch still wakes up, so the second one
/// follows soon. Each further one waits twice as long, up to `SLOWEST`.
const FIRST_WAIT: Duration = Duration::from_secs(2);
const SLOWEST: Duration = Duration::from_secs(64);
/// How often a request is repeated before the search starts again.
const REQUESTS: u32 = 4;
const EARLIER_REQUESTS: u32 = 2;
/// How soon an unanswered renewal can be repeated.
const RENEW_WAIT: Duration = Duration::from_secs(60);
/// Between a refusal and the next search, so that a confused server cannot keep the
/// client busy.
const AFTER_REFUSAL: Duration = Duration::from_secs(5);

/// A message to send. `to` is `None` for everybody in the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Send {
    pub from: Ipv4Addr,
    pub to: Option<Ipv4Addr>,
    pub message: Vec<u8>,
}

/// What follows from an answer, or from its absence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// The address can be used. The same one comes again after each renewal.
    Got(Lease),
    /// The address must not be used any more.
    Lost,
}

#[derive(Default, Debug)]
pub struct Step {
    pub send: Option<Send>,
    pub change: Option<Change>,
}

enum State {
    /// Ask everybody for an offer.
    Search,
    /// Ask for the address that a server has offered.
    Take { address: Ipv4Addr, server: Ipv4Addr },
    /// Ask for the address of an earlier time. Every server can answer.
    TakeAgain(Ipv4Addr),
    /// `lease` has been lent by `server` at the moment `since`.
    Have {
        lease: Lease,
        server: Ipv4Addr,
        since: Instant,
    },
}

pub struct Client {
    hardware: Hardware,
    host: Option<String>,
    id: u32,
    start: Instant,
    state: State,
    /// How many messages have been sent in this state.
    sent: u32,
    next: Instant,
}

impl Client {
    /// Start now. `earlier` is an address that this interface had before. `random` must
    /// differ from that of other computers in the network.
    pub fn new(
        hardware: Hardware,
        host: Option<String>,
        earlier: Option<Ipv4Addr>,
        random: u32,
        now: Instant,
    ) -> Self {
        Self {
            hardware,
            host,
            id: random,
            start: now,
            state: earlier.map_or(State::Search, State::TakeAgain),
            sent: 0,
            next: now,
        }
    }

    /// When `tick` has something to do.
    pub fn next(&self) -> Instant {
        self.next
    }

    /// Is the client waiting for an answer?
    pub fn is_asking(&self) -> bool {
        self.sent > 0
    }

    fn enter(&mut self, state: State, next: Instant) {
        self.state = state;
        self.sent = 0;
        self.next = next;
    }

    /// Begin a new conversation, so that late answers to the old one have no effect.
    fn restart(&mut self, now: Instant, next: Instant) {
        self.id = self.id.wrapping_add(1);
        self.start = now;
        self.enter(State::Search, next);
    }

    /// Wait longer after each message. Up to a tenth is left to chance, so that all TVs
    /// of a house do not ask at the same moment after a power failure.
    fn pause(&self) -> Duration {
        let wait = FIRST_WAIT * 2u32.pow(self.sent.min(5));
        wait.min(SLOWEST) * (1000 + (self.id ^ (self.sent * 7)) % 100) / 1000
    }

    fn question(&self, kind: u8, own: Ipv4Addr, now: Instant) -> Question<'_> {
        Question {
            kind,
            id: self.id,
            hardware: self.hardware,
            host: self.host.as_deref(),
            own,
            wish: None,
            server: None,
            since: now - self.start,
        }
    }

    /// Do what is due.
    pub fn tick(&mut self, now: Instant) -> Step {
        let mut step = Step::default();
        if now < self.next {
            return step;
        }
        match &self.state {
            State::Take { .. } if self.sent >= REQUESTS => self.restart(now, now),
            State::TakeAgain(_) if self.sent >= EARLIER_REQUESTS => {
                step.change = Some(Change::Lost);
                self.restart(now, now);
            }
            State::Have { lease, since, .. } => {
                if lease.end.is_some_and(|end| now >= *since + end) {
                    step.change = Some(Change::Lost);
                    self.restart(now, now);
                } else if self.sent == 0 {
                    self.id = self.id.wrapping_add(1);
                    self.start = now;
                }
            }
            _ => {}
        }
        let (question, to) = match &self.state {
            State::Search => (self.question(DISCOVER, NOBODY, now), None),
            State::Take { address, server } => {
                let mut question = self.question(REQUEST, NOBODY, now);
                question.wish = Some(*address);
                question.server = Some(*server);
                (question, None)
            }
            State::TakeAgain(address) => {
                let mut question = self.question(REQUEST, NOBODY, now);
                question.wish = Some(*address);
                (question, None)
            }
            State::Have {
                lease,
                server,
                since,
            } => {
                let own = lease.address.address;
                let to = (now < *since + lease.rebind).then_some(*server);
                (self.question(REQUEST, own, now), to)
            }
        };
        let message = question.write();
        let from = question.own;
        step.send = Some(Send { from, to, message });
        self.next = now + self.pause();
        if let State::Have { lease, since, .. } = &self.state {
            let limits = [Some(lease.rebind), lease.end].into_iter().flatten();
            let limit = limits.map(|time| *since + time).find(|time| *time > now);
            let wait = limit.map_or(SLOWEST, |limit| (limit - now) / 2);
            let next = now + wait.max(RENEW_WAIT);
            self.next = limit.map_or(next, |limit| next.min(limit));
        }
        self.sent += 1;
        step
    }

    /// Read a message that has arrived.
    pub fn take(&mut self, message: &[u8], now: Instant) -> Step {
        let mut step = Step::default();
        let answer = Answer::read(message, self.id, self.hardware);
        let Some(answer) = answer.filter(|_| self.is_asking()) else {
            return step;
        };
        let server = answer.server();
        match (&self.state, answer.kind) {
            (State::Search, OFFER) => {
                if let (Some(lease), Some(server)) = (answer.lease(), server) {
                    let address = lease.address.address;
                    self.enter(State::Take { address, server }, now);
                    return self.tick(now);
                }
            }
            (State::Take { server: chosen, .. }, GRANTED | REFUSED) if server != Some(*chosen) => {}
            (State::Take { .. } | State::TakeAgain(_) | State::Have { .. }, GRANTED) => {
                if let (Some(lease), Some(server)) = (answer.lease(), server) {
                    step.change = Some(Change::Got(lease.clone()));
                    let next = now + lease.renew;
                    let since = now;
                    let state = State::Have {
                        lease,
                        server,
                        since,
                    };
                    self.enter(state, next);
                }
            }
            (State::Take { .. }, REFUSED) => self.restart(now, now + AFTER_REFUSAL),
            (State::TakeAgain(_), REFUSED) => {
                step.change = Some(Change::Lost);
                self.restart(now, now);
            }
            (State::Have { .. }, REFUSED) => {
                step.change = Some(Change::Lost);
                self.restart(now, now + AFTER_REFUSAL);
            }
            _ => {}
        }
        step
    }

    /// The message that gives the address back, if there is one. The client must not be
    /// used afterwards.
    pub fn release(&self, now: Instant) -> Option<Send> {
        let State::Have { lease, server, .. } = &self.state else {
            return None;
        };
        let own = lease.address.address;
        let mut question = self.question(RELEASE, own, now);
        question.server = Some(*server);
        Some(Send {
            from: own,
            to: Some(*server),
            message: question.write(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lease::answer;

    const HARDWARE: Hardware = [2, 3, 4, 5, 6, 7];
    const ADDRESS: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 9);
    const ONE: [u8; 4] = [10, 0, 0, 1];
    const OTHER: [u8; 4] = [10, 0, 0, 2];
    /// A lease of 800 seconds: renewed after 400, by everybody after 700.
    const TIME: (u8, &[u8]) = (51, &[0, 0, 3, 32]);

    fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn client(earlier: Option<Ipv4Addr>) -> (Client, Instant) {
        let now = Instant::now();
        (Client::new(HARDWARE, None, earlier, 1000, now), now)
    }

    fn says(step: &Step) -> (u8, Option<Ipv4Addr>) {
        let send = step.send.as_ref().unwrap();
        (send.message[242], send.to)
    }

    fn reply(step: &Step, kind: u8, server: [u8; 4]) -> Vec<u8> {
        let question = &step.send.as_ref().unwrap().message;
        answer(question, kind, ADDRESS, &[(54, &server), TIME])
    }

    /// A client with an address since the returned moment.
    fn with_address() -> (Client, Instant) {
        let (mut client, now) = client(None);
        let step = client.tick(now);
        let step = client.take(&reply(&step, OFFER, ONE), now);
        let step = client.take(&reply(&step, GRANTED, ONE), now);
        assert!(matches!(step.change, Some(Change::Got(_))));
        (client, now)
    }

    #[test]
    fn it_searches_takes_an_offer_and_has_an_address() {
        let (mut client, now) = client(None);
        let step = client.tick(now);
        assert_eq!(says(&step), (DISCOVER, None));
        let step = client.take(&reply(&step, OFFER, ONE), now);
        assert_eq!(says(&step), (REQUEST, None));
        let send = step.send.as_ref().unwrap();
        assert_eq!((send.from, &send.message[12..16]), (NOBODY, &[0; 4][..]));
        // Another server cannot grant what the first one has offered.
        let wrong = client.take(&reply(&step, GRANTED, OTHER), now);
        assert!(wrong.change.is_none() && wrong.send.is_none());
        let step = client.take(&reply(&step, GRANTED, ONE), now);
        let Some(Change::Got(lease)) = step.change else {
            panic!("no address");
        };
        assert_eq!(lease.address.address, ADDRESS);
        assert_eq!(client.next(), now + seconds(400));
        assert!(!client.is_asking());
    }

    #[test]
    fn it_asks_less_and_less_often() {
        let (mut client, mut now) = client(None);
        for wait in [2, 4, 8, 16, 32, 64, 64, 64] {
            assert_eq!(says(&client.tick(now)), (DISCOVER, None));
            assert!(client.tick(now).send.is_none());
            let next = client.next();
            assert!(next >= now + seconds(wait) && next < now + seconds(wait) * 11 / 10);
            now = next;
        }
    }

    #[test]
    fn a_silent_server_is_left_for_a_new_search() {
        let (mut client, mut now) = client(None);
        let step = client.tick(now);
        client.take(&reply(&step, OFFER, ONE), now);
        for _ in 1..REQUESTS {
            now = client.next();
            assert_eq!(says(&client.tick(now)).0, REQUEST);
        }
        now = client.next();
        assert_eq!(says(&client.tick(now)).0, DISCOVER);
    }

    #[test]
    fn it_renews_with_the_same_server_in_time() {
        let (mut client, now) = with_address();
        assert!(client.tick(now + seconds(399)).send.is_none());
        let later = now + seconds(400);
        let step = client.tick(later);
        assert_eq!(says(&step), (REQUEST, Some(ONE.into())));
        let send = step.send.as_ref().unwrap();
        assert_eq!(send.from, ADDRESS);
        assert_eq!(send.message[12..16], ADDRESS.octets());
        // Neither a wish nor a server: that would be another kind of request.
        assert!(
            !send.message[240..]
                .windows(2)
                .any(|w| w == [50, 4] || w == [54, 4])
        );
        let step = client.take(&reply(&step, GRANTED, ONE), later);
        assert!(matches!(step.change, Some(Change::Got(_))));
        assert_eq!(client.next(), later + seconds(400));
    }

    #[test]
    fn a_renewal_without_a_time_does_not_ask_again_with_each_answer() {
        let (mut client, now) = client(None);
        let step = client.tick(now);
        let step = client.take(&reply(&step, OFFER, ONE), now);
        let question = &step.send.as_ref().unwrap().message;
        let times = [(54, &ONE[..]), TIME, (58, &[0; 4]), (59, &[0; 4])];
        let step = client.take(&answer(question, GRANTED, ADDRESS, &times), now);
        assert!(matches!(step.change, Some(Change::Got(_))));
        assert!(client.tick(now).send.is_none());
        assert_eq!(client.next(), now + seconds(400));
    }

    #[test]
    fn without_an_answer_it_asks_everybody_and_then_gives_up() {
        let (mut client, start) = with_address();
        let mut log = Vec::new();
        for _ in 0..5 {
            let now = client.next();
            let step = client.tick(now);
            let lost = step.change == Some(Change::Lost);
            log.push(((now - start).as_secs(), says(&step).0, says(&step).1, lost));
        }
        let server = Some(ONE.into());
        let expected = [
            (400, REQUEST, server, false),
            (550, REQUEST, server, false),
            (625, REQUEST, server, false),
            (685, REQUEST, server, false),
            (700, REQUEST, None, false),
        ];
        assert_eq!(log, expected);
        let now = client.next();
        assert_eq!((now - start).as_secs(), 760);
        client.tick(now);
        let step = client.tick(start + seconds(800));
        assert_eq!(step.change, Some(Change::Lost));
        assert_eq!(says(&step), (DISCOVER, None));
    }

    #[test]
    fn another_server_can_take_over() {
        let (mut client, start) = with_address();
        let now = start + seconds(700);
        let step = client.tick(now);
        assert_eq!(says(&step), (REQUEST, None));
        client.take(&reply(&step, GRANTED, OTHER), now);
        let step = client.tick(client.next());
        assert_eq!(says(&step), (REQUEST, Some(OTHER.into())));
    }

    #[test]
    fn a_refusal_ends_the_address() {
        let (mut client, start) = with_address();
        let now = start + seconds(400);
        let step = client.tick(now);
        let refusal = reply(&step, REFUSED, ONE);
        assert_eq!(client.take(&refusal, now).change, Some(Change::Lost));
        assert_eq!(client.next(), now + AFTER_REFUSAL);
        assert_eq!(says(&client.tick(now + AFTER_REFUSAL)).0, DISCOVER);
        // The refusal belongs to the old conversation now.
        assert!(client.take(&refusal, now).change.is_none());
    }

    #[test]
    fn an_answer_without_a_question_has_no_effect() {
        let (mut client, mut now) = client(None);
        let step = client.tick(now);
        let step = client.take(&reply(&step, OFFER, ONE), now);
        let granted = reply(&step, GRANTED, ONE);
        client.take(&granted, now);
        now += seconds(300);
        assert!(client.take(&granted, now).change.is_none());
        let refusal = reply(&step, REFUSED, ONE);
        assert!(client.take(&refusal, now).change.is_none());
        now += seconds(100);
        client.tick(now);
        assert!(client.take(&granted, now).change.is_none());
    }

    #[test]
    fn an_earlier_address_is_asked_for_first() {
        let (mut client, now) = client(Some(ADDRESS));
        let step = client.tick(now);
        assert_eq!(says(&step), (REQUEST, None));
        let step = client.take(&reply(&step, GRANTED, ONE), now);
        assert!(matches!(step.change, Some(Change::Got(_))));
    }

    #[test]
    fn an_earlier_address_can_be_refused_or_unknown() {
        let (mut one, now) = client(Some(ADDRESS));
        let step = one.tick(now);
        let step = one.take(&reply(&step, REFUSED, ONE), now);
        assert_eq!(step.change, Some(Change::Lost));
        assert_eq!(says(&one.tick(now)).0, DISCOVER);

        let (mut one, now) = client(Some(ADDRESS));
        one.tick(now);
        assert_eq!(says(&one.tick(one.next())).0, REQUEST);
        let step = one.tick(one.next());
        assert_eq!(step.change, Some(Change::Lost));
        assert_eq!(says(&step).0, DISCOVER);
    }

    #[test]
    fn an_address_can_be_given_back() {
        let (client, now) = with_address();
        let send = client.release(now).unwrap();
        assert_eq!((send.from, send.to), (ADDRESS, Some(ONE.into())));
        assert_eq!(send.message[242], RELEASE);
        let (client, now) = self::client(None);
        assert_eq!(client.release(now), None);
    }
}
