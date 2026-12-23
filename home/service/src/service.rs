// SPDX-License-Identifier: GPL-2.0-or-later
//! Everything that Lumo's manager does, apart from waiting for the next thing to do.
//!
//! `answer` decides who may ask what:
//!
//! - Anyone in the home network may ask what this TV is and whether it is on, and may
//!   start to pair (pairing.rs).
//! - A paired phone may use Lumo Home first and then everything in `smartcast::answer`.
//! - A client that belongs to an optional part goes through that part, which asks its own
//!   questions with the rights of a paired phone. While the part is off or broken, its
//!   client gets no answer and cannot pair. It stays paired, though. extras.rs says what
//!   happens if nobody can tell whose part it is.
//! - The TV's own programs have rules of their own (programs.rs).
//!
//! `event` handles what the TV tells its manager. main.rs waits for requests and events
//! and calls `arrange` after each of them. `expire` does that itself once something is
//! due. This file does no I/O of its own, so tests can use it with a synthetic TV and
//! window.
use crate::event::Event;
use crate::extras::Extras;
use crate::launcher::Launcher;
use crate::pairing::{self, Pairing};
use crate::phones::Phones;
use crate::picture::Picture;
use crate::programs::Programs;
use crate::television::{Host, Television};
use crate::window::Window;
use lumo_home::fastcgi::{Outcome, Request};
use lumo_home::remote::{INPUT, KEYS, LAUNCH, success};
use lumo_home::tv::{Reply, Tv};
use lumo_home::{Page, smartcast};
use serde_json::{Map, Value};
use std::time::Instant;

/// Requests of the TV's own programs come from here.
const LOCAL: &str = "127.0.0.1";
const SETTINGS: &str = "/menu_native/";

pub struct Service<T, W> {
    pub tv: T,
    pub launcher: Launcher<W>,
    pub phones: Phones,
    pub programs: Programs,
    pub extras: Extras,
    pub pairing: Pairing,
    pub picture: Picture,
}

/// A paired phone's request, or one that an optional part makes for its client.
struct Wanted<'a> {
    method: &'a str,
    uri: &'a str,
    body: &'a [u8],
}

impl Wanted<'_> {
    fn answer<T: Tv, W: Window>(
        &self,
        tv: &mut Television<T>,
        launcher: &mut Launcher<W>,
        now: Instant,
    ) -> Result<Reply, Outcome> {
        let request = (self.method, self.uri);
        if request == ("PUT", KEYS)
            && let Ok(body) = serde_json::from_slice(self.body)
            && launcher.press(tv, &body, now)
        {
            return Ok(Reply::new(KEYS, Ok(()), Map::new()));
        }
        let reply = smartcast::answer(tv, true, self.method, self.uri, self.body)?;
        if [("PUT", LAUNCH), ("PUT", INPUT)].contains(&request) && success(&reply.body) {
            // The phone wants to see something else now.
            launcher.make_way(now);
        }
        Ok(reply)
    }
}

impl<T: Host, W: Window> Service<T, W> {
    /// Answer one request of the TV's web server.
    pub fn answer(&mut self, request: &Request, now: Instant) -> Result<Reply, Outcome> {
        let text = |name| request.field(name).map(std::str::from_utf8).transpose();
        let text = |name| text(name).map_err(|_| Outcome::Unsupported);
        let method = text("REQUEST_METHOD")?.unwrap_or_default();
        let uri = text("REQUEST_URI")?.unwrap_or_default();
        let key = text("HTTP_AUTH")?.or(text("HTTP_SESSION")?);
        let local = text("REMOTE_ADDR")? == Some(LOCAL);
        self.route(local, key, (method, uri, request.body()), now)
    }

