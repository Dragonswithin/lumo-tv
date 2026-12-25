// SPDX-License-Identifier: GPL-2.0-or-later
//! Asks the interface as phones do, with the real base behind it.
use super::*;
use crate::network::tests::Net;
use crate::phones::tests::phones;
use crate::program::tests::Base;
use crate::store::tests::Scratch;
use lumo_base::format::{Format, Heard};
use lumo_base::signal::{Hdr, Signal};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

pub(crate) fn request(key: Option<&str>, method: &str, uri: &str, body: &str) -> Request {
    Request {
        method: method.into(),
        uri: uri.into(),
        key: key.map(Into::into),
        headers: Vec::new(),
        body: body.into(),
        last: false,
    }
}

/// A TV with one phone.
pub(crate) struct Lab {
    pub interface: Interface,
    pub base: Rc<RefCell<Base>>,
    pub net: Rc<RefCell<Net>>,
    key: String,
    _scratch: Scratch,
}

impl Lab {
    /// `name` is for the folder of this test alone.
    pub fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        let base = Rc::new(RefCell::new(Base::new("")));
        let net = Rc::new(RefCell::new(Net::new()));
        let mut phones = phones(&scratch);
        let key = phones.add("phone-1", "A phone").unwrap();
        let interface = Interface {
            base: Box::new(base.clone()),
            net: Box::new(net.clone()),
            choice: None,
            later: Default::default(),
            phones,
            pairing: Pairing::default(),
            pace: Default::default(),
            device: Device {
                serial: "LAB0123456789AB".into(),
                version: "1.2.3",
            },
        };
        Self {
            interface,
            base,
            net,
            key,
            _scratch: scratch,
        }
    }

    /// Ask as somebody else.
    pub fn ask_with(&mut self, key: Option<&str>, method: &str, uri: &str, body: &str) -> Reply {
        let request = request(key, method, uri, body);
        self.interface.answer(&request, Instant::now())
    }

    /// The key of the paired phone.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Ask as the paired phone.
    pub fn ask(&mut self, method: &str, uri: &str, body: &str) -> Reply {
        let key = self.key.clone();
        self.ask_with(Some(&key), method, uri, body)
    }

    pub fn get(&mut self, uri: &str) -> Value {
        self.ask("GET", uri, "").body
    }

    /// Change a setting without a phone.
    pub fn set(&mut self, path: &str, value: impl Into<Value>) {
        let order = json!({"order": "set", "path": path, "value": value.into()});
        self.base.ask(&order).unwrap();
    }

    /// Let a picture of this size come in.
    pub fn show(&mut self, (width, height): (u16, u16), interlaced: bool, rate: u16) {
        let signal = Signal {
            width,
            height,
            interlaced,
            rate,
            hdr: None,
        };
        let tv = &mut self.base.borrow_mut().tv;
        tv.picture(Some(signal), Instant::now());
    }

    /// Let sound of this format come in, which a sound bar or the optical socket gets or not.
    pub fn play(&mut self, format: Format, handed_on: bool) {
        let tv = &mut self.base.borrow_mut().tv;
        tv.hears(Some(Heard { format, handed_on }));
    }

    /// Let a device say this to the TV over HDMI-CEC.
    pub fn hear(&mut self, message: &[u8]) {
        let tv = &mut self.base.borrow_mut().tv;
        tv.pass(Instant::now());
        tv.hear(message, Instant::now());
    }

    /// Let the same picture come in as one of this kind.
    pub fn show_hdr(&mut self, hdr: Hdr) {
        let tv = &mut self.base.borrow_mut().tv;
        let signal = tv.signal().map(|signal| Signal {
            hdr: Some(hdr),
            ..signal
        });
        tv.picture(signal, Instant::now());
    }
}

const ASK: &str = "/menu_native/dynamic/tv_settings/audio";

#[test]
fn a_stranger_can_only_ask_what_this_is() {
    let mut lab = Lab::new("api-stranger");
    for key in [None, Some(""), Some("wrong")] {
        for (method, uri) in [
            ("GET", ASK),
            ("PUT", "/key_command/"),
            ("PUT", about::POWER),
            ("DELETE", about::DEVICE),
            ("GET", "/state/device/"),
            ("PUT", "/pairing/other"),
            ("GET", "/"),
        ] {
            let reply = lab.ask_with(key, method, uri, "{}");
            let status = Refusal::REQUIRES_PAIRING.status();
            assert_eq!((reply.code, reply.body), (403, json!({"STATUS": status})));
        }
        for uri in [
            "/state/device/deviceinfo",
            "/state/device/power_mode",
            "/state/device/power_mode?a=b",
        ] {
            let reply = lab.ask_with(key, "GET", uri, "");
            let result = &reply.body["STATUS"]["RESULT"];
            assert_eq!((reply.code, result), (200, &json!("SUCCESS")), "{uri}");
        }
    }
    let info = lab.get(about::DEVICE)["ITEMS"][0].take();
    let system = json!({"MODEL_NAME": "M60-D1", "SERIAL_NUMBER": "LAB0123456789AB",
        "VERSION": "1.2.3"});
    let modes = [
        "Standard",
        "Calibrated",
        "Calibrated Dark",
        "Vivid",
        "Game",
        "Computer",
    ];
    let value = json!({"MODEL_NAME": "M60-D1", "SETTINGS_ROOT": "tv_settings",
        "SYSTEM_INFO": system, "SYSTEM_PICTURE_MODES": modes});
    let expected = json!({"CNAME": "deviceinfo", "TYPE": "T_VIZIO_DEVICE_INFO_V1",
        "NAME": "About This TV", "VALUE": value});
    assert_eq!(info, expected);
    let power = lab.get(about::POWER)["ITEMS"][0].take();
    let expected = json!({"CNAME": "power_mode", "TYPE": "T_VALUE_V1", "NAME": "Power Mode",
        "VALUE": 1});
    assert_eq!(power, expected);
}

