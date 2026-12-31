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
    pub scratch: Scratch,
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
            #[cfg(feature = "bluetooth-setup")]
            setup: Setup::new(b"a certificate"),
            pace: Default::default(),
            pointers: Default::default(),
            keyboards: Default::default(),
            library: Default::default(),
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
            scratch,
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

    /// Let sound of this format come in, which a sound bar or the optical socket gets as `leaves`.
    pub fn play(&mut self, format: Format, leaves: Format) {
        let tv = &mut self.base.borrow_mut().tv;
        tv.hears(Some(Heard { format, leaves }));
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
fn volume_target_requires_a_controller_and_only_reads_one_live_value() {
    let mut lab = Lab::new("volume-rights");
    let assistant = lab
        .interface
        .phones
        .add_assistant("local", "Reader")
        .unwrap();
    for key in [None, Some(assistant.as_str())] {
        assert_eq!(lab.ask_with(key, "GET", VOLUME, "").code, 403);
    }
    assert_eq!(
        lab.ask("PUT", VOLUME, "{}").body["STATUS"]["RESULT"],
        "READ_ONLY_ERROR"
    );
    assert!(lab.base.borrow().orders.is_empty());
    let answer = lab.get(VOLUME);
    assert_eq!(answer["STATUS"]["RESULT"], "SUCCESS");
    assert_eq!(answer["ITEM"], json!({"VERSION":1,"TARGET":"TV"}));
    assert_eq!(lab.base.borrow().orders, [json!({"order":"volume-target"})]);
    lab.base.borrow_mut().runs = false;
    let lost = lab.get(VOLUME);
    assert_eq!(lost["STATUS"]["RESULT"], "BUSY");
    assert!(lost.get("ITEM").is_none());
}

#[test]
fn volume_target_follows_a_bar_even_without_a_level_and_rechecks_during_a_hold() {
    let mut lab = Lab::new("volume-bar");
    let target = |lab: &mut Lab| lab.get(VOLUME)["ITEM"]["TARGET"].take();
    lab.hear(&[0x5f, 0x84, 0x10, 0, 5]);
    assert_eq!(target(&mut lab), "TV"); // Present but not playing.
    lab.hear(&[0x50, 0xc0]);
    lab.base
        .borrow_mut()
        .tv
        .return_channel(true, Instant::now());
    lab.hear(&[0x5f, 0x72, 1]);
    assert_eq!(target(&mut lab), "SOUNDBAR");
    lab.hear(&[0x50, 0x7a, 35]);
    let level = format!("{ASK}/volume");
    assert_eq!(lab.get(&level)["ITEMS"][0]["VALUE"], 35);
    let held = r#"{"KEYLIST":[{"CODESET":5,"CODE":1,"ACTION":"KEYDOWN"}]}"#;
    let pressed = lab.ask("PUT", keys::PATH, held);
    assert_eq!(pressed.body["STATUS"]["RESULT"], "SUCCESS");
    assert_eq!(target(&mut lab), "SOUNDBAR");
    lab.hear(&[0x50, 0xc5]); // Return channel lost before key-up.
    assert_eq!(target(&mut lab), "TV");
    assert_eq!(lab.get(&level)["ITEMS"][0]["VALUE"], 20);
    let released = held.replace("KEYDOWN", "KEYUP");
    lab.ask("PUT", keys::PATH, &released);
    assert_eq!(target(&mut lab), "TV");
}

#[test]
fn volume_target_ignores_fixed_optical_and_follows_variable_analog() {
    let mut lab = Lab::new("volume-optical");
    lab.set("audio/tv_speakers", "Off");
    assert_eq!(lab.get(VOLUME)["ITEM"]["TARGET"], "NONE");
    lab.set("audio/digital_audio_out", "Bitstream");
    lab.play(Format::DolbyDigital, Format::DolbyDigital);
    assert_eq!(lab.get(VOLUME)["ITEM"]["TARGET"], "NONE");
    lab.set("audio/analog_audio_out", "Variable");
    assert_eq!(lab.get(VOLUME)["ITEM"]["TARGET"], "TV");
}

#[test]
fn saved_control_returns_after_a_temporary_list_read_error() {
    use std::fs::{Permissions, set_permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    let mut lab = Lab::new("api-return");
    let file = lab.scratch.path().join("phones.json");
    let allow = |mode| set_permissions(&file, Permissions::from_mode(mode)).unwrap();
    allow(0);
    lab.interface.phones = Phones::open(lab.scratch.folder(), |_| ());
    let now = Instant::now();
    let query = request(Some(lab.key()), "GET", ASK, "");
    let first = lab.interface.answer(&query, now);
    assert_eq!(first.body["STATUS"], Refusal::BUSY.status());
    let pair = request(
        None,
        "PUT",
        pairing::START,
        r#"{"DEVICE_ID":"another","DEVICE_NAME":"Phone"}"#,
    );
    assert_eq!(
        lab.interface.answer(&pair, now).body["STATUS"],
        Refusal::BUSY.status()
    );
    assert!(lab.base.borrow().tv.pin().is_none());
    assert!(first.body.get("ITEMS").is_none());
    allow(0o600);
    // Several requests in one refresh trigger only one read.
    assert_eq!(
        lab.interface.answer(&query, now).body["STATUS"],
        Refusal::BUSY.status()
    );
    let later = now + Duration::from_secs(10);
    assert_eq!(
        lab.interface.answer(&query, later).body["STATUS"]["RESULT"],
        "SUCCESS"
    );
    let other = request(Some("unpaired"), "GET", ASK, "");
    assert_eq!(lab.interface.answer(&other, later).code, 403);
}

#[test]
fn withdrawing_temporary_pairing_also_closes_an_open_prompt() {
    use lumo_line::page::{Choice, Order};
    let mut lab = Lab::new("api-temporary");
    let file = lab.scratch.path().join("phones.json");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    lab.interface.phones = Phones::open(lab.scratch.folder(), |_| ());
    let toggle = |on| {
        Order::Choose {
            page: String::new(),
            row: "temporary".into(),
            choice: Choice::Switch(on),
        }
        .line()
    };
    lab.interface.page(&toggle(true));
    let response = renewal(&mut lab, "local");
    lab.interface.page(&toggle(false));
    assert!(lab.base.borrow().tv.pin().is_none());
    lab.ask_with(None, "PUT", pairing::PAIR, &response);
    assert!(lab.interface.phones.list().is_empty());
    assert!(lab.interface.phones.waiting());
    assert!(file.is_dir());
}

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
fn foreground_requires_control_and_cannot_be_changed_by_a_put() {
    let mut lab = Lab::new("app-current");
    let assistant = lab
        .interface
        .phones
        .add_assistant("assistant", "Reader")
        .unwrap();
    for key in [None, Some("unknown"), Some(assistant.as_str())] {
        assert_eq!(lab.ask_with(key, "GET", inputs::APP, "").code, 403);
    }
    let error = lab.ask("PUT", inputs::APP, "{}");
    assert_eq!(error.body["STATUS"]["RESULT"], "READ_ONLY_ERROR");
    assert!(lab.base.borrow().orders.is_empty());
    lab.set("devices/current_input", "HDMI-5");
    lab.set("devices/hdmi5/name_input", "Books");
    assert_eq!(
        lab.get(inputs::APP)["ITEM"],
        json!({
            "TYPE":"T_APP_V1",
            "VALUE":{"NAME_SPACE":8,"APP_ID":"hdmi5","MESSAGE":null}
        })
    );
    lab.base
        .ask(&json!({"order":"do","path":"timers/blank_screen"}))
        .unwrap();
    assert_eq!(
        lab.get(inputs::APP)["ITEM"],
        json!({"TYPE":"T_APP_V1","VALUE":null})
    );
    lab.base.borrow_mut().runs = false;
    let answer = lab.get(inputs::APP);
    assert!(answer.get("ITEM").is_none());
    assert_ne!(answer["STATUS"]["RESULT"], "SUCCESS");
}

#[test]
fn player_transport_requires_control_and_never_starts_a_visit() {
    let mut lab = Lab::new("transport-rights");
    let assistant = lab
        .interface
        .phones
        .add_assistant("assistant", "Reader")
        .unwrap();
    let press = r#"{"action":"play","id":"1.2.3"}"#;
    for key in [None, Some("unknown"), Some(assistant.as_str())] {
        assert_eq!(lab.ask_with(key, "GET", PLAYER, "").code, 403);
        assert_eq!(lab.ask_with(key, "PUT", PLAYER, press).code, 403);
    }
    assert!(lab.base.borrow().orders.is_empty());
    let read = lab.get("/lumo/player");
    assert_eq!(read["STATUS"]["RESULT"], "SUCCESS");
    assert_eq!(read["ITEM"], json!({"state":"idle"}));
    let stale = lab.ask("PUT", PLAYER, press).body;
    assert_ne!(stale["STATUS"]["RESULT"], "SUCCESS");
    assert!(stale.get("ITEM").is_none());
    let base = lab.base.borrow();
    assert_eq!(
        base.orders,
        vec![
            json!({"order":"transport"}),
            json!({"order":"transport","action":"play","id":"1.2.3"}),
        ]
    );
    assert!(base.tv.player_visit().is_none());
}

#[test]
fn player_transport_rejects_bad_buttons_before_sending_any_order() {
    let mut lab = Lab::new("transport-buttons");
    for body in [
        json!({}),
        json!({"action":"pause"}),
        json!({"action":"stop","id":"1.2"}),
        json!({"action":"play","id":"1.2.3.4"}),
        json!({"action":"play","id":"1.2.+3"}),
        json!({"action":"play","id":"1.2.18446744073709551616"}),
        json!({"action":"toggle","id":"1.2.3"}),
        json!({"action":"play","id":"1.2.3","order":"key"}),
        json!({"action":"previous","id":"1.2.3","position_ms":0}),
        json!({"action":"seek","id":"1.2.3"}),
        json!({"action":"seek","id":"1.2.3","position_ms":-1}),
        json!({"action":"seek","id":"1.2.3","position_ms":0.5}),
    ] {
        let reply = lab.ask("PUT", PLAYER, &body.to_string());
        assert_eq!(reply.body["STATUS"], Refusal::INVALID_PARAMETER.status());
    }
    assert!(lab.base.borrow().orders.is_empty());
}

#[test]
fn player_transport_reads_only_public_fields_and_sends_each_button_once() {
    use crate::program::Failure;

    struct Playing {
        item: Value,
        orders: Vec<Value>,
    }
    impl Program for Playing {
        fn ask(&mut self, order: &Value) -> Result<Vec<Value>, Failure> {
            self.orders.push(order.clone());
            Ok(vec![json!({"transport":self.item})])
        }
        fn tell(&mut self, _: &Value) -> Result<(), Failure> {
            unreachable!()
        }
    }
    let mut lab = Lab::new("transport-active");
    let item = json!({
        "state":"plays","id":"1.2.3","kind":"song","position_ms":1234,"length_ms":null,
        "seekable":false,"previous":true,"next":true,"title":"One","about":"Two"
    });
    let playing = Rc::new(RefCell::new(Playing {
        item: item.clone(),
        orders: Vec::new(),
    }));
    playing.borrow_mut().item["internal"] = json!("private");
    lab.interface.base = Box::new(playing.clone());
    assert_eq!(lab.get(PLAYER)["ITEM"], item);
    let mut orders = vec![json!({"order":"transport"})];
    for action in ["pause", "play", "seek", "previous", "next", "stop"] {
        let mut body = json!({"action":action,"id":"1.2.3"});
        if action == "seek" {
            body["position_ms"] = json!(54000);
        }
        let reply = lab.ask("PUT", PLAYER, &body.to_string());
        assert_eq!(reply.body["STATUS"]["RESULT"], "SUCCESS");
        assert_eq!(reply.body["ITEM"], item);
        body["order"] = json!("transport");
        orders.push(body);
    }
    assert_eq!(playing.borrow().orders, orders);
    playing.borrow_mut().item["state"] = json!("idle");
    assert_eq!(lab.get(PLAYER)["ITEM"], json!({"state":"idle"}));
    playing.borrow_mut().item = json!({"state":"plays"});
    let incomplete = lab.get(PLAYER);
    assert_eq!(incomplete["STATUS"], Refusal::FAILURE.status());
    assert!(incomplete.get("ITEM").is_none());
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

fn renewal(lab: &mut Lab, id: &str) -> String {
    let mut request = json!({"DEVICE_ID":id,"DEVICE_NAME":"Reader"});
    let started = lab.ask_with(None, "PUT", pairing::START, &request.to_string());
    let item = &started.body["ITEM"];
    request["CHALLENGE_TYPE"] = item["CHALLENGE_TYPE"].clone();
    request["PAIRING_REQ_TOKEN"] = item["PAIRING_REQ_TOKEN"].clone();
    request["RESPONSE_VALUE"] = lab.base.borrow().tv.pin().unwrap().into();
    request.to_string()
}

#[test]
fn losing_a_phone_revokes_just_that_key_and_its_pending_renewal() {
    use lumo_line::page::{Answer, Choice, Order};
    let mut lab = Lab::new("lost-phone");
    let old = lab.key().to_owned();
    let other = lab.interface.phones.add("spare", "Spare").unwrap();
    let remove = |lab: &mut Lab, id: &str| {
        let order = Order::Choose {
            page: format!("remove {id}"),
            row: "remove".into(),
            choice: Choice::Action,
        };
        Answer::read(&lab.interface.page(&order.line()))
    };
    let old_answer = renewal(&mut lab, "phone-1");
    lab.interface.phones.add("third", "Third").unwrap();
    assert!(remove(&mut lab, "third").why.is_none());
    assert!(lab.base.borrow().tv.pin().is_some());
    assert!(remove(&mut lab, "phone-1").why.is_none());
    assert!(lab.base.borrow().tv.pin().is_none());
    let result = lab.ask_with(None, "PUT", pairing::PAIR, &old_answer);
    assert!(result.body["ITEM"]["AUTH_TOKEN"].is_null());
    assert_eq!(lab.ask("GET", "/app/current", "").code, 403);
    let fresh = renewal(&mut lab, "replacement");
    let mut result = lab.ask_with(None, "PUT", pairing::PAIR, &fresh);
    let new = result.body["ITEM"]["AUTH_TOKEN"].take();
    lab.interface.phones = phones(&lab.scratch);
    for key in [other.as_str(), new.as_str().unwrap()] {
        assert_eq!(lab.ask_with(Some(key), "GET", "/app/current", "").code, 200);
    }
    assert!(lab.interface.phones.find(&old).is_none());

    renewal(&mut lab, "replacement");
    std::fs::remove_dir_all(lab.scratch.path()).unwrap();
    assert!(remove(&mut lab, "replacement").why.is_some());
    assert!(lab.base.borrow().tv.pin().is_some());
    assert!(lab.interface.phones.find(new.as_str().unwrap()).is_some());
}

#[test]
fn controller_removal_stops_a_renewal_without_the_local_menu() {
    let mut lab = Lab::new("remote-revoke");
    lab.interface.phones.add("lost", "Lost").unwrap();
    let stale = renewal(&mut lab, "lost");
    let folder = "/menu_native/dynamic/tv_settings/system/mobile_devices";
    let hash = lab.get(folder)["ITEMS"][1]["HASHVAL"].take();
    let uri = format!("{folder}/delete_paired_device");
    let body = json!({"REQUEST":"ACTION","HASHVAL":hash,"VALUE":"lost"});
    let reply = lab.ask("PUT", &uri, &body.to_string());
    assert_eq!(reply.body["STATUS"]["RESULT"], "SUCCESS");
    assert!(lab.interface.pairing.deadline().is_none());
    assert!(lab.base.borrow().tv.pin().is_none());
    assert!(lab.ask_with(None, "PUT", pairing::PAIR, &stale).body["ITEM"]["AUTH_TOKEN"].is_null());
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

#[test]
fn only_a_paired_controller_can_read_installed_apps_and_a_read_never_launches() {
    use lumo_base::settings::general::{HUB, NETWORK, PLAYER};
    let mut lab = Lab::new("installed");
    let assistant = lab
        .interface
        .phones
        .add_assistant("assistant", "Reader")
        .unwrap();
    for key in [None, Some("unpaired"), Some(assistant.as_str())] {
        assert_eq!(lab.ask_with(key, "GET", inputs::APPS, "").code, 403);
    }
    assert_eq!(
        lab.ask("PUT", inputs::APPS, "{}").body["STATUS"]["RESULT"],
        "READ_ONLY_ERROR"
    );
    assert!(lab.base.borrow().orders.is_empty());
    assert_eq!(lab.get(inputs::APPS)["ITEMS"], json!([]));
    lab.base
        .borrow_mut()
        .tv
        .found(vec![&HUB, &PLAYER, &NETWORK]);
    let list = lab.get(inputs::APPS);
    assert_eq!(list["COMPLETE"], true);
    assert_eq!(
        list["ITEMS"],
        json!([{
            "TYPE":"T_APP_V1","NAME":"Lumo Player","ENABLED":true,"LOCKED":false,
            "VALUE":{"NAME_SPACE":3,"APP_ID":"lumoplayer","MESSAGE":null}
        }])
    );
    lab.base.borrow_mut().tv.found(vec![&HUB, &NETWORK]);
    assert_eq!(lab.get(inputs::APPS)["ITEMS"], json!([]));
    let base = lab.base.borrow();
    assert_eq!(base.orders, vec![json!({"order":"apps"}); 3]);
    assert!(base.tv.player_visit().is_none());
}
