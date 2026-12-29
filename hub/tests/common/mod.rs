// SPDX-License-Identifier: GPL-2.0-or-later
//! Virtual phone, current base and the Hub's real page protocol. Data
//! goes in a fresh directory for each test or headless drawing run.
use lumo_base::guest::{Ask, Reply};
use lumo_base::input::Input;
use lumo_base::screen::scene;
use lumo_base::settings::Settings;
use lumo_base::settings::general::{HUB, NETWORK, PHONE_CONTROL};
use lumo_base::signal::Signal;
use lumo_base::tv::{Order, Tv};
use lumo_base::view::Scene;
use lumo_hub::Hub;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[path = "../support/mod.rs"]
mod support;
pub use support::{Scratch, catalog};

pub struct Room {
    pub files: Scratch,
    pub app: Hub,
    pub tv: Tv,
    pub now: Instant,
    pub orders: Vec<Order>,
}

impl Room {
    pub fn new(name: &str) -> Self {
        let files = Scratch::new(name);
        let app = Hub::open(&files.0, &catalog()).unwrap();
        let now = Instant::now();
        let settings = Settings::read(
            "hdmi1.name_input = Console\nhdmi5.name_input = Media PC\ntimezone = Eastern Time\n",
        );
        let mut tv = Tv::new(settings, now);
        tv.found(vec![&NETWORK, &PHONE_CONTROL, &HUB]);
        tv.plugged([true, false, true, false, true], now);
        tv.picture(
            Some(Signal {
                width: 1920,
                height: 1080,
                interlaced: false,
                rate: 60,
                hdr: None,
            }),
            now,
        );
        tv.tell_time(Some(Duration::from_secs(1_798_332_660)), now);
        // The input with the console gets the mode for games. That is over before Hub does anything.
        assert_eq!(tv.pass(now), Some(Order::Look));
        assert_eq!(tv.pass(now), None);
        Self {
            files,
            app,
            tv,
            now,
            orders: Vec::new(),
        }
    }
    pub fn request(&mut self, order: Value) -> Vec<Value> {
        let (lines, action) = self.tv.answer(&order.to_string(), self.now);
        self.orders.extend(action);
        lines
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
    pub fn send(&mut self, order: Value) {
        let answer = self.request(order.clone());
        assert_eq!(
            answer.last().unwrap()["done"],
            order["order"],
            "{order} {answer:?}"
        );
    }
    pub fn push(&mut self, key: &str) {
        self.send(json!({"order":"press","key":key}));
    }
    pub fn input(&mut self, name: &str) {
        self.send(json!({"order":"set","path":"devices/current_input","value":name}));
    }
    pub fn reply(&mut self, ask: Ask) -> Reply {
        assert_eq!(ask.part, &HUB);
        let lines = Some(self.app.respond(&ask.order));
        Reply { ask, lines }
    }
    pub fn answer_pages(&mut self) {
        for _ in 0..8 {
            self.orders.extend(self.tv.pass(self.now));
            let asks = self.tv.asks();
            if asks.is_empty() {
                return;
            }
            for ask in asks {
                if ask.part == &HUB {
                    let reply = self.reply(ask);
                    self.tv.hear_guest(&reply, self.now);
                }
            }
        }
        panic!("unbounded page requests");
    }
    pub fn frame(&self) -> Scene {
        scene(&self.tv, false)
    }
    pub fn show(&mut self) {
        self.answer_pages();
        self.tv.presented(&self.frame());
    }
    pub fn keys(&mut self, keys: &str) {
        for key in keys.split_whitespace() {
            self.now += Duration::from_millis(120);
            self.push(key);
            self.show();
        }
    }
    pub fn at(&self, name: &str, focus: &str) {
        let hub = self.frame().hub.expect("Hub is open");
        assert!(self.tv.hub_ready() && self.tv.hub_selected(), "{name}");
        assert_eq!(hub.name, name);
        assert_eq!(
            hub.focus.map(|i| hub.page.rows[i].id.as_str()),
            Some(focus),
            "{name}"
        );
    }
    pub fn socket(&self, n: u8) {
        assert_eq!(self.tv.input(), Input::hdmi(n).unwrap());
        assert!(self.frame().hub.is_none());
    }
}
