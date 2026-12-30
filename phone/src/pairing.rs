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
    renewal: bool,
    pin: String,
    /// Tells the phone that has asked from any other.
    number: u32,
    /// Base can consume just this prompt, in the same turn as checking it.
    numbered: bool,
    until: Instant,
}

fn failure(error: Failure) -> Refusal {
    match error {
        Failure::Refused(_) => Refusal::BLOCKED,
        Failure::Silent => Refusal::BUSY,
    }
}

/// Older Base already reports whether a prompt is visible, never its PIN.
/// Sending back the mark prevents a late action on a different screen.
fn visible(base: &mut dyn Program) -> Result<Option<String>, Refusal> {
    let lines = base.ask(&json!({"order":"screen"})).map_err(failure)?;
    let [line] = &lines[..] else {
        return Err(Refusal::BUSY);
    };
    let screen = &line["screen"];
    if screen["pairing"] == false {
        return Ok(None);
    }
    if screen["pairing"] != true || screen["lit"] != true || screen["on"] != true {
        return Err(Refusal::BLOCKED);
    }
    let mark = screen["mark"].as_str().ok_or(Refusal::BUSY)?;
    Ok(Some(mark.into()))
}

impl Attempt {
    fn close(&self) -> Value {
        if self.numbered {
            json!({"order":"pin","request":self.number})
        } else {
            json!({"order":"pin"})
        }
    }

    /// Always take the prompt away before issuing the key. Failure or
    /// silence leaves a previously paired device's rights unchanged.
    fn confirm(&self, base: &mut dyn Program) -> Result<(), Refusal> {
        let mut order = self.close();
        if !self.numbered {
            order["seen"] = visible(base)?.ok_or(Refusal::BLOCKED)?.into();
        }
        let lines = base.ask(&order).map_err(failure)?;
        match &lines[..] {
            [line] if self.numbered && line["pairing"] == false => Ok(()),
            [] if !self.numbered => Ok(()),
            _ => Err(Refusal::BUSY),
        }
    }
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
pub(crate) fn text(body: &Value, field: &str) -> Result<String, Refusal> {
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

    /// A local removal or a paired controller's removal must invalidate
    /// a pending renewal as well as the key on disk. Check persisted state
    /// so that a failed write or a change to a different device is harmless.
    pub(crate) fn reconsider(&mut self, base: &mut dyn Program, phones: &Phones) {
        if self.attempt.as_ref().is_some_and(|open| {
            !phones.may_pair(open.is_assistant)
                || (open.is_assistant && !phones.takes_assistants())
                || (open.renewal && !phones.list().iter().any(|phone| phone.id == open.id))
        }) {
            self.end(base);
        }
    }

    /// Take the PIN off the screen, if there is one.
    pub fn end(&mut self, base: &mut dyn Program) {
        if let Some(attempt) = self.attempt.take() {
            // If the base does not answer, it takes the PIN away by itself later.
            let _ = base.ask(&attempt.close());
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
        if !phones.may_pair(is_assistant) {
            return Err(Refusal::BUSY);
        }
        if is_assistant && !phones.takes_assistants() {
            return Err(Refusal::BLOCKED);
        }
        let is_other = self.attempt.as_ref().is_some_and(|open| open.id != id);
        if self.rest.is_some_and(|end| now < end) {
            return Err(Refusal::BLOCKED);
        }
        if is_other {
            // Back or Screen Off lets the owner try a different phone
            // immediately. Never displace another phone's live prompt.
            if visible(base)?.is_some() {
                return Err(Refusal::BLOCKED);
            }
            self.attempt = None;
        }
        if !phones.has_room(&id) {
            return Err(Refusal::TOO_MANY_PAIRED_DEVICES);
        }
        // Some phones take a PIN for a number, so it never starts with a zero.
        let pin = (1000 + random_below(9000)?).to_string();
        let number = 100_000 + random_below(900_000)?;
        let lines = base
            .ask(&json!({"order":"pin","pin":pin,"request":number}))
            .map_err(failure)?;
        let numbered = match &lines[..] {
            [line] if line["pairing"] == true => true,
            [] => {
                // Older versions could accept a request with the screen off.
                if !matches!(visible(base), Ok(Some(_))) {
                    let _ = base.ask(&json!({"order":"pin"}));
                    self.attempt = None;
                    return Err(Refusal::BLOCKED);
                }
                false
            }
            _ => return Err(Refusal::BUSY),
        };
        // If this phone has asked before, for example because its app was closed, the new
        // PIN has replaced the old one.
        self.attempt = Some(Attempt {
            renewal: phones.list().iter().any(|phone| phone.id == id),
            id,
            name,
            is_assistant,
            pin,
            number,
            numbered,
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
            let attempt = self.attempt.take().ok_or(Refusal::INVALID_PARAMETER)?;
            attempt.confirm(base)?;
            if attempt.is_assistant && !phones.takes_assistants() {
                return Err(Refusal::BLOCKED);
            }
            let (id, name) = (&attempt.id, &attempt.name);
            let (key, right) = if attempt.is_assistant {
                (phones.add_assistant(id, name), "look at")
            } else {
                (phones.add(id, name), "control")
            };
            let name: String = name.chars().take(NAME_ON_SCREEN).collect();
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
