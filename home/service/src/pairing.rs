// SPDX-License-Identifier: GPL-2.0-or-later
//! Pairing a phone with a PIN that only someone in front of the TV can read.
//!
//! The TV draws the PIN in a window of its own, over whatever is on the screen
//! (`pairing/start` and `pairing/stop` of its settings service). Anyone in the home
//! network may ask for that window, so there is only one at a time, and it closes
//! after two minutes.
//!
//! Three wrong PINs close it, and then nobody can ask for a new one for a while. They
//! count across attempts, because a stranger could otherwise give up before the third
//! and start again. Each further pause is twice as long, up to an hour, until a phone
//! has paired. Trying all 9000 PINs would take months that way.
//!
//! The PIN goes to the TV and nowhere else. A phone that pairs again keeps its old key
//! until the new one is confirmed. With the original it ends with the request.
//!
//! phones.rs saves who is paired. Requests come from service.rs.
use crate::file::random;
use crate::phones::Phones;
use lumo_home::status::Refusal;
use lumo_home::tv::{Reply, Tv};
use serde_json::{Map, Value, json};
use std::io;
use std::time::{Duration, Instant};

pub const START: &str = "/pairing/start";
const PAIR: &str = "/pairing/pair";
const CANCEL: &str = "/pairing/cancel";
/// The kind of proof that the interface knows: a PIN on the screen.
const PIN: u8 = 1;
const OPEN: Duration = Duration::from_secs(120);
/// How much longer the window stays after a wrong PIN.
const LONGER: Duration = Duration::from_secs(30);
const TRIES: u8 = 3;
const PAUSE: Duration = Duration::from_secs(90);
const LONGEST: Duration = Duration::from_secs(3600);
const NAME_LIMIT: usize = 128;

struct Attempt {
    id: String,
    name: String,
    pin: String,
    /// Tells the phone that has asked from any other.
    request: u32,
    until: Instant,
}

pub struct Pairing {
    attempt: Option<Attempt>,
    /// Wrong PINs since the last pause.
    wrong: u8,
    /// No new window before this moment.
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

/// 1000 to 9999, each as likely as any other. Some phones take a PIN for a number,
/// so it never starts with a zero.
fn new_pin() -> io::Result<String> {
    loop {
        let mut bytes = [0; 2];
        random(&mut bytes)?;
        let number = u16::from_le_bytes(bytes);
        if number < 63_000 {
            return Ok((1000 + number % 9000).to_string());
        }
    }
}

/// Six digits, like the original's.
fn new_request() -> io::Result<u32> {
    let mut bytes = [0; 4];
    random(&mut bytes)?;
    Ok(100_000 + u32::from_le_bytes(bytes) % 900_000)
}

/// A field that a phone sends as a text or as a number.
fn text(body: &Value, field: &str) -> Result<String, Refusal> {
    let text = match &body[field] {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => return Err(Refusal::INVALID_PARAMETER),
    };
    let plain = !text.trim().is_empty() && !text.chars().any(char::is_control);
    if !plain || text.len() > NAME_LIMIT {
        return Err(Refusal::INVALID_PARAMETER);
    }
    Ok(text)
}

fn failed(_: io::Error) -> Refusal {
    Refusal::FAILURE
}

/// Close the TV's window. After a success the TV says so with a sound.
fn close(tv: &mut impl Tv, paired: bool) {
    let word = if paired { "PAIRED" } else { "" };
    // If this fails, the window closes with the TV's next one.
    let _ = tv.write("pairing/stop", "T_STRING_V1", &word.into());
}

impl Pairing {
    /// When the window has to close.
    pub fn deadline(&self) -> Option<Instant> {
        self.attempt.as_ref().map(|attempt| attempt.until)
    }

    pub fn expire(&mut self, tv: &mut impl Tv, now: Instant) {
        if self.deadline().is_some_and(|until| now >= until) {
            self.end(tv, false);
        }
    }

    fn end(&mut self, tv: &mut impl Tv, paired: bool) {
        if self.attempt.take().is_some() {
            close(tv, paired);
        }
    }

