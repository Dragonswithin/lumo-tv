// SPDX-License-Identifier: GPL-2.0-or-later
//! Pairing a phone with a PIN that only somebody in front of the TV can read.
//!
//! Anyone in the home network may ask for a PIN, so there is only one at a time, and it
//! leaves the screen after two minutes.
//!
//! After three wrong answers it goes away, too, and then nobody gets a new one for a
//! while. They count across attempts, because a stranger could otherwise give up before
//! the third and start again. Each further pause is twice as long, up to an hour, until a
//! phone has been paired. Trying all 9000 PINs would take months that way.
//!
//! The PIN goes to the screen and nowhere else. A phone that is paired again keeps its old
//! key until the new one is confirmed.
//!
//! An assistant is paired in the same way. It says what it is with one more field in its
//! first request, `"DEVICE_KIND": "assistant"`, and gets a key with fewer rights.
use crate::chance::random;
use crate::phones::Phones;
use crate::program::{Failure, Program};
use crate::reply::Refusal;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub const START: &str = "/pairing/start";
pub const PAIR: &str = "/pairing/pair";
pub const CANCEL: &str = "/pairing/cancel";
/// The kind of proof that the interface knows: a PIN on the screen.
const PIN: u8 = 1;
/// Time to go to the TV, read the PIN and type it on a computer in another room.
const OPEN: Duration = Duration::from_secs(120);
/// How much longer the PIN stays after a wrong answer.
const LONGER: Duration = Duration::from_secs(30);
const TRIES: u8 = 3;
const PAUSE: Duration = Duration::from_secs(90);
const LONGEST_PAUSE: Duration = Duration::from_secs(3600);
/// In bytes, for everything that a phone says about itself.
const LONGEST_NAME: usize = 128;
/// How many letters of a phone's name fit into a sentence on the screen.
const NAME_ON_SCREEN: usize = 40;
const ASSISTANT: &str = "assistant";

struct Attempt {
    id: String,
    name: String,
    is_assistant: bool,
    pin: String,
    /// Tells the phone that has asked from any other.
    number: u32,
    until: Instant,
}

pub struct Pairing {
    attempt: Option<Attempt>,
    /// Wrong answers since the last pause.
    wrong: u8,
    /// There is no new PIN before this moment.
    rest: Option<Instant>,
    pause: Duration,
}

impl Default for Pairing {
    fn default() -> Self {
        Self {
            attempt: None,
            wrong: 0,
            rest: None,
            pause: PAUSE,
        }
    }
}

/// A number from 0 up to but without `limit`, each as likely as any other.
fn random_below(limit: u32) -> Result<u32, Refusal> {
    let fair = u32::MAX - u32::MAX % limit;
    loop {
        let bytes = random().map_err(|_| Refusal::FAILURE)?;
        let number = u32::from_le_bytes(bytes);
        if number < fair {
            return Ok(number % limit);
        }
    }
}

/// A field that a phone sends as a text or as a number.
fn text(body: &Value, field: &str) -> Result<String, Refusal> {
    let text = match &body[field] {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => return Err(Refusal::INVALID_PARAMETER),
    };
    let is_plain = !text.trim().is_empty() && !text.chars().any(char::is_control);
    if !is_plain || text.len() > LONGEST_NAME {
        return Err(Refusal::INVALID_PARAMETER);
    }
    Ok(text)
}

impl Pairing {
    /// When the PIN has to leave the screen.
    pub fn deadline(&self) -> Option<Instant> {
        self.attempt.as_ref().map(|attempt| attempt.until)
    }

    pub fn expire(&mut self, base: &mut dyn Program, now: Instant) {
        if self.deadline().is_some_and(|until| until <= now) {
            self.end(base);
        }
    }

    /// Take the PIN off the screen, if there is one.
    pub fn end(&mut self, base: &mut dyn Program) {
        if self.attempt.take().is_some() {
            // If the base does not answer, it takes the PIN away by itself later.
            let _ = base.ask(&json!({"order": "pin"}));
        }
    }