    /// The same for a request that is taken apart. `key` is the one that it brought.
    pub fn route(
        &mut self,
        local: bool,
        key: Option<&str>,
        (method, uri, body): (&str, &str, &[u8]),
        now: Instant,
    ) -> Result<Reply, Outcome> {
        let phone = key.and_then(|key| self.phones.find(key));
        let client = phone.map(|phone| phone.id.clone());
        let Self {
            tv,
            launcher,
            phones,
            programs,
            extras,
            pairing,
            picture: _,
        } = self;
        let mut tv = Television { tv, phones };
        if local && let Some(reply) = programs.answer(&mut tv, key, (method, uri)) {
            return Ok(reply);
        }
        // Only settings have options. Some clients add their own everywhere.
        let path = uri.split('?').next().unwrap_or_default();
        let uri = if uri.starts_with(SETTINGS) { uri } else { path };
        if path == pairing::START {
            let body: Value = serde_json::from_slice(body).unwrap_or_default();
            let extra = body["DEVICE_ID"].as_str().and_then(|id| extras.of(id));
            if extra.is_some_and(|extra| !extra.available(now)) {
                return Err(Outcome::Unavailable);
            }
        }
        let Television { tv: host, phones } = &mut tv;
        if let Some(reply) = pairing.answer(*host, phones, now, (method, path, body)) {
            if path == pairing::START && success(&reply.body) {
                // The TV shows the PIN below Lumo's own window.
                launcher.leave(now);
            }
            return Ok(reply);
        }
        let Some(client) = client else {
            return smartcast::answer(&mut tv, false, method, uri, body);
        };
        let Some(extra) = extras.of(&client) else {
            return Wanted { method, uri, body }.answer(&mut tv, launcher, now);
        };
        let given = match body {
            [] => Value::Null,
            body => match serde_json::from_slice(body) {
                Ok(given) => given,
                Err(_) => return Ok(Reply::unreadable(path)),
            },
        };
        let reply = extra.answer(now, method, uri, &given, |question| {
            let text = |name| question[name].as_str().unwrap_or_default();
            let body = match &question["body"] {
                Value::Null => String::new(),
                body => body.to_string(),
            };
            let wanted = Wanted {
                method: text("method"),
                uri: text("path"),
                body: body.as_bytes(),
            };
            let reply = wanted.answer(&mut tv, launcher, now);
            reply.map(|reply| reply.body).unwrap_or_default()
        });
        let mut body = reply.filter(Value::is_object).ok_or(Outcome::Unavailable)?;
        body["URI"] = path.into();
        Ok(Reply { code: 200, body })
    }

    /// Handle what the TV has told its manager.
    pub fn event(&mut self, event: Event, now: Instant) {
        let phones = &mut self.phones;
        let mut tv = Television {
            tv: &mut self.tv,
            phones,
        };
        let launcher = &mut self.launcher;
        let returned = match event {
            // The arrows of the TV's own remote do not reach Lumo Home, so the key that
            // has opened it has to close it as well.
            Event::Home if launcher.page() != Page::Closed => return launcher.step_aside(now),
            Event::Home => return launcher.open(&mut tv, now),
            Event::Keys(keys) => keys,
            Event::Open(app) => return launcher.stand_in(&mut tv, &app, now),
            Event::Screen => return launcher.changed(&mut tv, now),
            Event::Power(on) => return launcher.power(on, now),
            Event::Menu(open) => return launcher.menu(open, now),
            Event::Picture => return self.picture.changed(now),
            Event::Missed => {
                self.picture.changed(now);
                return launcher.missed(&mut tv, now);
            }
        };
        // Whatever happens, the TV gets its key only once.
        let _ = self.tv.give_back(&returned);
    }

    /// Whatever has to follow a request, an event or a deadline, once that is answered.
    pub fn arrange(&mut self, now: Instant) {
        self.launcher
            .arrange(&mut self.extras, &mut self.phones, now);
        let pin = self.pairing.deadline().is_some();
        let mut tv = Television {
            tv: &mut self.tv,
            phones: &mut self.phones,
        };
        self.launcher.come_back(&mut tv, pin, now);
    }

    pub fn deadline(&self) -> Option<Instant> {
        let times = [
            self.pairing.deadline(),
            self.launcher.deadline(),
            self.picture.deadline(),
        ];
        times.into_iter().flatten().min()
    }

    /// Do what the time demands.
    pub fn expire(&mut self, now: Instant) {
        if self.deadline().is_none_or(|due| now < due) {
            return;
        }
        self.pairing.expire(&mut self.tv, now);
        self.picture.expire(&mut self.tv, now);
        let mut tv = Television {
            tv: &mut self.tv,
            phones: &mut self.phones,
        };
        self.launcher.expire(&mut tv, now);
        self.arrange(now);
    }
}
