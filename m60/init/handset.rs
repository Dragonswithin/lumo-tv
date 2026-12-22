// SPDX-License-Identifier: GPL-2.0-or-later
//! The original Lumo setup challenge and transport-bound phone grant.
//! The two TV labs share these rules. Neither screen owns a pairing store.
use crate::tv::Link;
use ring::digest;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

const BAD: &str = "INVALID_PARAMETER";
const DENIED: &str = "PAIRING_DENIED";
const TTL: Duration = Duration::from_secs(90);
type Reply = Result<Value, &'static str>;

#[derive(Clone, Copy)]
pub struct Grant {
    pub link: Link,
    pub(crate) verifier: [u8; 32],
}

impl Grant {
    pub fn new(link: Link, token: &str) -> Self {
        let hash = digest::digest(&digest::SHA256, token.as_bytes());
        Self {
            link,
            verifier: hash.as_ref().try_into().unwrap(),
        }
    }

    pub fn accepts(&self, link: Link, token: &str) -> bool {
        self.link == link
            && token.len() == 64
            && bool::from(self.verifier.ct_eq(&Self::new(link, token).verifier))
    }
}

struct Challenge {
    link: Link,
    id: String,
    request: u32,
    pin: String,
    expires: Instant,
    remaining: u8,
}

#[derive(Default)]
pub struct Pairing {
    challenge: Option<Challenge>,
    blocked_until: Option<Instant>,
}

fn random<const N: usize>() -> Result<[u8; N], &'static str> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|_| "BUSY")?;
    Ok(b)
}

fn identity(body: &Value) -> Result<&str, &'static str> {
    let id = body["DEVICE_ID"].as_str().ok_or(BAD)?;
    let name = body["DEVICE_NAME"].as_str().ok_or(BAD)?;
    if [id, name]
        .iter()
        .any(|s| s.trim().is_empty() || s.len() > 128 || s.chars().any(char::is_control))
    {
        return Err(BAD);
    }
    Ok(id)
}

impl Pairing {
    pub fn pin(&self) -> Option<&str> {
        self.challenge.as_ref().map(|c| c.pin.as_str())
    }
    pub fn expires(&self) -> Option<Instant> {
        self.challenge.as_ref().map(|c| c.expires)
    }

    pub fn expire(&mut self, selected: Option<Link>, now: Instant) {
        if self
            .challenge
            .as_ref()
            .is_some_and(|c| Some(c.link) != selected)
            || self.expires().is_some_and(|t| now >= t)
        {
            self.challenge = None;
        }
    }

    pub fn start(&mut self, link: Link, body: &Value, now: Instant) -> Reply {
        self.expire(Some(link), now);
        let id = identity(body)?;
        if self.blocked_until.is_some_and(|t| now < t) {
            return Err("BLOCKED");
        }
        if self.challenge.is_some() {
            return Err("BUSY");
        }
        let code = crate::pin::generate()?;
        let request = u32::from_le_bytes(random()?) & 0x7fff_ffff;
        self.challenge = Some(Challenge {
            link,
            id: id.into(),
            request,
            pin: format!("{code:04}"),
            expires: now + TTL,
            remaining: 3,
        });
        Ok(json!({"ITEM":{"CHALLENGE_TYPE":1,"PAIRING_REQ_TOKEN":request}}))
    }

    pub fn pair(
        &mut self,
        link: Link,
        body: &Value,
        now: Instant,
    ) -> Result<(Grant, Value), &'static str> {
        self.expire(Some(link), now);
        // Only the start carries a name. Like the stock software, accept a
        // reply without one: Home Assistant sends just the ID here.
        let id = body["DEVICE_ID"].as_str().ok_or(BAD)?;
        let c = self.challenge.as_mut().ok_or(DENIED)?;
        if c.id != id || body["PAIRING_REQ_TOKEN"] != c.request || body["CHALLENGE_TYPE"] != 1 {
            return Err(DENIED);
        }
        let code = body["RESPONSE_VALUE"].as_str().ok_or(BAD)?;
        if !bool::from(code.as_bytes().ct_eq(c.pin.as_bytes())) {
            c.remaining -= 1;
            if c.remaining == 0 {
                self.challenge = None;
                self.blocked_until = Some(now + TTL);
                return Err("MAX_CHALLENGES_EXCEEDED");
            }
            return Err(DENIED);
        }
        let token: String = random::<32>()?.iter().map(|b| format!("{b:02x}")).collect();
        self.challenge = None;
        let grant = Grant::new(link, &token);
        Ok((grant, json!({"ITEM":{"AUTH_TOKEN":token}})))
    }

    pub fn cancel(&mut self, link: Link, b: &Value) -> Reply {
        let id = identity(b)?;
        if self
            .challenge
            .as_ref()
            .is_some_and(|c| c.link != link || c.id != id)
        {
            return Err(DENIED);
        }
        self.challenge = None;
        Ok(json!({}))
    }
}