    /// Answer a request, or return `None` if its path is not about pairing.
    pub fn answer(
        &mut self,
        tv: &mut impl Tv,
        phones: &mut Phones,
        now: Instant,
        (method, path, body): (&str, &str, &[u8]),
    ) -> Option<Reply> {
        if ![START, PAIR, CANCEL].contains(&path) {
            return None;
        }
        let mut fields = Map::new();
        let outcome = match (method, serde_json::from_slice(body)) {
            ("PUT", Ok(body)) => {
                self.expire(tv, now);
                let item = match path {
                    START => self.start(tv, phones, now, &body),
                    PAIR => self.pair(tv, phones, now, &body),
                    _ => self.cancel(tv, &body).map(|()| Value::Null),
                };
                item.map(|item| {
                    if !item.is_null() {
                        fields.insert("ITEM".to_owned(), item);
                    }
                })
            }
            ("PUT", Err(_)) => return Some(Reply::unreadable(path)),
            _ => Err(Refusal::NOT_SUPPORTED),
        };
        Some(Reply::new(path, outcome, fields))
    }

    fn start(
        &mut self,
        tv: &mut impl Tv,
        phones: &Phones,
        now: Instant,
        body: &Value,
    ) -> Result<Value, Refusal> {
        let (id, name) = (text(body, "DEVICE_ID")?, text(body, "DEVICE_NAME")?);
        let other = self.attempt.as_ref().is_some_and(|open| open.id != id);
        if other || self.rest.is_some_and(|end| now < end) {
            return Err(Refusal::BLOCKED);
        }
        if !phones.room(&id) {
            return Err(Refusal::TOO_MANY_PAIRED_DEVICES);
        }
        // The phone asks again, for example after its app was closed.
        self.end(tv, false);
        let attempt = Attempt {
            id,
            name,
            pin: new_pin().map_err(failed)?,
            request: new_request().map_err(failed)?,
            until: now + OPEN,
        };
        tv.write("pairing/start", "T_STRING_V1", &attempt.pin.as_str().into())?;
        let item = json!({"CHALLENGE_TYPE": PIN, "PAIRING_REQ_TOKEN": attempt.request});
        self.attempt = Some(attempt);
        Ok(item)
    }

    fn pair(
        &mut self,
        tv: &mut impl Tv,
        phones: &mut Phones,
        now: Instant,
        body: &Value,
    ) -> Result<Value, Refusal> {
        let (id, given) = (text(body, "DEVICE_ID")?, text(body, "RESPONSE_VALUE")?);
        let (kind, request) = (
            text(body, "CHALLENGE_TYPE")?,
            text(body, "PAIRING_REQ_TOKEN")?,
        );
        let attempt = self.attempt.as_mut().ok_or(Refusal::INVALID_PARAMETER)?;
        let same = attempt.id == id && request == attempt.request.to_string();
        if !same || kind != PIN.to_string() {
            return Err(Refusal::PAIRING_DENIED);
        }
        if given.trim() == attempt.pin {
            let key = phones.add(&attempt.id, &attempt.name);
            self.end(tv, key.is_ok());
            let key = key.map_err(failed)?;
            *self = Self::default();
            return Ok(json!({"AUTH_TOKEN": key}));
        }
        self.wrong += 1;
        if self.wrong < TRIES {
            attempt.until += LONGER;
            return Err(Refusal::CHALLENGE_INCORRECT);
        }
        self.end(tv, false);
        self.wrong = 0;
        self.rest = Some(now + self.pause);
        self.pause = LONGEST.min(self.pause * 2);
        Err(Refusal::MAX_CHALLENGES_EXCEEDED)
    }

    /// A phone can only close its own window. Without one there is nothing to do.
    fn cancel(&mut self, tv: &mut impl Tv, body: &Value) -> Result<(), Refusal> {
        let id = text(body, "DEVICE_ID")?;
        if self.attempt.as_ref().is_some_and(|open| open.id != id) {
            return Err(Refusal::PAIRING_DENIED);
        }
        self.end(tv, false);
        Ok(())
    }
}