#[test]
fn a_tv_that_only_looks_switched_off_says_so() {
    let mut lab = Lab::new("api-power");
    lab.set("system/power_mode", "Quick Start");
    let mut press = |code: u8| {
        let key = json!({"CODESET": 11, "CODE": code, "ACTION": "KEYPRESS"});
        let body = json!({"KEYLIST": [key]}).to_string();
        let reply = lab.ask("PUT", "/key_command/", &body);
        assert_eq!(reply.body["STATUS"]["RESULT"], "SUCCESS");
        lab.get("/state/device/power_mode")["ITEMS"][0]["VALUE"].take()
    };
    // Off, on, and the key that does either.
    assert_eq!([0, 1, 2, 2].map(&mut press), [0, 1, 0, 1]);
}

/// Lumo Remote does this after each pairing.
#[test]
fn a_new_phone_chooses_quick_start() {
    let mut lab = Lab::new("api-quick");
    let entry = |folder: Value| {
        let mut items = folder["ITEMS"].as_array().unwrap().iter();
        items.find(|item| item["CNAME"] == "power_mode").cloned()
    };
    let advertised = entry(lab.get("/menu_native/static/tv_settings/system")).unwrap();
    let now = entry(lab.get("/menu_native/dynamic/tv_settings/system")).unwrap();
    assert_eq!(advertised["ELEMENTS"], json!(["Eco Mode", "Quick Start"]));
    assert_eq!(now["VALUE"], "Eco Mode");
    let body = json!({"REQUEST": "MODIFY", "HASHVAL": now["HASHVAL"], "VALUE": "Quick Start"});
    let uri = "/menu_native/dynamic/tv_settings/system/power_mode";
    let reply = lab.ask("PUT", uri, &body.to_string());
    assert_eq!(reply.body["STATUS"]["RESULT"], "SUCCESS");
    assert_eq!(lab.get(uri)["ITEMS"][0]["VALUE"], "Quick Start");
}

#[test]
fn the_name_is_that_of_the_base() {
    let mut lab = Lab::new("api-name");
    lab.set("system/cast_name", "Kitchen");
    assert_eq!(lab.interface.name().as_deref(), Some("Kitchen"));
    lab.base.borrow_mut().runs = false;
    assert_eq!(lab.interface.name(), None);
}

#[test]
fn a_phone_gets_its_key_and_is_let_in() {
    let mut lab = Lab::new("api-pair");
    let mut body = json!({"DEVICE_ID": "one", "DEVICE_NAME": "One"});
    let started = lab.ask_with(None, "PUT", "/pairing/start", &body.to_string());
    assert_eq!(started.body["URI"], "/pairing/start");
    body["CHALLENGE_TYPE"] = 1.into();
    body["PAIRING_REQ_TOKEN"] = started.body["ITEM"]["PAIRING_REQ_TOKEN"].clone();
    let pin = lab.base.borrow().tv.pin().unwrap().to_owned();
    let wrong = if pin == "0000" { "0001" } else { "0000" };
    body["RESPONSE_VALUE"] = wrong.into();
    let refused = lab.ask_with(None, "PUT", "/pairing/pair", &body.to_string());
    assert_eq!(refused.body["STATUS"]["RESULT"], "CHALLENGE_INCORRECT");
    body["RESPONSE_VALUE"] = pin.into();
    let paired = lab.ask_with(None, "PUT", "/pairing/pair", &body.to_string());
    let key = paired.body["ITEM"]["AUTH_TOKEN"].as_str();
    let reply = lab.ask_with(key, "GET", "/nothing", "");
    assert_eq!(reply.body["STATUS"]["RESULT"], "URI_NOT_FOUND");
    assert_eq!(lab.ask_with(None, "GET", "/nothing", "").code, 403);
    let cancelled = lab.ask_with(None, "PUT", "/pairing/cancel", &body.to_string());
    assert_eq!(cancelled.body.as_object().unwrap().len(), 2);
}

#[test]
fn a_change_needs_json() {
    let mut lab = Lab::new("api-json");
    for body in ["", "{", "a list"] {
        let reply = lab.ask("PUT", "/pairing/start", body);
        assert_eq!(reply.code, 400);
        assert_eq!(reply.body["STATUS"]["RESULT"], "INVALID_PARAMETER");
    }
    let reply = lab.get("/pairing/start");
    assert_eq!(reply["STATUS"]["RESULT"], "NOT_SUPPORTED");
}
