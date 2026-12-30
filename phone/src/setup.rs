// SPDX-License-Identifier: GPL-2.0-or-later
//! The first pairing of a phone over Bluetooth, with a code on the TV instead of a network.
//!
//! No release has this module, see the feature `bluetooth-setup`. The contract with the app
//! is `docs/bluetooth-setup.md` of Lumo Remote. The parts have one task each:
//!
//! - The base has the page, draws the code, asks the question and keeps the time that a
//!   person sees. It also turns Bluetooth on for as long as this takes.
//! - This module has the secret of the code, checks the proof of a phone and makes its key.
//! - `proof` is the arithmetic, and `phones::unclaimed` keeps a key that no phone has used.
//!
//! The base asks for a code over the private socket (`page`). The answer has a ticket, which
//! is random, so nothing late can count for another code. Whatever a phone does after that
//! goes to the base with this ticket, and only the base knows whether its code or question is
//! still on the screen.
//!
//! The secret, the number and a new key are in memory only until `FINISH`. That saves the key
//! first, then has the base keep Bluetooth on, and only then says `PAIRED`. Each step can be
//! repeated. If the base refuses the second one, the new key goes again and no other.
//!
//! Overwritten are the secret when its code ends, the bytes and the line of a code as soon as
//! the line is sent, and the key that waits for `FINISH`. Not overwritten are the copies that
//! the private socket makes of that line, what a move of the secret leaves on the stack, and
//! the key in the JSON, HTTP and TLS buffers of a request or an answer. The key of a paired
//! phone also stays in the list of `phones`, in memory and on the disk. So a code that is over
//! does not lie about for long, but nobody is kept out who can read the memory of this program.
//!
//! The log hears which step came, how a phone was refused and how long it took. It never
//! hears a ticket, a secret, a proof, a number, a key, a name or an ID.
use crate::api::Interface;
use crate::chance::random;
use crate::device::MODEL;
use crate::http::Request;
use crate::pairing::text;
use crate::phones::Phone;
use crate::program::Failure;
use crate::reply::{Fields, Refusal, Reply};
use lumo_line::erase::{erase, erase_text};
use lumo_line::json::hex;
use lumo_line::page::Order;
use proof::{Channel, Secret};
use ring::digest::{SHA256, digest};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub mod proof;

pub const PATH: &str = "/lumo/setup";
/// The base says when a code or a question is over. These only end what it has forgotten.
const CODE: Duration = Duration::from_secs(120);
const QUESTION: Duration = Duration::from_secs(65);
const FINISH: Duration = Duration::from_secs(20);
/// A phone asks once a second whether somebody has allowed it.
const SILENCE: Duration = Duration::from_secs(5);
const TRIES: u8 = 3;
/// How the base names a page that opens or closes a code, and its order for all that follows.
pub const OPEN: &str = "setup open";
pub const CLOSE: &str = "setup close ";
pub const CHECK: &str = "setup check ";
const ORDER: &str = "phone-setup";

/// A key or a ticket that is overwritten at its end.
struct Hidden(String);

impl Drop for Hidden {
    fn drop(&mut self) {
        erase_text(&mut self.0);
    }
}

enum Stage {
    /// The code is on the screen.
    Code { secret: Secret, wrong: u8 },
    /// The question is on the screen, for the phone with this connection.
    Asking {
        visit: u64,
        who: (String, String),
        heard: Instant,
    },
    /// Somebody has allowed it. The key is good only for `FINISH`, also on a new connection.
    Allowed {
        visit: u64,
        who: (String, String),
        key: Hidden,
    },
}

struct Session {
    ticket: String,
    since: Instant,
    until: Instant,
    stage: Stage,
}

/// What this module remembers from one request to the next.
#[derive(Default)]
pub struct Setup {
    /// The SHA-256 of the certificate, by which a phone knows the TV.
    certificate: [u8; 32],
    session: Option<Session>,
    /// The ticket for which the base has kept Bluetooth on. A repeated `FINISH` need not ask.
    kept: Option<String>,
    visits: u64,
}

/// What `setup` knows about one connection over Bluetooth.
#[derive(Default)]
pub(crate) struct Visit {
    number: u64,
    /// Its proof was right, so it may stay longer than somebody unknown.
    pub proved: bool,
}

/// The answer to a phone.
pub(crate) struct Answer {
    pub reply: Reply,
    /// Whether the connection ends with it.
    pub last: bool,
    /// The phone has its key now and is like any other from here on.
    pub paired: Option<Phone>,
}

