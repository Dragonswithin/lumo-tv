// SPDX-License-Identifier: GPL-2.0-or-later
//! `Room` is a TV in a living room: the synthetic one, a window that a person can see,
//! and a clock that only the tests move. It does everything that the main loop does
//! around `Service`.
use super::synthetic::{INPUTS, Synthetic};
use super::{Glass, RETURNED, Scratch, result};
use lumo_home::Page;
use lumo_home::fastcgi::Outcome;
use lumo_home::remote::KEYS;
use lumo_home::tv::Reply;
use lumo_service::event::Event;
use lumo_service::extras::Extras;
use lumo_service::launcher::Launcher;
use lumo_service::pairing::Pairing;
use lumo_service::phones::Phones;
use lumo_service::picture::Picture;
use lumo_service::programs::Programs;
use lumo_service::service::Service;
use lumo_service::window::Window;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::time::{Duration, Instant};

pub const HOME: (u64, u64) = (4, 15);
pub const UP: (u64, u64) = (3, 8);
pub const DOWN: (u64, u64) = (3, 0);
pub const RIGHT: (u64, u64) = (3, 7);
pub const OK: (u64, u64) = (3, 2);
pub const BACK: (u64, u64) = (4, 0);
pub const EXIT: (u64, u64) = (4, 3);
pub const MENU: (u64, u64) = (4, 8);
pub const LOUDER: (u64, u64) = (5, 1);

/// The only group that a program without special rights can give a file to.
pub fn own_group() -> u32 {
    fs::metadata("/proc/self").unwrap().gid()
}

pub struct Room {
    pub service: Service<Synthetic, Glass>,
    pub scratch: Scratch,
    /// The key of a paired phone.
    pub key: String,
    pub now: Instant,
}

impl Room {
    pub fn new() -> Self {
        Self::with(|_| {})
    }

    /// `prepare` can leave files in the scratch folder first.
    pub fn with(prepare: impl FnOnce(&Scratch)) -> Self {
        let scratch = Scratch::new();
        prepare(&scratch);
        let folder = scratch.folder();
        let mut phones = Phones::read(folder.clone(), &scratch.path("none")).0;
        let key = phones.add("phone", "Phone").unwrap();
        let mut tv = Synthetic::new();
        tv.set("tv_settings/cast/tos_accepted", "TRUE".into());
        let programs = Programs::new().unwrap();
        programs
            .publish(&scratch.path("word"), own_group())
            .unwrap();
        let service = Service {
            tv,
            launcher: Launcher::new(Glass::default()),
            phones,
            programs,
            extras: Extras::new(folder),
            pairing: Pairing::default(),
            picture: Picture::default(),
        };
        Self {
            service,
            scratch,
            key,
            now: Instant::now(),
        }
    }

    /// Everything that the main loop does after an event.
    pub fn after(&mut self) {
        self.service.arrange(self.now);
        self.finish();
    }

    /// Bring the window up to date. It answers at once.
    fn finish(&mut self) {
        while self.draw() {
            self.service.launcher.receipt(self.now);
            self.service.expire(self.now);
        }
    }

    pub fn draw(&mut self) -> bool {
        self.service.launcher.draw(self.now);
        self.service.launcher.window.due().is_some()
    }

    pub fn wait(&mut self, milliseconds: u64) {
        self.now += Duration::from_millis(milliseconds);
        self.service.expire(self.now);
        self.finish();
    }

    pub fn event(&mut self, event: Event) {
        self.service.event(event, self.now);
        self.after();
    }

    pub fn ask(
        &mut self,
        key: Option<&str>,
        (method, uri): (&str, &str),
        body: Value,
    ) -> Result<Reply, Outcome> {
        let body = match body {
            Value::Null => String::new(),
            body => body.to_string(),
        };
        let request = (method, uri, body.as_bytes());
        let reply = self.service.route(false, key, request, self.now);
        self.service.arrange(self.now);
        // The main loop looks at the time before it draws.
        self.service.expire(self.now);
        self.finish();
        reply
    }

    pub fn phone(&mut self, request: (&str, &str), body: Value) -> Reply {
        let key = self.key.clone();
        self.ask(Some(&key), request, body).unwrap()
    }

    pub fn press(&mut self, keys: &[(u64, u64)]) {
        for (set, code) in keys {
            let key = json!({"CODESET": set, "CODE": code, "ACTION": "KEYPRESS"});
            let reply = self.phone(("PUT", KEYS), json!({"KEYLIST": [key]}));
            assert_eq!(result(&reply), "SUCCESS");
        }
    }

    pub fn page(&self) -> Page {
        let page = self.service.launcher.page();
        let seen = self.service.launcher.window.visible.is_some();
        assert_eq!(page != Page::Closed, seen, "{page:?}");
        page
    }

    /// The input that the TV shows.
    pub fn input(&self) -> String {
        let rows = &self.service.tv.values[INPUTS].as_ref().unwrap().value;
        let mut rows = rows.as_array().unwrap().iter();
        let row = rows.find(|row| row["SELECTED"] == true).unwrap();
        row["CNAME"].as_str().unwrap().to_owned()
    }

    /// Keys that the TV got back from its manager.
    pub fn returned(&self) -> Vec<&Value> {
        let writes = self.service.tv.writes.iter();
        let returned = writes.filter(|write| write.0 == RETURNED);
        returned.map(|write| &write.2).collect()
    }
}
