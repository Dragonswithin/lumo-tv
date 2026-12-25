// SPDX-License-Identifier: GPL-2.0-or-later
//! Tells everybody in the home network that this TV is here, and answers those who look
//! for it.
//!
//! This is multicast DNS with service discovery (RFC 6762 and 6763), for one service.
//! `announce` has the socket and passes the messages in and out.
//!
//! First the TV asks whether somebody else has one of its two names, the one that people
//! see and the one of its address. Then it tells everybody about itself some times, and
//! from then on it answers. If somebody has a name already, the TV puts a number behind
//! both.
use crate::dns::{ADDRESS, ANY, Message, Name, ONLY, PLACE, POINTER, Question, Record, TEXT};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

const SERVICE: [&str; 3] = ["_viziocast", "_tcp", "local"];
/// Programs ask for this to list the kinds of services in a network.
const KINDS: [&str; 4] = ["_services", "_dns-sd", "_udp", "local"];
const LONGEST_LABEL: usize = 63;

/// How long others may keep a record, in seconds. The short time is for those that depend
/// on the address.
const SHORT: u32 = 120;
const LONG: u32 = 4500;
/// A program that asks from another port asks only once. It does not hear of changes.
const ONCE: u32 = 10;

const QUESTIONS: usize = 3;
const QUESTION_PAUSE: Duration = Duration::from_millis(250);
/// The pauses between the first messages about the TV itself.
const TELLINGS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(2)];
/// Between two messages to everybody. Questions about a name that somebody wants to have
/// get an answer earlier.
const PAUSE: Duration = Duration::from_secs(1);
const SHORT_PAUSE: Duration = QUESTION_PAUSE;
/// Several devices can have an answer to the same question. So that they do not all send
/// at once, each waits for a time between these two, in milliseconds.
const SHORTEST_DELAY: u32 = 20;
const LONGEST_DELAY: u32 = 120;
/// After so many conflicts, the TV asks less often.
const MANY: usize = 15;
const LONG_PAUSE: Duration = Duration::from_secs(5);

/// What everybody may know about this TV.
#[derive(Clone, Debug, PartialEq)]
pub struct Service {
    /// The name that people see.
    pub title: String,
    /// The name of the address, without `.local`.
    pub host: String,
    pub address: Ipv4Addr,
    pub port: u16,
    /// Such as `dt=0`.
    pub fields: Vec<String>,
}

#[derive(Clone, Copy)]
enum Phase {
    /// Ask whether the names are free. So many questions have gone out.
    Asking(usize),
    /// The TV has its names. It has told everybody so many times without a question.
    Telling(usize),
}

const RECORDS: usize = 7;
/// Which of the records somebody wants, in the order of `Responder::records`.
type Wanted = [bool; RECORDS];

pub struct Responder {
    pub service: Service,
    /// What is behind both names, if it is not the first one.
    number: usize,
    phase: Phase,
    /// When there is something to say without a question.
    next: Option<Instant>,
    /// How often somebody else had one of the names.
    conflicts: usize,
    /// What everybody will hear, and when.
    wanted: Wanted,
    due: Option<Instant>,
    /// When everybody has heard something for the last time.
    told: Option<Instant>,
    /// It makes the pauses of two TVs different.
    chance: u32,
}

/// Put a number behind a name if there is one, and keep it within the length of a label.
fn numbered(name: &str, number: usize, form: fn(usize) -> String) -> String {
    let end = if number > 1 {
        form(number)
    } else {
        String::new()
    };
    let cut = name.floor_char_boundary(LONGEST_LABEL - end.len());
    format!("{}{end}", &name[..cut])
}

/// The data that says which kinds of records a name has: one bit for each kind.
fn only(name: &Name, kinds: &[u16]) -> Vec<u8> {
    let mut bits = Vec::new();
    for kind in kinds.iter().map(|kind| usize::from(*kind)) {
        bits.resize(bits.len().max(kind / 8 + 1), 0);
        bits[kind / 8] |= 0x80 >> (kind % 8);
    }
    [&name.bytes()[..], &[0, bits.len() as u8], &bits].concat()
}

/// The fields of a service, each with its length.
fn text(fields: &[String]) -> Vec<u8> {
    let mut data = Vec::new();
    for field in fields {
        let field = &field.as_bytes()[..field.len().min(255)];
        data.push(field.len() as u8);
        data.extend(field);
    }
    data
}

impl Responder {
    /// Begin to ask for the names. `chance` is any number.
    pub fn new(service: Service, chance: u32, now: Instant) -> Self {
        let mut responder = Self {
            service,
            number: 1,
            phase: Phase::Asking(0),
            next: None,
            conflicts: 0,
            wanted: [false; RECORDS],
            due: None,
            told: None,
            chance,
        };
        responder.next = Some(now + responder.moment(QUESTION_PAUSE.as_millis() as u32));
        responder
    }