    /// Do what a request for one of the three paths asks for. The answer is its `ITEM`.
    pub fn answer(
        &mut self,
        base: &mut dyn Program,
        phones: &mut Phones,
        now: Instant,
        (path, body): (&str, &Value),
    ) -> Result<Option<Value>, Refusal> {
        self.expire(base, now);
        match path {
            START => self.start(base, phones, now, body).map(Some),
            PAIR => self.pair(base, phones, now, body).map(Some),
            CANCEL => self.cancel(base, body).map(|()| None),
            _ => Err(Refusal::URI_NOT_FOUND),
        }
    }

    fn start(
        &mut self,
        base: &mut dyn Program,
        phones: &Phones,
        now: Instant,
        body: &Value,
    ) -> Result<Value, Refusal> {
        let (id, name) = (text(body, "DEVICE_ID")?, text(body, "DEVICE_NAME")?);
        let is_assistant = match &body["DEVICE_KIND"] {
            Value::Null => false,
            Value::String(kind) if kind == ASSISTANT => true,
            _ => return Err(Refusal::INVALID_PARAMETER),
        };
        if is_assistant && !phones.takes_assistants() {
            return Err(Refusal::BLOCKED);
        }
        let is_other = self.attempt.as_ref().is_some_and(|open| open.id != id);
        if is_other || self.rest.is_some_and(|end| now < end) {
            return Err(Refusal::BLOCKED);
        }
        if !phones.has_room(&id) {
            return Err(Refusal::TOO_MANY_PAIRED_DEVICES);
        }
        // Some phones take a PIN for a number, so it never starts with a zero.
        let pin = (1000 + random_below(9000)?).to_string();
        let number = 100_000 + random_below(900_000)?;
        base.ask(&json!({"order": "pin", "pin": pin}))
            .map_err(|failure| match failure {
                // The TV only looks switched off, and nobody could read the PIN.
                Failure::Refused(_) => Refusal::BLOCKED,
                Failure::Silent => failure.into(),
            })?;
        // If this phone has asked before, for example because its app was closed, the new
        // PIN has replaced the old one.
        self.attempt = Some(Attempt {
            id,
            name,
            is_assistant,
            pin,
            number,
            until: now + OPEN,
        });
        Ok(json!({"CHALLENGE_TYPE": PIN, "PAIRING_REQ_TOKEN": number}))
    }

    fn pair(
        &mut self,
        base: &mut dyn Program,
        phones: &mut Phones,
        now: Instant,
        body: &Value,
    ) -> Result<Value, Refusal> {
        let (id, given) = (text(body, "DEVICE_ID")?, text(body, "RESPONSE_VALUE")?);
        let kind = text(body, "CHALLENGE_TYPE")?;
        let number = text(body, "PAIRING_REQ_TOKEN")?;
        let attempt = self.attempt.as_mut().ok_or(Refusal::INVALID_PARAMETER)?;
        let is_same = attempt.id == id && number == attempt.number.to_string();
        if !is_same || kind != PIN.to_string() {
            return Err(Refusal::PAIRING_DENIED);
        }
        if given.trim() == attempt.pin {
            let (id, name) = (&attempt.id, &attempt.name);
            let (key, right) = if attempt.is_assistant {
                (phones.add_assistant(id, name), "look at")
            } else {
                (phones.add(id, name), "control")
            };
            let name: String = name.chars().take(NAME_ON_SCREEN).collect();
            self.end(base);
            let key = key.map_err(|_| Refusal::FAILURE)?;
            *self = Self::default();
            let text = format!("{} can {right} this TV now.", name.trim());
            // The phone is paired, whether the screen says so or not.
            let _ = base.ask(&json!({"order": "say", "text": text}));
            return Ok(json!({"AUTH_TOKEN": key}));
        }
        self.wrong += 1;
        if self.wrong < TRIES {
            attempt.until += LONGER;
            return Err(Refusal::CHALLENGE_INCORRECT);
        }
        self.end(base);
        self.wrong = 0;
        self.rest = Some(now + self.pause);
        self.pause = LONGEST_PAUSE.min(self.pause * 2);
        Err(Refusal::MAX_CHALLENGES_EXCEEDED)
    }

    /// A phone can only end its own attempt. Without one there is nothing to do.
    fn cancel(&mut self, base: &mut dyn Program, body: &Value) -> Result<(), Refusal> {
        let id = text(body, "DEVICE_ID")?;
        if self.attempt.as_ref().is_some_and(|open| open.id != id) {
            return Err(Refusal::PAIRING_DENIED);
        }
        self.end(base);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