impl Answer {
    fn refuse(why: Refusal) -> Self {
        Self {
            reply: Reply::new(PATH, Err(why), Fields::new()),
            last: true,
            paired: None,
        }
    }

    /// The phone can ask the same again.
    fn wait(why: Refusal) -> Self {
        Self {
            last: false,
            ..Self::refuse(why)
        }
    }

    fn say(mut item: Value) -> Self {
        item["VERSION"] = 1.into();
        Self {
            reply: Reply::new(PATH, Ok(()), Fields::from_iter([("ITEM".into(), item)])),
            last: false,
            paired: None,
        }
    }
}

fn note(step: &str) {
    eprintln!("Bluetooth setup: {step}");
}

impl Setup {
    pub fn new(certificate: &[u8]) -> Self {
        let sum = digest(&SHA256, certificate);
        Self {
            certificate: sum.as_ref().try_into().expect("SHA-256 has 32 bytes"),
            ..Self::default()
        }
    }

    pub fn is_open(&self) -> bool {
        self.session.is_some()
    }

    /// Give a new connection over Bluetooth its number.
    pub(crate) fn visit(&mut self) -> Visit {
        self.visits += 1;
        Visit {
            number: self.visits,
            proved: false,
        }
    }

    /// Whether this connection has something to wait for here.
    pub(crate) fn holds(&self, visit: &Visit) -> bool {
        let stage = self.session.as_ref().map(|session| &session.stage);
        match stage {
            Some(Stage::Asking { visit: own, .. } | Stage::Allowed { visit: own, .. }) => {
                *own == visit.number
            }
            _ => false,
        }
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        let session = self.session.as_ref()?;
        Some(match session.stage {
            Stage::Asking { heard, .. } => session.until.min(heard + SILENCE),
            _ => session.until,
        })
    }

    /// End the session with this ticket.
    fn close(&mut self, ticket: &str) -> bool {
        self.session.take_if(|s| s.ticket == ticket).is_some()
    }
}

impl Interface {
    /// A line of the base on the private socket about a code. `None` if it is about something
    /// else. The lines with a code are for `erase_text` as soon as they are sent.
    pub(crate) fn setup_page(&mut self, line: &str, now: Instant) -> Option<Vec<String>> {
        let order = Order::read(line)?;
        let Order::Page(page) = &order else {
            return None;
        };
        let outcome = if page == OPEN {
            self.open_setup(now).map(|line| vec![line])
        } else if let Some(ticket) = page.strip_prefix(CLOSE) {
            if self.setup.close(ticket) {
                note("closed on the TV");
            }
            Ok(Vec::new())
        } else {
            let ticket = page.strip_prefix(CHECK)?;
            let known = self.setup.session.as_ref().map(|s| s.ticket.as_str());
            if known == Some(ticket) {
                Ok(Vec::new())
            } else {
                Err("gone")
            }
        };
        Some(order.answer(outcome))
    }

    fn open_setup(&mut self, now: Instant) -> Result<String, &'static str> {
        self.setup.session = None;
        // A key that only lives until a restart, or that nobody can save, is no pairing.
        if !self.phones.can_save() {
            note("the list of phones cannot be read");
            return Err("list");
        }
        let secret = Secret::new(random().map_err(|_| "no random numbers")?);
        let ticket = hex(&random::<8>().map_err(|_| "no random numbers")?);
        let mut code = [&secret.bytes()[..], &self.setup.certificate].concat();
        let mut digits = hex(&code);
        erase(&mut code);
        // A JSON value would keep a copy of its own. Both are plain digits, and `concat` takes
        // the memory for the whole line at once.
        let line = [r#"{"setup":""#, &ticket, r#"","code":""#, &digits, r#""}"#].concat();
        erase_text(&mut digits);
        self.setup.kept = None;
        self.setup.session = Some(Session {
            ticket,
            since: now,
            until: now + CODE,
            stage: Stage::Code { secret, wrong: 0 },
        });
        note("a code is ready");
        Ok(line)
    }

