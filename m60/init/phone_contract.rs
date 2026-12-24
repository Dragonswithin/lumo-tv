// SPDX-License-Identifier: GPL-2.0-or-later
//! Produce the separate phone project's JVM fixture from live Rust handlers.
//! Use only generated identities. Substitute every dynamic pairing field
//! before returning a value, and keep this module out of the ARM image.
use crate::{
    bluetooth,
    https::Request,
    remote::Remote,
    tv::{Key, Link, Page, Tv},
};
use serde_json::{Value, json};
use std::time::Instant;

const INPUT: &str = "/menu_native/dynamic/tv_settings/devices/current_input";
const KEYS: &str = "/key_command/";

fn contract(link: Link) -> Value {
    let now = Instant::now();
    let mut tv = Tv::default();
    let mut remote = Remote::default();
    if link == Link::Bluetooth {
        tv.panel(Key::VolumeDown, now);
    }
    tv.panel(Key::Input, now);
    let request = |path: &str, body: Value, auth: Option<&str>| Request {
        link,
        method: if body.is_null() { "GET" } else { "PUT" }.into(),
        path: path.to_owned(),
        auth: auth.map(str::to_owned),
        body,
    };
    let identity = json!({"DEVICE_ID":"contract-phone","DEVICE_NAME":"Lumo Remote"});
    let mut info = remote.respond(
        &mut tv,
        request("/state/device/deviceinfo", Value::Null, None),
        now,
    );
    assert_eq!(info["ITEMS"][0]["VALUE"]["NAME"], "Lumo TV");
    info["ITEMS"][0]["VALUE"]["MODEL_NAME"] = json!("Display");
    let start = || request("/pairing/start", identity.clone(), None);
    let pending = remote.respond(&mut tv, start(), now);
    assert_eq!(pending["STATUS"]["RESULT"], "SUCCESS");
    let busy = remote.respond(&mut tv, start(), now);
    assert_eq!(busy["STATUS"]["RESULT"], "BUSY");
    let cancel = remote.respond(
        &mut tv,
        request("/pairing/cancel", identity.clone(), None),
        now,
    );
    assert!(remote.pin().is_none());
    let mut challenge = remote.respond(&mut tv, start(), now);
    assert_eq!(challenge["ITEM"]["CHALLENGE_TYPE"], 1);
    let mut pair = identity.clone();
    pair["CHALLENGE_TYPE"] = challenge["ITEM"]["CHALLENGE_TYPE"].clone();
    pair["PAIRING_REQ_TOKEN"] = challenge["ITEM"]["PAIRING_REQ_TOKEN"].take();
    pair["RESPONSE_VALUE"] = json!(remote.pin().unwrap());
    let mut result = remote.respond(&mut tv, request("/pairing/pair", pair, None), now);
    assert_eq!(result["STATUS"]["RESULT"], "SUCCESS");
    let token = result["ITEM"]["AUTH_TOKEN"].take();
    assert!(token.as_str().is_some_and(|t| t.len() == 64));
    challenge["ITEM"]["PAIRING_REQ_TOKEN"] = json!(17);
    result["ITEM"]["AUTH_TOKEN"] = json!("<synthetic>");
    let mut call =
        |path: &str, body: Value| remote.respond(&mut tv, request(path, body, token.as_str()), now);
    let unsupported = call("/menu_native/dynamic/tv_settings/system", Value::Null);
    assert_eq!(unsupported["STATUS"]["RESULT"], "NOT_SUPPORTED");
    let power = call("/state/device/power_mode", Value::Null);
    let inputs = format!("{INPUT}s");
    let initial = call(&inputs, Value::Null);
    let key = |set: i32, code: i32| {
        json!({
            "KEYLIST":[{"ACTION":"KEYPRESS","CODESET":set,"CODE":code}]
        })
    };
    let right = key(3, 7);
    let ok = key(3, 2);
    let success = call(KEYS, right.clone());
    assert_eq!(call(KEYS, ok.clone()), success);
    assert_eq!(success["STATUS"]["RESULT"], "SUCCESS");
    let current = call(INPUT, Value::Null);
    assert_eq!(current["ITEMS"][0]["VALUE"], "HDMI-2");
    let modify = json!({
        "REQUEST":"MODIFY","VALUE":"hdmi5","HASHVAL":current["ITEMS"][0]["HASHVAL"]
    });
    assert_eq!(call(INPUT, modify.clone()), success);
    let selected = call(&inputs, Value::Null);
    assert_eq!(selected["ITEMS"][0]["VALUE"][4]["SELECTED"], true);
    let stale = call(INPUT, modify.clone());
    assert_eq!(stale["STATUS"]["RESULT"], "INVALID_HASHVAL");
    // Released versions, up to 1.4.0, send the name in place of the ID.
    for (name, place) in [("HDMI-1", 0), ("HDMI-5", 4)] {
        let hash = call(INPUT, Value::Null)["ITEMS"][0]["HASHVAL"].take();
        let named = json!({"REQUEST":"MODIFY","VALUE":name,"HASHVAL":hash});
        assert_eq!(call(INPUT, named), success);
        let rows = call(&inputs, Value::Null);
        assert_eq!(rows["ITEMS"][0]["VALUE"][place]["SELECTED"], true, "{name}");
    }
    let volume = key(5, 1);
    let home = key(4, 15);
    assert_eq!(call(KEYS, volume.clone()), success);
    assert_eq!(call(KEYS, home.clone()), success);
    assert_eq!((tv.page, tv.selected, tv.volume), (Page::Home, 4, 21));
    let advertisements = [0x80, 0x91, 0xff].map(|psm| {
        let data = bluetooth::advertisement(psm);
        json!({"psm":psm,"ad":&data[11..11+usize::from(data[9])]})
    });
    json!({
        "version":1, "port":7345, "identity":identity, "info":info,
        "challenge":challenge, "cancel":cancel, "busy":busy, "paired":result,
        "unsupported":unsupported, "power":power, "initial":initial, "current":current,
        "right":right, "ok":ok, "volume":volume, "home":home, "modify":modify,
        "selected":selected, "stale":stale, "success":success,
        "advertisements":advertisements
    })
}

#[test]
fn phone_v1() {
    let fixture = contract(Link::Wifi);
    assert!(fixture == contract(Link::Bluetooth));
    if let Some(path) = std::env::var_os("LUMO_PHONE_FIXTURE") {
        let data = serde_json::to_string_pretty(&fixture).unwrap();
        std::fs::write(path, format!("{data}\n")).unwrap();
    }
}
