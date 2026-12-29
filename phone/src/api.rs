// SPDX-License-Identifier: GPL-2.0-or-later
//! Answers the requests of the phones, and decides who may ask for what.
//!
//! A paired phone may ask for everything. Anyone else in the home network can only ask
//! which TV this is and whether it is on, and can start to pair a phone. An assistant has a
//! path of its own, see `mcp`, and its key opens nothing else.
//!
//! These are the commands of the TV's original interface, so that every program that was
//! made for it goes on working. docs/phone-api.md describes them.
use crate::about;
use crate::device::Device;
use crate::http::Request;
use crate::inputs;
use crate::keys;
use crate::launch;
use crate::mcp;
use crate::network::Choice;
use crate::pairing::{self, Pairing};
use crate::phones::{Phones, Rights};
use crate::program::Program;
use crate::reply::{Delivery, Fields, Pending, Refusal, Reply};
use crate::settings::{self, Place};
use crate::state::State;
use serde_json::Value;
use std::collections::VecDeque;
use std::time::Instant;

pub struct Interface {
    pub base: Box<dyn Program>,
    pub net: Box<dyn Program>,
    /// What a phone wants to join, until it sends the passphrase.
    pub choice: Option<Choice>,
    /// Orders for `lumo-net`, each with its time. One of them can end the connection of the
    /// phone that wants it, so the answer leaves first.
    pub later: VecDeque<(Instant, Value)>,
    pub phones: Phones,
    pub pairing: Pairing,
    /// How much the assistants change at the moment.
    pub pace: mcp::Pace,
    pub device: Device,
}

impl Interface {
    #[cfg(test)]
    pub(crate) fn answer(&mut self, request: &Request, now: Instant) -> Reply {
        let Delivery::Now(reply) = self.deliver(request, now, None) else {
            panic!("this request needs confirmation")
        };
        reply
    }

    pub(crate) fn deliver(
        &mut self,
        request: &Request,
        now: Instant,
        pending: Option<Pending>,
    ) -> Delivery {
        self.retry_phones(now);
        let (path, query) = request.uri.split_once('?').unwrap_or((&request.uri, ""));
        if path == mcp::PATH {
            return Delivery::Now(mcp::answer(self, request, now));
        }
        let method = request.method.as_str();
        let is_open = match path {
            about::DEVICE | about::POWER => method == "GET",
            pairing::START | pairing::PAIR | pairing::CANCEL => true,
            _ => false,
        };
        let phone = request.key.as_ref().and_then(|key| self.phones.find(key));
        if !is_open && phone.is_none_or(|phone| phone.rights != Rights::Control) {
            if self.phones.waiting() && request.key.as_ref().is_some_and(|key| !key.is_empty()) {
                return Delivery::Now(Reply::bare(200, Refusal::BUSY));
            }
            return Delivery::Now(Reply::bare(403, Refusal::REQUIRES_PAIRING));
        }
        // Recheck control rights on every visit, including the one
        // that could choose an app after another client removed a phone.
        if let Some(pending) = pending {
            return match pending {
                Pending::Launch(launch) => launch::reply(&mut *self.base, now, &[], Some(launch)),
                Pending::Captions(change) => change.confirm(self, now, path),
            };
        }
        if path == launch::PATH && method == "PUT" {
            return launch::reply(&mut *self.base, now, &request.body, None);
        }
        let mut fields = Fields::new();
        let outcome = match method {
            "GET" => self.show(path, query).map(|found| fields = found),
            "PUT" => match serde_json::from_slice(&request.body) {
                Ok(body) => match self.change(path, &body, now, &mut fields) {
                    Ok(Some(change)) => return Delivery::Later(Pending::Captions(change)),
                    other => other.map(|_| ()),
                },
                Err(_) => return Delivery::Now(Reply::unreadable(path)),
            },
            _ => Err(Refusal::NOT_SUPPORTED),
        };
        Delivery::Now(Reply::new(path, outcome, fields))
    }

    fn show(&mut self, path: &str, query: &str) -> Result<Fields, Refusal> {
        if let Some(place) = Place::find(path) {
            return settings::list(&self.now(place)?, place, query);
        }
        match path {
            about::DEVICE => Ok(about::device(&self.device)),
            about::POWER => about::power(&mut *self.base),
            inputs::APPS => inputs::installed(&mut *self.base),
            inputs::APP => inputs::current_app(&State::ask(&mut *self.base)?),
            launch::PATH | keys::PATH | pairing::START | pairing::PAIR | pairing::CANCEL => {
                Err(Refusal::NOT_SUPPORTED)
            }
            _ => Err(Refusal::URI_NOT_FOUND),
        }
    }

    fn change(
        &mut self,
        path: &str,
        body: &Value,
        now: Instant,
        fields: &mut Fields,
    ) -> Result<Option<settings::CaptionChange>, Refusal> {
        if let Some(place) = Place::find(path) {
            return self.change_setting(place, body, fields, now);
        }
        let base = &mut *self.base;
        match path {
            keys::PATH => keys::press(base, body),
            inputs::APP | inputs::APPS => Err(Refusal::READ_ONLY_ERROR),
            pairing::START | pairing::PAIR | pairing::CANCEL => {
                let pairing = &mut self.pairing;
                let item = pairing.answer(base, &mut self.phones, now, (path, body))?;
                fields.extend(item.map(|item| ("ITEM".into(), item)));
                Ok(())
            }
            about::DEVICE | about::POWER => Err(Refusal::NOT_SUPPORTED),
            _ => Err(Refusal::URI_NOT_FOUND),
        }
        .map(|_| None)
    }

    fn retry_phones(&mut self, now: Instant) {
        // Do not change the pairing list between showing and accepting a PIN.
        if self.pairing.deadline().is_none() {
            self.phones.retry(now);
        }
    }

    /// A private page of Phone Control in the TV menu. Apply a local
    /// revocation before serving another network request.
    pub(crate) fn page(&mut self, line: &str) -> Vec<String> {
        self.retry_phones(Instant::now());
        let answer = crate::pages::answer(&mut self.phones, line);
        self.pairing.reconsider(&mut *self.base, &self.phones);
        answer
    }

    /// The name of the TV, if the base answers.
    pub fn name(&mut self) -> Option<String> {
        let state = State::ask(&mut *self.base).ok()?;
        Some(state.name().into())
    }

    /// When there is something to do even if nobody asks.
    pub fn deadline(&self) -> Option<Instant> {
        let order = self.later.front().map(|(time, _)| *time);
        self.pairing.deadline().into_iter().chain(order).min()
    }

    /// Do what has its time now.
    pub fn go_on(&mut self, now: Instant) {
        self.pairing.expire(&mut *self.base, now);
        while let Some((_, order)) = self.later.pop_front_if(|(time, _)| *time <= now) {
            self.change_connection(&order);
        }
    }

    /// Leave nothing on the screen, and no order behind.
    pub fn end(&mut self) {
        self.pairing.end(&mut *self.base);
        for (_, order) in std::mem::take(&mut self.later) {
            self.change_connection(&order);
        }
    }

    fn change_connection(&mut self, order: &Value) {
        if self.net.tell(order).is_err() {
            eprintln!("lumo-net does not take an order");
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