    /// Answer a phone on `PATH`. Only `bluetooth` calls this, so the path does not exist in
    /// the network.
    pub(crate) fn set_up(
        &mut self,
        request: &Request,
        now: Instant,
        visit: &mut Visit,
        channel: Option<Channel>,
    ) -> Answer {
        self.expire_setup(now);
        let Some(channel) = channel else {
            // An older protocol, for which this path does not exist either.
            note("refused, no TLS 1.3");
            return Answer {
                reply: Reply::bare(403, Refusal::REQUIRES_PAIRING),
                ..Answer::refuse(Refusal::REQUIRES_PAIRING)
            };
        };
        let Ok(body) = serde_json::from_slice::<Value>(&request.body) else {
            return Answer::refuse(Refusal::INVALID_PARAMETER);
        };
        if request.method != "PUT" || body["VERSION"] != 1 {
            return Answer::refuse(Refusal::INVALID_PARAMETER);
        }
        match body["OP"].as_str() {
            Some("PROVE") => self.prove(&body, now, visit, &channel),
            Some("WAIT") => self.wait(now, visit),
            Some("FINISH") => self.finish(request.key.as_deref().unwrap_or_default(), now),
            Some("CANCEL") => self.cancel(visit),
            _ => Answer::refuse(Refusal::INVALID_PARAMETER),
        }
    }

    /// Give the base an order about the code with this ticket. The answer is one word.
    fn tell_setup(&mut self, ticket: &str, mut order: Value) -> Result<String, Failure> {
        order["order"] = ORDER.into();
        order["ticket"] = ticket.into();
        let lines = self.base.ask(&order)?;
        let word = lines.first().and_then(|line| line[ORDER].as_str());
        word.map(Into::into).ok_or(Failure::Silent)
    }

    /// Take the code or the question off the screen, and say why.
    fn end_setup_for(&mut self, why: &'static str) {
        if let Some(session) = self.setup.session.take() {
            note(&format!(
                "{why} after {} s",
                session.since.elapsed().as_secs()
            ));
            // If the base does not answer, its own time ends this a little later.
            let _ = self.tell_setup(&session.ticket, json!({"end": why}));
        }
    }

    fn prove(
        &mut self,
        body: &Value,
        now: Instant,
        visit: &mut Visit,
        channel: &Channel,
    ) -> Answer {
        let Some(session) = &mut self.setup.session else {
            return Answer::refuse(Refusal::BLOCKED);
        };
        let Stage::Code { secret, wrong } = &mut session.stage else {
            return Answer::refuse(Refusal::BLOCKED);
        };
        let (Ok(id), Ok(name)) = (text(body, "DEVICE_ID"), text(body, "DEVICE_NAME")) else {
            return Answer::refuse(Refusal::INVALID_PARAMETER);
        };
        let given = body["PROOF"].as_str().unwrap_or_default();
        let Some(number) = secret.check(channel, &id, &name, given) else {
            *wrong += 1;
            note(&format!("wrong proof {wrong}"));
            if *wrong < TRIES {
                return Answer::refuse(Refusal::CHALLENGE_INCORRECT);
            }
            self.end_setup_for("wrong");
            return Answer::refuse(Refusal::MAX_CHALLENGES_EXCEEDED);
        };
        // The secret is used up here, whatever comes next.
        (session.stage, session.until) = (
            Stage::Asking {
                visit: visit.number,
                who: (id.clone(), name),
                heard: now,
            },
            now + QUESTION,
        );
        let ticket = session.ticket.clone();
        if !self.phones.has_room(&id) {
            self.end_setup_for("full");
            return Answer::refuse(Refusal::TOO_MANY_PAIRED_DEVICES);
        }
        let again = self.phones.list().iter().any(|phone| phone.id == id);
        match self.tell_setup(&ticket, json!({"ask": number, "again": again})) {
            Ok(word) if word == "asking" => {
                note("the TV asks");
                visit.proved = true;
                Answer::say(json!({"STATE": "ASKING"}))
            }
            answer => {
                self.setup.session = None;
                note("the code was gone");
                Answer::refuse(match answer {
                    Err(Failure::Silent) => Refusal::BUSY,
                    _ => Refusal::BLOCKED,
                })
            }
        }
    }

