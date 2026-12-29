// SPDX-License-Identifier: GPL-2.0-or-later
//! Rear keys and a local display for the isolated Phone Control test.
//! The virtual setup owns the three keys only during its own enrollment.
//! There is no corresponding network command or production radio.
use super::Event;
use lumo_base::keys::{Button, Key};
use lumo_base::tv::Tv;
use lumo_home::render::setup_frame;
use lumo_home::setup::{Button as Rear, Link, Setup};
use serde_json::{Value, json};
use std::io::{self, BufRead};
use std::sync::mpsc::Sender;
use std::time::Instant;

pub(super) fn buttons(sender: Sender<Event>) {
    std::thread::spawn(move || {
        for command in io::stdin().lock().lines().map_while(Result::ok) {
            if sender.send(Event::Local(command)).is_err() {
                break;
            }
        }
    });
}

#[derive(Default)]
pub(super) struct Panel {
    virtual_phone: Option<Setup>,
}

impl Panel {
    pub(super) fn blocked(&self, line: &str) -> bool {
        if self
            .virtual_phone
            .is_none_or(|s| s.selected() == Some(Link::Bluetooth))
        {
            return false;
        }
        let Ok(request) = serde_json::from_str::<Value>(line) else {
            return false;
        };
        request["order"] == "pin" && request["pin"].is_string()
    }

    fn press(&mut self, key: Button, tv: &mut Tv, now: Instant) {
        if let Some(setup) = &mut self.virtual_phone {
            let rear = match key {
                Button::Input => Rear::Input,
                Button::Louder => Rear::VolumeUp,
                Button::Quieter => Rear::VolumeDown,
            };
            if setup.press(rear) && tv.pin().is_some() {
                // Switching links on the virtual panel withdraws the real
                // Base prompt. Its old number cannot finish the renewal.
                tv.press(Key::Button(Button::Input), now);
                tv.release();
            }
        } else {
            let order = tv.press(Key::Button(key), now);
            tv.release();
            assert!(order.is_none(), "unexpected hardware order");
        }
    }

    pub(super) fn local(&mut self, command: &str, tv: &mut Tv, now: Instant) {
        match command {
            "up" => self.press(Button::Louder, tv, now),
            "down" => self.press(Button::Quieter, tv, now),
            "input" => self.press(Button::Input, tv, now),
            "virtual" => {
                assert!(tv.menu().is_none() && tv.pin().is_none());
                self.virtual_phone = Some(Setup::default());
            }
            "paired" => {
                // The test phone already used its new key on a protected
                // route. The display cannot grant or revoke a key.
                assert!(tv.pin().is_none());
                assert!(self.virtual_phone.take().unwrap().finish(Link::Bluetooth));
            }
            "look" => {}
            _ => panic!("unknown lab button"),
        }
    }

    pub(super) fn report(&mut self, tv: &Tv) {
        let pairing = if let Some(setup) = &mut self.virtual_phone {
            let frame = setup_frame(*setup, tv.pin()).expect("pairing display");
            assert_eq!(frame.len(), lumo_home::PIXEL_BYTES);
            setup.presented(setup.revision());
            Some(*setup)
        } else {
            None
        };
        let page = tv.menu().map(|menu| menu.page(tv));
        let focus = page.as_ref().and_then(|p| p.row()).map(|r| &r.title);
        let report = json!({
            "setup":pairing, "input":tv.input().id(), "volume":tv.volume(),
            "page":page.as_ref().map(|p|&p.title), "focus":focus,
            "opening":tv.menu().is_some_and(|m| m.is_opening()), "prompt":tv.pin().is_some(),
        });
        println!("{report}");
    }
}