    /// A time of less than so many milliseconds.
    fn moment(&mut self, limit: u32) -> Duration {
        self.chance = self
            .chance
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        Duration::from_millis(u64::from((self.chance >> 8) % limit))
    }

    /// The name of the service, and the one of the address.
    fn names(&self) -> [Name; 2] {
        let title = numbered(&self.service.title, self.number, |n| format!(" ({n})"));
        let host = numbered(&self.service.host, self.number, |n| format!("-{n}"));
        let [kind, protocol, domain] = SERVICE;
        [
            Name::new(&[&title, kind, protocol, domain]),
            Name::new(&[&host, domain]),
        ]
    }

    fn records(&self) -> [Record; RECORDS] {
        let [title, host] = &self.names();
        let service = &Name::new(&SERVICE);
        let record = |name: &Name, kind, life, data| Record {
            name: name.clone(),
            kind,
            // Other devices can have the same kind of service.
            is_whole: kind != POINTER,
            life,
            data,
        };
        let port = self.service.port.to_be_bytes();
        let place = [&[0; 4], &port[..], &host.bytes()].concat();
        let address = self.service.address.octets().to_vec();
        [
            record(service, POINTER, LONG, title.bytes()),
            record(title, PLACE, SHORT, place),
            record(title, TEXT, LONG, text(&self.service.fields)),
            record(host, ADDRESS, SHORT, address),
            record(&Name::new(&KINDS), POINTER, LONG, service.bytes()),
            record(title, ONLY, LONG, only(title, &[TEXT, PLACE])),
            record(host, ONLY, SHORT, only(host, &[ADDRESS])),
        ]
    }

    /// The records that somebody asks for and does not know yet.
    fn wanted(&self, message: &Message) -> Wanted {
        let records = self.records();
        let fits = |question: &Question, record: &Record| {
            let has_kind = |kind| {
                let mut same = records.iter().filter(|other| other.name == question.name);
                same.any(|other| other.kind == kind)
            };
            let is_kind = match question.kind {
                ANY => record.kind != ONLY,
                kind if has_kind(kind) => record.kind == kind,
                _ => record.kind == ONLY,
            };
            question.name == record.name && is_kind
        };
        let is_known = |record: &Record| {
            let mut known = message.answers.iter();
            known.any(|known| {
                let is_same = known.name == record.name && known.kind == record.kind;
                is_same && known.data == record.data && known.life >= record.life / 2
            })
        };
        std::array::from_fn(|place| {
            let record = &records[place];
            let mut questions = message.questions.iter();
            questions.any(|question| fits(question, record)) && !is_known(record)
        })
    }

    /// A message with these records, and with the others that the next question would be
    /// about.
    fn answer(&self, wanted: Wanted) -> Message {
        let mut message = Message {
            is_answer: true,
            ..Message::default()
        };
        for (record, is_wanted) in self.records().into_iter().zip(wanted) {
            if is_wanted {
                message.answers.push(record);
            } else if record.kind != POINTER {
                message.additions.push(record);
            }
        }
        message
    }

    /// Ask whether the names are free, and say what the TV wants to do with them.
    fn question(&self) -> Message {
        let ask = |name| Question {
            name,
            kind: ANY,
            is_private: false,
        };
        let claims = self.records().into_iter().filter(|record| record.is_whole);
        let claims = claims.filter(|record| record.kind != ONLY);
        Message {
            questions: self.names().map(ask).into(),
            claims: claims
                .map(|claim| Record {
                    is_whole: false,
                    ..claim
                })
                .collect(),
            ..Message::default()
        }
    }

    /// Whether a record says that somebody else has one of the names.
    fn is_rival(&self, record: &Record) -> bool {
        let own = self.records();
        let own = own
            .iter()
            .filter(|own| own.is_whole && own.name == record.name);
        let own: Vec<_> = own.map(|own| (own.kind, &own.data)).collect();
        let counts = match self.phase {
            Phase::Asking(_) => !own.is_empty(),
            _ => own.iter().any(|(kind, _)| *kind == record.kind),
        };
        counts && record.life > 0 && !own.contains(&(record.kind, &record.data))
    }

    /// Whether another device that asks for the same name at the same time gets it. Both
    /// come to the same result, because the larger data wins.
    fn loses(&self, claims: &[Record]) -> bool {
        let list = |records: &[Record], name: &Name| {
            let same = records.iter().filter(|r| r.name == *name && r.kind != ONLY);
            let mut list: Vec<_> = same.map(|r| (r.kind, r.data.clone())).collect();
            list.sort();
            list
        };
        let own = self.records();
        let names = self.names();
        names
            .iter()
            .any(|name| list(claims, name) > list(&own, name))
    }