    fn wait(&mut self, now: Instant, visit: &Visit) -> Answer {
        if !self.setup.holds(visit) {
            return Answer::refuse(Refusal::BLOCKED);
        }
        let Some(session) = &mut self.setup.session else {
            return Answer::refuse(Refusal::BLOCKED);
        };
        match &mut session.stage {
            Stage::Code { .. } => return Answer::refuse(Refusal::BLOCKED),
            Stage::Allowed { key, .. } => {
                return Answer::say(json!({"STATE": "ALLOWED", "AUTH_TOKEN": key.0}));
            }
            Stage::Asking { heard, .. } => *heard = now,
        }
        let ticket = session.ticket.clone();
        let refusal = match self.tell_setup(&ticket, json!({})).as_deref() {
            Ok("asking") => return Answer::say(json!({"STATE": "ASKING"})),
            Ok("allowed") => match self.allow(now) {
                Some(answer) => return answer,
                None => Refusal::FAILURE,
            },
            Ok("denied") => Refusal::PAIRING_DENIED,
            Err(Failure::Silent) => return Answer::wait(Refusal::BUSY),
            _ => Refusal::BLOCKED,
        };
        self.setup.session = None;
        note(if refusal == Refusal::PAIRING_DENIED {
            "not allowed"
        } else {
            "the question was gone"
        });
        Answer::refuse(refusal)
    }

    /// Make the key. It stays here until `FINISH`.
    fn allow(&mut self, now: Instant) -> Option<Answer> {
        let key = Hidden(hex(&random::<32>().ok()?));
        let mut session = self.setup.session.take()?;
        let Stage::Asking { visit, who, .. } = session.stage else {
            return None;
        };
        note(&format!(
            "allowed after {} s",
            now.saturating_duration_since(session.since).as_secs()
        ));
        let answer = Answer::say(json!({"STATE": "ALLOWED", "AUTH_TOKEN": key.0}));
        session.stage = Stage::Allowed { visit, who, key };
        session.until = now + FINISH;
        self.setup.session = Some(session);
        Some(answer)
    }

    /// Save the key, keep Bluetooth on, and say so. A phone whose link broke does the same
    /// again, and only what is missing happens.
    fn finish(&mut self, key: &str, now: Instant) -> Answer {
        if let Some(session) = &self.setup.session
            && let Stage::Allowed { who, key: own, .. } = &session.stage
            && own.0 == key
        {
            let (id, name) = (who.0.as_str(), who.1.as_str());
            let saved = self
                .phones
                .add_unclaimed((id, name), key, &session.ticket, now);
            if saved.is_err() {
                note("the key cannot be saved");
                return Answer::wait(Refusal::FAILURE);
            }
            self.setup.session = None;
        }
        let Some(ticket) = self.phones.unclaimed_ticket(key).map(ToOwned::to_owned) else {
            return Answer::refuse(Refusal::BLOCKED);
        };
        if self.setup.kept.as_ref() != Some(&ticket) {
            match self.tell_setup(&ticket, json!({"end": "paired"})) {
                Ok(word) if word == "kept" => self.setup.kept = Some(ticket),
                // Nothing here holds the connection any more, so the phone comes back.
                Err(Failure::Silent) => return Answer::refuse(Refusal::BUSY),
                _ => {
                    self.phones.withdraw(key, now);
                    note("the TV has closed it, so the new key is gone");
                    return Answer::refuse(Refusal::BLOCKED);
                }
            }
            note("paired");
        }
        let name = self.name();
        let item = json!({
            "STATE": "PAIRED",
            "NAME": name,
            "MODEL": MODEL,
            "SERIAL": self.device.serial,
        });
        Answer {
            paired: self.phones.find(key).cloned(),
            ..Answer::say(item)
        }
    }

    fn cancel(&mut self, visit: &Visit) -> Answer {
        if !self.setup.holds(visit) {
            return Answer::refuse(Refusal::BLOCKED);
        }
        self.end_setup_for("cancelled");
        Answer {
            last: true,
            ..Answer::say(json!({"STATE": "CLOSED"}))
        }
    }

    /// A connection over Bluetooth is gone. Its question goes with it, but a phone that was
    /// allowed may come back for `FINISH`.
    pub(crate) fn leave_setup(&mut self, visit: &Visit) {
        if self.setup.holds(visit)
            && let Some(session) = &self.setup.session
            && matches!(session.stage, Stage::Asking { .. })
        {
            self.end_setup_for("lost");
        }
    }

    pub(crate) fn expire_setup(&mut self, now: Instant) {
        if self.setup.deadline().is_some_and(|until| until <= now) {
            let stage = self.setup.session.as_ref().map(|session| &session.stage);
            self.end_setup_for(match stage {
                Some(Stage::Asking { .. }) => "lost",
                _ => "over",
            });
        }
    }
}

#[cfg(test)]
mod tests;
