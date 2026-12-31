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
#[cfg(feature = "bluetooth-setup")]
use crate::setup::Setup;
use crate::state::State;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::time::Instant;

pub(crate) mod keyboard;
pub(crate) mod library;
pub(crate) mod pointer;

const PLAYER: &str = "/lumo/player";
const BLUETOOTH: &str = "/lumo/bluetooth";
const VOLUME: &str = "/lumo/volume";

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
    /// The first pairing over Bluetooth.
    #[cfg(feature = "bluetooth-setup")]
    pub setup: Setup,
    /// How much the assistants change at the moment.
    pub pace: mcp::Pace,
    /// Recent touchpad requests across both transports. Only their times.
    pub pointers: VecDeque<Instant>,
    /// The same for typing into the desktop.
    pub keyboards: VecDeque<Instant>,
    pub(crate) library: library::Visits,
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
        self.deliver_over(request, now, pending, false)
    }

    pub(crate) fn deliver_over(
        &mut self,
        request: &Request,
        now: Instant,
        pending: Option<Pending>,
        radio: bool,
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
            if path != library::PATH
                && self.phones.waiting()
                && request.key.as_ref().is_some_and(|key| !key.is_empty())
            {
                return Delivery::Now(Reply::bare(200, Refusal::BUSY));
            }
            return Delivery::Now(Reply::bare(403, Refusal::REQUIRES_PAIRING));
        }
        #[cfg(feature = "bluetooth-setup")]
        if let Some(key) = request.key.as_ref().filter(|_| !is_open || phone.is_some()) {
            self.phones.claim(key, now);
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
        if path == pointer::PATH {
            return Delivery::Now(pointer::answer(self, request, now));
        }
        if path == keyboard::PATH {
            return Delivery::Now(keyboard::answer(self, request, now));
        }
        if path == library::PATH {
            return Delivery::Now(library::answer(self, request, query, now, radio));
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
            PLAYER => player_transport(&mut *self.base, None),
            VOLUME => {
                let lines = self.base.ask(&json!({"order":"volume-target"}))?;
                let [line] = lines.as_slice() else {
                    return Err(Refusal::FAILURE);
                };
                let Some(target @ ("TV" | "SOUNDBAR" | "NONE")) = line["volume-target"].as_str()
                else {
                    return Err(Refusal::FAILURE);
                };
                let item = json!({"VERSION":1, "TARGET":target});
                Ok(Fields::from_iter([("ITEM".into(), item)]))
            }
            BLUETOOTH => {
                let lines = self.base.ask(&json!({"order":"bluetooth-remote"}))?;
                crate::bluetooth::item(&lines)
            }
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
            // Only this path has already checked a controller token. Never
            // use the client's clock or take a role from a request field.
            keys::PATH => {
                let received = lumo_line::controller_time()
                    .and_then(|stamp| stamp.checked_sub(now.elapsed().as_nanos().try_into().ok()?));
                keys::press(base, body, received)
            }
            PLAYER => player_transport(base, Some(body)).map(|reply| *fields = reply),
            inputs::APP | inputs::APPS | VOLUME => Err(Refusal::READ_ONLY_ERROR),
            pairing::START | pairing::PAIR | pairing::CANCEL => {
                let pairing = &mut self.pairing;
                let item = pairing.answer(base, &mut self.phones, now, (path, body))?;
                self.library.refresh(&self.phones, base, now);
                fields.extend(item.map(|item| ("ITEM".into(), item)));
                Ok(())
            }
            about::DEVICE | about::POWER => Err(Refusal::NOT_SUPPORTED),
            _ => Err(Refusal::URI_NOT_FOUND),
        }
        .map(|_| None)
    }

    pub(crate) fn refresh_library(&mut self) {
        self.library
            .refresh(&self.phones, &mut *self.base, Instant::now());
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
        #[cfg(feature = "bluetooth-setup")]
        if let Some(answer) = self.setup_page(line, Instant::now()) {
            return answer;
        }
        let answer = crate::pages::answer(&mut self.phones, line);
        self.refresh_library();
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
        let times = self
            .pairing
            .deadline()
            .into_iter()
            .chain(order)
            .chain(self.library.deadline());
        #[cfg(feature = "bluetooth-setup")]
        let times = times
            .chain(self.setup.deadline())
            .chain(self.phones.unclaimed_deadline());
        times.min()
    }

    /// Do what has its time now.
    pub fn go_on(&mut self, now: Instant) {
        self.pairing.expire(&mut *self.base, now);
        self.library.expire(&mut *self.base, now);
        #[cfg(feature = "bluetooth-setup")]
        {
            self.expire_setup(now);
            self.phones.pass_unclaimed(now);
        }
        while let Some((_, order)) = self.later.pop_front_if(|(time, _)| *time <= now) {
            self.change_connection(&order);
        }
    }

    /// Leave nothing on the screen, and no order behind.
    pub fn end(&mut self) {
        self.pairing.end(&mut *self.base);
        self.library.end(&mut *self.base);
        #[cfg(feature = "bluetooth-setup")]
        self.phones.end_unclaimed(Instant::now());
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

/// Base issues a new ID for each item. A delayed button press must carry
/// the ID the phone saw, even when the next song has already started.
fn player_id(value: &Value) -> bool {
    let Some(id) = value.as_str().filter(|id| id.len() <= 62) else {
        return false;
    };
    let mut parts = id.split('.');
    (0..3).all(|_| {
        parts.next().is_some_and(|part| {
            part.bytes().all(|b| b.is_ascii_digit()) && part.parse::<u64>().is_ok()
        })
    }) && parts.next().is_none()
}

/// Only a paired controller reaches here. One order per read or button
/// press, with no retry, and no copy of the current title kept in Phone.
fn player_transport(base: &mut dyn Program, body: Option<&Value>) -> Result<Fields, Refusal> {
    let mut order = json!({"order":"transport"});
    if let Some(body) = body {
        let fields = body.as_object().ok_or(Refusal::INVALID_PARAMETER)?;
        let action = body["action"].as_str().ok_or(Refusal::INVALID_PARAMETER)?;
        match action {
            "seek" if fields.len() == 3 && body["position_ms"].is_u64() => {
                order["position_ms"] = body["position_ms"].clone();
            }
            "play" | "pause" | "previous" | "next" | "stop" if fields.len() == 2 => {}
            _ => return Err(Refusal::INVALID_PARAMETER),
        }
        if !player_id(&body["id"]) {
            return Err(Refusal::INVALID_PARAMETER);
        }
        order["action"] = action.into();
        order["id"] = body["id"].clone();
    }
    let lines = base.ask(&order)?;
    let [line] = lines.as_slice() else {
        return Err(Refusal::FAILURE);
    };
    let item = &line["transport"];
    let item = match item["state"].as_str() {
        Some("idle") => json!({"state":"idle"}),
        Some("opening" | "plays" | "paused" | "waits") => player_item(item)?,
        _ => return Err(Refusal::FAILURE),
    };
    Ok(Fields::from_iter([("ITEM".into(), item)]))
}

/// Do not forward other fields of a local reply to the network.
fn player_item(item: &Value) -> Result<Value, Refusal> {
    if !player_id(&item["id"])
        || !matches!(
            item["kind"].as_str(),
            Some("song" | "film" | "video" | "chapter")
        )
        || !item["position_ms"].is_u64()
        || !item
            .get("length_ms")
            .is_some_and(|v| v.is_null() || v.is_u64())
        || !["seekable", "previous", "next"]
            .iter()
            .all(|&key| item[key].is_boolean())
        || !["title", "about"]
            .iter()
            .all(|&key| item[key].as_str().is_some_and(|v| v.chars().count() <= 64))
    {
        return Err(Refusal::FAILURE);
    }
    let names = [
        "state",
        "id",
        "kind",
        "position_ms",
        "length_ms",
        "seekable",
        "title",
        "about",
        "previous",
        "next",
    ];
    Ok(Value::Object(Fields::from_iter(
        names.map(|key| (key.into(), item[key].clone())),
    )))
}

#[cfg(test)]
pub(crate) mod tests;