    /// Somebody else has one of the names. Whoever has it for longer defends it when the
    /// TV asks again, and then the TV takes the next number.
    fn give_way(&mut self, now: Instant) {
        if let Phase::Asking(_) = self.phase {
            self.number += 1;
        }
        self.conflicts += 1;
        let pause = match self.conflicts {
            MANY.. => LONG_PAUSE,
            _ => self.moment(QUESTION_PAUSE.as_millis() as u32),
        };
        self.ask_again(now + pause);
    }

    fn ask_again(&mut self, time: Instant) {
        (self.phase, self.next) = (Phase::Asking(0), Some(time));
        (self.wanted, self.due) = ([false; RECORDS], None);
    }

    /// Take a message from somebody else in the home network. The result is for that one
    /// alone. `is_single` says that it comes from a program that asks only once.
    pub fn hear(&mut self, message: &Message, is_single: bool, now: Instant) -> Option<Message> {
        if message.is_answer {
            let mut records = message.answers.iter().chain(&message.additions);
            if records.any(|record| self.is_rival(record)) {
                self.give_way(now);
            }
            return None;
        }
        if let Phase::Asking(_) = self.phase {
            if self.loses(&message.claims) {
                // The other one has the name by then, and says so.
                self.ask_again(now + PAUSE);
            }
            return None;
        }
        let wanted = self.wanted(message);
        if wanted == [false; RECORDS] {
            return None;
        }
        if is_single {
            let mut answer = self.answer(wanted);
            for record in answer.answers.iter_mut().chain(&mut answer.additions) {
                (record.is_whole, record.life) = (false, record.life.min(ONCE));
            }
            (answer.id, answer.questions) = (message.id, message.questions.clone());
            return Some(answer);
        }
        let is_claim = !message.claims.is_empty();
        if !is_claim && message.questions.iter().all(|question| question.is_private) {
            return Some(self.answer(wanted));
        }
        let records = self.records();
        let mut chosen = records
            .iter()
            .zip(wanted)
            .filter(|(_, is_wanted)| *is_wanted);
        let has_company = chosen.any(|(record, _)| !record.is_whole);
        let delay = match has_company {
            true => {
                let least = Duration::from_millis(SHORTEST_DELAY.into());
                least + self.moment(LONGEST_DELAY - SHORTEST_DELAY)
            }
            false => Duration::ZERO,
        };
        let pause = if is_claim { SHORT_PAUSE } else { PAUSE };
        let earliest = self.told.map_or(now, |told| told + pause);
        let time = earliest.max(now + delay);
        self.due = Some(self.due.map_or(time, |due| due.min(time)));
        for (all, one) in self.wanted.iter_mut().zip(wanted) {
            *all |= one;
        }
        None
    }

    /// When `tick` has something to do.
    pub fn deadline(&self) -> Option<Instant> {
        [self.next, self.due].into_iter().flatten().min()
    }

    /// What everybody has to hear now.
    pub fn tick(&mut self, now: Instant) -> Vec<Message> {
        let mut messages = Vec::new();
        if self.next.is_some_and(|next| next <= now) {
            let pause = match self.phase {
                Phase::Asking(count) if count < QUESTIONS => {
                    messages.push(self.question());
                    self.phase = Phase::Asking(count + 1);
                    Some(QUESTION_PAUSE)
                }
                phase => {
                    let count = match phase {
                        Phase::Asking(_) => 0,
                        Phase::Telling(count) => count,
                    };
                    self.phase = Phase::Telling(count + 1);
                    self.wanted = self.records().map(|record| record.kind != ONLY);
                    self.due = Some(now);
                    TELLINGS.get(count).copied()
                }
            };
            self.next = pause.map(|pause| now + pause);
        }
        if self.due.is_some_and(|due| due <= now) {
            messages.push(self.answer(self.wanted));
            (self.wanted, self.due) = ([false; RECORDS], None);
            self.told = Some(now);
        }
        messages
    }

    /// Take back what everybody knows, because the TV goes or gets another name.
    pub fn end(&self) -> Option<Message> {
        if let Phase::Asking(_) = self.phase {
            return None;
        }
        let [service, place, text, address, ..] = self.records();
        let records = [service, place, text, address].into_iter();
        Some(Message {
            is_answer: true,
            answers: records.map(|record| Record { life: 0, ..record }).collect(),
            ..Message::default()
        })
    }
}

#[cfg(test)]
mod tests;
