// SPDX-License-Identifier: GPL-2.0-or-later
//! What the base asks Phone Control about a first pairing over Bluetooth, and its answers.
//!
//! `pass_setup` puts the questions into the session, `ask_setup` hands them to the same thread
//! that asks for pages of the menu, and `hear_setup` takes what comes back. An answer can be
//! late or missing: a code for a page that is gone is closed again, and one that somebody has
//! given up for another is not looked at. The bytes of a code are overwritten here as soon as
//! `Symbol` has them, and `main` does that with the line they came in. The copies that reading
//! the socket and its JSON leave behind are not.
use super::super::Tv;
use super::{CODE, NO_PROGRAM, NOT_SAVED, Stage, seconds};
use crate::guest::{Ask, Reply};
use crate::qr::{BYTES, Symbol};
use crate::settings::general::PHONE_CONTROL;
use lumo_line::erase::erase;
use lumo_line::json::{Value, read, read_hex};
use lumo_line::page::{Answer, Order};
use lumo_line::transport::CHANNEL;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What Phone Control hears, see `phone::setup`.
pub(super) const LANE: &str = "setup ";
pub(super) const OPEN: &str = "setup open";
/// How often to ask whether Phone Control still has the code.
pub(super) const CHECK: Duration = Duration::from_secs(2);
/// The pause before it is asked for a code again. It may be about to start.
const AGAIN: Duration = Duration::from_millis(300);

impl Tv {
    /// What Phone Control has to hear.
    pub(in crate::tv) fn ask_setup(&mut self) -> impl Iterator<Item = Ask> + use<> {
        let asks = std::mem::take(&mut self.setup.asks).into_iter();
        asks.map(|id| Ask {
            part: &PHONE_CONTROL,
            order: Order::Page(id),
        })
    }

    /// Whether a question for Phone Control is one of these. No page may ask them.
    pub(in crate::tv) fn is_setup(ask: &Ask) -> bool {
        ask.part == &PHONE_CONTROL && matches!(&ask.order, Order::Page(id) if id.starts_with(LANE))
    }

    /// Phone Control has answered.
    pub(in crate::tv) fn hear_setup(&mut self, reply: &Reply, now: Instant) -> bool {
        if !Self::is_setup(&reply.ask) {
            return false;
        }
        let Order::Page(id) = &reply.ask.order else {
            return true;
        };
        // Only the last line says so. The one before can have a secret, so nobody copies it.
        let end = reply.lines.as_ref().and_then(|lines| lines.last());
        let why = end.and_then(|end| Answer::read(std::slice::from_ref(end)).why);
        if id == OPEN {
            self.setup.opens = self.setup.opens.saturating_sub(1);
            // Another code has been asked for meanwhile, and this one ends with it.
            if self.setup.opens > 0 {
                return true;
            }
            let code = reply.lines.as_ref().and_then(|lines| Code::read(lines));
            self.take_code(code, why.as_deref(), now);
        } else if let Some(asked) = id.strip_prefix("setup check ")
            && let Stage::Code { ticket, check, .. } = &mut self.setup.stage
            && ticket == asked
        {
            if reply.lines.is_some() && why.is_none() {
                *check = Some(now + CHECK);
            } else {
                self.setup.close(Some(NO_PROGRAM));
            }
        }
        true
    }

    fn take_code(&mut self, code: Option<Code>, why: Option<&str>, now: Instant) {
        let address = self.radio.address;
        let Stage::Starting { ask, .. } = &mut self.setup.stage else {
            // The page is gone, and nobody will ever see this code.
            if let Some(code) = code {
                let ask = format!("{LANE}close {}", code.ticket);
                self.setup.asks.push(ask);
            }
            return;
        };
        match (code, address) {
            (Some(code), Some(address)) => {
                let until = now + CODE;
                self.setup.stage = Stage::Code {
                    symbol: Arc::new(code.symbol(address)),
                    ticket: code.ticket.clone(),
                    until,
                    left: seconds(until, now),
                    check: Some(now + CHECK),
                };
                crate::note!("Bluetooth setup: the code is on the screen");
            }
            _ if why.is_some() => self.setup.close(Some(NOT_SAVED)),
            _ => *ask = Some(now + AGAIN),
        }
    }
}

/// What Phone Control adds to a code: the secret, and by what a phone knows the TV.
struct Code {
    ticket: String,
    bytes: Vec<u8>,
}

impl Code {
    fn read(lines: &[String]) -> Option<Self> {
        let mut fields = read(lines.first()?)?;
        let mut take = |name| {
            let place = fields.iter().position(|(known, _)| known == name)?;
            match fields.swap_remove(place).1 {
                Value::Text(text) => Some(text),
                _ => None,
            }
        };
        let ticket = take("setup")?;
        let mut digits = take("code")?;
        let bytes = read_hex(&digits);
        lumo_line::erase::erase_text(&mut digits);
        let code = Self {
            ticket,
            bytes: bytes?,
        };
        let is_plain = code.ticket.len() == 16 && read_hex(&code.ticket).is_some();
        (is_plain && code.bytes.len() == 48).then_some(code)
    }

    fn symbol(&self, address: [u8; 6]) -> Symbol {
        let mut content = [0; BYTES];
        content[..4].copy_from_slice(b"LUMO");
        (content[4], content[5]) = (1, CHANNEL);
        content[6..12].copy_from_slice(&address);
        content[12..].copy_from_slice(&self.bytes);
        let symbol = Symbol::new(&content);
        erase(&mut content);
        symbol
    }
}

impl Drop for Code {
    fn drop(&mut self) {
        erase(&mut self.bytes);
    }
}
