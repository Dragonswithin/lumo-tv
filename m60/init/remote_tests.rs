// SPDX-License-Identifier: GPL-2.0-or-later
use crate::{
    https::Request,
    remote::Remote,
    tv::{INPUTS, Key, Link, Page, Tv},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn call(path: &str, body: Value, auth: Option<&str>) -> Request {
    Request {
        link: Link::Wifi,
        method: if body.is_null() { "GET" } else { "PUT" }.into(),
        path: path.to_owned(),
        auth: auth.map(str::to_owned),
        body,
    }
}
fn identity() -> Value {
    json!({"DEVICE_ID":"local-test-device","DEVICE_NAME":"Test phone"})
}

fn open(r: &mut Remote, tv: &mut Tv, t: Instant) -> Value {
    tv.panel(Key::Input, t);
    let status = r.respond(tv, call("/state/device/deviceinfo", Value::Null, None), t);
    assert_eq!(status["ITEMS"][0]["VALUE"]["SETTINGS_ROOT"], "tv_settings");
    let start = r.respond(tv, call("/pairing/start", identity(), None), t);
    assert_eq!(start["STATUS"]["RESULT"], "SUCCESS");
    let mut body = identity();
    body["CHALLENGE_TYPE"] = start["ITEM"]["CHALLENGE_TYPE"].clone();
    body["PAIRING_REQ_TOKEN"] = start["ITEM"]["PAIRING_REQ_TOKEN"].clone();
    body["RESPONSE_VALUE"] = json!(r.pin().unwrap());
    assert_eq!(body["RESPONSE_VALUE"].as_str().unwrap().len(), 4);
    body
}

#[test]
fn native_login_and_page_text_stay_separate() {
    let mut tv = Tv::default();
    let mut remote = Remote::default();
    let now = Instant::now();
    let code = open(&mut remote, &mut tv, now);
    let pair = remote.respond(&mut tv, call("/pairing/pair", code, None), now);
    let auth = pair["ITEM"]["AUTH_TOKEN"].as_str();
    let submit = || {
        call(
            "/lumo/jellyfin/login",
            json!({"Username":"Guest","Pw":"0".repeat(40)}),
            auth,
        )
    };
    assert_ne!(
        remote.respond(&mut tv, submit(), now)["STATUS"]["RESULT"],
        "SUCCESS"
    );
    assert!(remote.take_login().is_none());
    tv.focus = crate::tv::JELLYFIN;
    tv.apps.version = 1;
    tv.library = Some(Default::default());
    tv.page = Page::SignIn;
    tv.key(Key::Down, now);
    assert_eq!(tv.page, Page::Manual);
    assert_eq!(
        remote.respond(
            &mut tv,
            call("/lumo/text", json!({"VALUE":"test"}), auth),
            now
        )["STATUS"]["RESULT"],
        "INVALID_PARAMETER"
    );
    assert_eq!(
        remote.respond(&mut tv, submit(), now),
        json!({"STATUS":{"RESULT":"SUCCESS"}})
    );
    assert!(remote.take_login().is_some() && remote.take_login().is_none());
    assert_eq!(tv.page, Page::Authorizing);
    tv.key(Key::Back, now);
    assert_eq!(tv.page, Page::Home);
}

#[test]
fn first_setup_needs_no_ir_and_an_auth_token_is_required() {
    let mut tv = Tv::default();
    let mut r = Remote::default();
    let t = Instant::now();
    let press = |auth| {
        call(
            "/key_command/",
            json!({"KEYLIST":[{"ACTION":"KEYPRESS","CODESET":3,"CODE":7}]}),
            auth,
        )
    };
    assert_eq!(
        r.respond(&mut tv, press(None), t)["STATUS"]["RESULT"],
        "INVALID_AUTH"
    );
    let code = open(&mut r, &mut tv, t);
    let pair = r.respond(&mut tv, call("/pairing/pair", code.clone(), None), t);
    assert_eq!(tv.page, Page::Home);
    assert!(tv.paired.is_some() && r.pin().is_none());
    let auth = pair["ITEM"]["AUTH_TOKEN"].as_str().unwrap();
    assert!(!auth.is_empty());
    assert_eq!(
        r.respond(&mut tv, call("/pairing/pair", code, None), t)["STATUS"]["RESULT"],
        "PAIRING_DENIED"
    );
    assert_eq!(
        r.respond(&mut tv, press(Some(auth)), t)["STATUS"]["RESULT"],
        "SUCCESS"
    );
    assert_eq!(tv.focus, 1);
    assert_eq!(tv.selected, 0);
    let query = "/menu_native/dynamic/tv_settings/devices/current_input";
    let cur = r.respond(&mut tv, call(query, Value::Null, Some(auth)), t);
    let select = || {
        call(
            query,
            json!({"REQUEST":"MODIFY","HASHVAL":cur["ITEMS"][0]["HASHVAL"],"VALUE":"HDMI-3"}),
            Some(auth),
        )
    };
    assert_eq!(
        r.respond(&mut tv, select(), t)["STATUS"]["RESULT"],
        "SUCCESS"
    );
    assert_eq!(
        r.respond(&mut tv, select(), t)["STATUS"]["RESULT"],
        "INVALID_HASHVAL"
    );
    let inputs = r.respond(
        &mut tv,
        call(&format!("{query}s"), Value::Null, Some(auth)),
        t,
    );
    let rows = inputs["ITEMS"][0]["VALUE"].as_array().unwrap();
    assert_eq!(rows.len(), INPUTS.len());
    assert_eq!(rows.iter().filter(|row| row["SELECTED"] == true).count(), 1);
    assert_eq!(rows[2]["SELECTED"], true);
    assert_eq!(tv.page, Page::Input);
}

#[test]
fn cancelled_and_expired_challenges_are_discarded() {
    for cancel in [true, false] {
        let mut tv = Tv::default();
        let mut r = Remote::default();
        let t = Instant::now();
        let code = open(&mut r, &mut tv, t);
        if cancel {
            r.respond(&mut tv, call("/pairing/cancel", identity(), None), t);
        }
        let next = if cancel {
            t
        } else {
            t + Duration::from_secs(90)
        };
        let value = r.respond(&mut tv, call("/pairing/pair", code, None), next);
        assert_eq!(value["STATUS"]["RESULT"], "PAIRING_DENIED");
        assert!(tv.paired.is_none() && r.pin().is_none());
    }
}

#[test]
fn mixed_batches_are_atomic() {
    let mut tv = Tv::default();
    let mut r = Remote::default();
    let t = Instant::now();
    let code = open(&mut r, &mut tv, t);
    let pair = r.respond(&mut tv, call("/pairing/pair", code, None), t);
    let auth = pair["ITEM"]["AUTH_TOKEN"].as_str();
    let command = call(
        "/key_command/",
        json!({"KEYLIST":[{"CODESET":5,"CODE":1,"ACTION":"KEYPRESS"},
       {"CODESET":0,"CODE":999,"ACTION":"UNKNOWN"}]}),
        auth,
    );
    let initial = tv.clone();
    assert_eq!(
        r.respond(&mut tv, command, t)["STATUS"]["RESULT"],
        "INVALID_PARAMETER"
    );
    assert!(tv == initial);
}

#[test]
fn pairing_requires_the_rear_input_button_and_the_selected_link() {
    let mut tv = Tv::default();
    let mut r = Remote::default();
    let now = Instant::now();
    let start = |link| Request {
        link,
        ..call("/pairing/start", identity(), None)
    };
    let volume = tv.volume;
    assert_eq!(
        r.respond(&mut tv, start(Link::Wifi), now)["STATUS"]["RESULT"],
        "PAIRING_DENIED"
    );
    for key in [Key::Info, Key::Ok, Key::Input, Key::Right] {
        tv.key(key, now);
    }
    assert_eq!(tv.page, Page::Setup);
    assert_eq!(tv.choice, Link::Wifi);
    tv.panel(Key::VolumeDown, now);
    assert_eq!(tv.choice, Link::Bluetooth);
    tv.panel(Key::VolumeUp, now);
    assert_eq!(tv.choice, Link::Wifi);
    tv.panel(Key::VolumeUp, now);
    tv.panel(Key::Input, now);
    assert_eq!(tv.volume, volume);
    assert!(tv.audio_until.is_none());
    assert_eq!(
        r.respond(&mut tv, start(Link::Wifi), now)["STATUS"]["RESULT"],
        "PAIRING_DENIED"
    );
    let challenge = r.respond(&mut tv, start(Link::Bluetooth), now);
    assert_eq!(challenge["STATUS"]["RESULT"], "SUCCESS");
    let mut b = identity();
    b["CHALLENGE_TYPE"] = json!(1);
    b["PAIRING_REQ_TOKEN"] = challenge["ITEM"]["PAIRING_REQ_TOKEN"].clone();
    b["RESPONSE_VALUE"] = json!(r.pin().unwrap());
    let confirm = |link| Request {
        link,
        ..call("/pairing/pair", b.clone(), None)
    };
    assert_eq!(
        r.respond(&mut tv, confirm(Link::Wifi), now)["STATUS"]["RESULT"],
        "PAIRING_DENIED"
    );
    let ok = r.respond(&mut tv, confirm(Link::Bluetooth), now);
    assert_eq!(ok["STATUS"]["RESULT"], "SUCCESS");
    assert_eq!(tv.paired, Some(Link::Bluetooth));
    let auth = ok["ITEM"]["AUTH_TOKEN"].as_str();
    assert_eq!(
        r.respond(
            &mut tv,
            call("/state/device/power_mode", Value::Null, auth),
            now
        )["STATUS"]["RESULT"],
        "INVALID_AUTH"
    );
}

#[test]
fn panel_cancel_discards_the_code_and_restores_choices() {
    let now = Instant::now();
    let mut tv = Tv::default();
    let mut r = Remote::default();
    let code = open(&mut r, &mut tv, now);
    tv.panel(Key::Input, now);
    r.expire(&tv, now);
    assert_eq!(tv.page, Page::Setup);
    assert!(r.pin().is_none());
    tv.panel(Key::Input, now);
    assert_eq!(
        r.respond(&mut tv, call("/pairing/pair", code, None), now)["STATUS"]["RESULT"],
        "PAIRING_DENIED"
    );
}

#[test]
fn holding_input_preserves_the_previous_pairing_until_success() {
    let mut tv = Tv::default();
    let mut remote = Remote::default();
    let now = Instant::now();
    let setup = open(&mut remote, &mut tv, now);
    let original = remote.respond(&mut tv, call("/pairing/pair", setup, None), now);
    let auth = original["ITEM"]["AUTH_TOKEN"].as_str();
    let read = || call("/state/device/power_mode", Value::Null, auth);
    assert!(Key::wire(0xf7).is_none());
    tv.hold_input(now);
    tv.panel(Key::VolumeDown, now);
    tv.panel(Key::Input, now);
    let ble = |path, body| Request {
        link: Link::Bluetooth,
        ..call(path, body, None)
    };
    let id = json!({"DEVICE_ID":"replacement","DEVICE_NAME":"Second phone"});
    let start = remote.respond(&mut tv, ble("/pairing/start", id.clone()), now);
    assert_eq!(start["STATUS"]["RESULT"], "SUCCESS");
    let set = call(
        "/menu_native/dynamic/tv_settings/devices/current_input",
        json!({"REQUEST":"MODIFY","HASHVAL":1,"VALUE":"HDMI-2"}),
        auth,
    );
    assert_ne!(
        remote.respond(&mut tv, set, now)["STATUS"]["RESULT"],
        "SUCCESS"
    );
    assert_eq!(tv.page, Page::Connect);
    tv.hold_input(now);
    remote.expire(&tv, now);
    assert_eq!(tv.page, Page::Home);
    assert!(remote.pin().is_none());
    assert_eq!(
        remote.respond(&mut tv, read(), now)["STATUS"]["RESULT"],
        "SUCCESS"
    );

    tv.hold_input(now);
    tv.panel(Key::VolumeDown, now);
    tv.panel(Key::Input, now);
    let start = remote.respond(&mut tv, ble("/pairing/start", id.clone()), now);
    let mut response = id;
    response["CHALLENGE_TYPE"] = json!(1);
    response["PAIRING_REQ_TOKEN"] = start["ITEM"]["PAIRING_REQ_TOKEN"].clone();
    response["RESPONSE_VALUE"] = json!(remote.pin().unwrap());
    let new = remote.respond(&mut tv, ble("/pairing/pair", response), now);
    assert_eq!(new["STATUS"]["RESULT"], "SUCCESS");
    assert_eq!(tv.paired, Some(Link::Bluetooth));
    assert_eq!(
        remote.respond(&mut tv, read(), now)["STATUS"]["RESULT"],
        "INVALID_AUTH"
    );
    let current = Request {
        link: Link::Bluetooth,
        auth: new["ITEM"]["AUTH_TOKEN"].as_str().map(str::to_owned),
        ..read()
    };
    assert_eq!(
        remote.respond(&mut tv, current, now)["STATUS"]["RESULT"],
        "SUCCESS"
    );
}
