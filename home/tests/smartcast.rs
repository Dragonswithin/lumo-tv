// SPDX-License-Identifier: GPL-2.0-or-later
//! Who may ask what, the keys that reach the TV, and what it says about itself.
//! The results are those of the original interface unless a test says otherwise.
#[allow(dead_code)]
#[path = "../synthetic.rs"]
mod synthetic;

use lumo_home::fastcgi::Outcome;
use lumo_home::remote::{KEYS, POWER};
use lumo_home::smartcast::answer;
use lumo_home::state::DEVICE;
use lumo_home::status::Refusal;
use serde_json::{Value, json};
use synthetic::Synthetic;

const VOLUME: &str = "/menu_native/dynamic/tv_settings/audio/volume";

/// Send a key request of a paired phone. Returns the result and its HTTP status.
fn press(tv: &mut Synthetic, body: &str) -> (String, u16) {
    let reply = answer(tv, true, "PUT", KEYS, body.as_bytes()).unwrap();
    assert_eq!(reply.body["URI"], KEYS);
    assert_eq!(reply.body.as_object().unwrap().len(), 2);
    let result = reply.body["STATUS"]["RESULT"].as_str().unwrap();
    (result.to_owned(), reply.code)
}

fn key(set: u64, code: u64) -> Value {
    json!({"CODESET": set, "CODE": code, "ACTION": "KEYPRESS"})
}

fn keys(list: &[Value]) -> String {
    json!({"KEYLIST": list}).to_string()
}

#[test]
fn only_two_answers_are_for_everyone() {
    let mut tv = Synthetic::new();
    let press = keys(&[key(11, 0)]);
    let change = json!({"REQUEST": "MODIFY", "VALUE": 1, "HASHVAL": 1}).to_string();
    for (method, path, body, open, known) in [
        ("GET", DEVICE, "", true, true),
        ("GET", POWER, "", true, true),
        ("PUT", DEVICE, "{}", false, true),
        ("PUT", POWER, "{}", false, true),
        ("PUT", KEYS, press.as_str(), false, true),
        ("GET", VOLUME, "", false, true),
        ("PUT", VOLUME, change.as_str(), false, true),
        ("GET", "/menu_native/static/tv_settings", "", false, true),
        ("GET", "/state/device/deviceinfo/", "", false, false),
        ("GET", "/state/device", "", false, false),
        ("GET", "/state/displayinfo", "", false, false),
        ("PUT", "/app/nothing?x=1", "nothing", false, false),
        ("GET", "/pairing/start", "", false, false),
        ("GET", "", "", false, false),
    ] {
        let mut ask = |paired| answer(&mut tv, paired, method, path, body.as_bytes());
        let (stranger, phone) = (ask(false), ask(true));
        if open {
            assert_eq!(stranger, phone, "{method} {path}");
        } else {
            assert_eq!(stranger, Err(Outcome::Unpaired), "{method} {path}");
        }
        let phone = phone.unwrap();
        let found = phone.body["STATUS"]["RESULT"] != "URI_NOT_FOUND";
        assert_eq!((found, phone.code), (known, 200), "{path}");
        assert_eq!(phone.body["URI"], path.split('?').next().unwrap());
    }
    assert_eq!(tv.keys.len(), 1);
}

/// The original also names VIZIO's and the advertising identifier here.
#[test]
fn the_tv_names_its_model_and_nothing_private() {
    let mut tv = Synthetic::new();
    let mut ask = |path| answer(&mut tv, false, "GET", path, b"").unwrap().body;
    assert_eq!(
        ask(POWER),
        json!({"STATUS": {"RESULT": "SUCCESS", "DETAIL": "Success"}, "URI": POWER, "ITEMS": [
            {"CNAME": "power_mode", "TYPE": "T_VALUE_V1", "NAME": "Power Mode", "VALUE": 1}]})
    );
    let device = ask(DEVICE)["ITEMS"][0].take();
    assert_eq!(
        (&device["CNAME"], &device["TYPE"]),
        (&json!("deviceinfo"), &json!("T_VIZIO_DEVICE_INFO_V1"))
    );
    let presets = [
        "Standard",
        "Calibrated",
        "Calibrated Dark",
        "Vivid",
        "Game",
        "Computer",
    ];
    assert_eq!(
        device["VALUE"],
        json!({"MODEL_NAME": "M60-D1", "SETTINGS_ROOT": "tv_settings", "SYSTEM_PICTURE_MODES": presets,
               "SYSTEM_INFO": {"MODEL_NAME": "M60-D1", "SERIAL_NUMBER": "LAB0000001", "VERSION": "0.0.1-lab"}})
    );
}

#[test]
fn a_reading_that_fails_is_a_refusal() {
    let mut tv = Synthetic::new();
    for path in [
        "state/device/power_mode",
        "system/systemInfo",
        "uli/is_updating",
    ] {
        tv.values.insert(path.to_owned(), Err(Refusal::BUSY));
    }
    for path in [POWER, DEVICE] {
        let body = answer(&mut tv, true, "GET", path, b"").unwrap().body;
        assert_eq!(body["STATUS"]["RESULT"], "BUSY");
        assert!(body.get("ITEMS").is_none());
    }
    // Whether the TV is updating is not known, so only the power keys are safe.
    assert_eq!(press(&mut tv, &keys(&[key(5, 1)])).0, "BUSY");
    assert_eq!(press(&mut tv, &keys(&[key(11, 0)])).0, "SUCCESS");
    assert_eq!(tv.keys, [key(11, 0)]);
}

/// Lumo Remote and Home Assistant use only keys that are in here.
#[test]
fn every_key_of_the_tv_arrives_as_it_was_sent() {
    let mut tv = Synthetic::new();
    let mut known = Vec::new();
    for set in 0..=20 {
        for code in 0..=300 {
            if press(&mut tv, &keys(&[key(set, code)])).0 == "SUCCESS" {
                known.push(key(set, code));
            }
        }
    }
    assert_eq!(known.len(), 150);
    assert_eq!(tv.keys, known);
    for (set, codes) in [
        (0, vec![8, 32, 45, 48, 57, 65, 122, 126]),
        (2, vec![0, 1, 2, 3]),
        (3, vec![0, 1, 2, 7, 8]),
        (4, vec![0, 3, 4, 6, 8, 15]),
        (5, vec![0, 1, 2, 3, 4]),
        (6, vec![0, 2]),
        (7, vec![1]),
        (8, vec![0, 1, 2]),
        (9, vec![0]),
        (11, vec![0, 1, 2]),
    ] {
        for code in codes {
            assert!(known.contains(&key(set, code)), "{set} {code}");
        }
    }
    tv.keys.clear();
    let text: Vec<_> = "Lumo 42".bytes().map(|byte| key(0, byte.into())).collect();
    let mut held = key(5, 0);
    held["ACTION"] = "KEYDOWN".into();
    let mut list = text.clone();
    list.push(held.clone());
    // Clients may add a field that the TV does not use.
    held["MODIFIER"] = 0.into();
    let mut sent = text;
    sent.push(held);
    assert_eq!(press(&mut tv, &keys(&sent)), ("SUCCESS".to_owned(), 200));
    assert_eq!(tv.keys, list);
}

#[test]
fn refused_keys_never_reach_the_tv() {
    let mut tv = Synthetic::new();
    for (body, result, code) in [
        ("{}", "INVALID_PARAMETER", 200),
        ("[]", "INVALID_PARAMETER", 200),
        ("nothing", "INVALID_PARAMETER", 400),
        ("", "INVALID_PARAMETER", 400),
        (r#"{"KEYLIST":null}"#, "INVALID_PARAMETER", 200),
        (r#"{"KEYLIST":[]}"#, "NOT_SUPPORTED", 200),
        (r#"{"KEYLIST":{}}"#, "NOT_SUPPORTED", 200),
        (r#"{"KEYLIST":"x"}"#, "NOT_SUPPORTED", 200),
        (r#"{"KEYLIST":[{}]}"#, "INVALID_PARAMETER", 200),
        (r#"{"KEYLIST":[5]}"#, "INVALID_PARAMETER", 200),
        (
            r#"{"KEYLIST":[{"CODESET":5,"CODE":1}]}"#,
            "INVALID_PARAMETER",
            200,
        ),
        (
            r#"{"KEYLIST":[{"CODESET":5,"ACTION":"KEYPRESS"}]}"#,
            "INVALID_PARAMETER",
            200,
        ),
        (
            r#"{"KEYLIST":[{"CODESET":5,"CODE":1,"ACTION":"OTHER"}]}"#,
            "NOT_SUPPORTED",
            200,
        ),
        (
            r#"{"KEYLIST":[{"CODESET":"5","CODE":"1","ACTION":"KEYPRESS"}]}"#,
            "NOT_SUPPORTED",
            200,
        ),
        (
            r#"{"KEYLIST":[{"CODESET":-1,"CODE":-1,"ACTION":"KEYPRESS"}]}"#,
            "NOT_SUPPORTED",
            200,
        ),
        // The original presses 1 for this one.
        (
            r#"{"KEYLIST":[{"CODESET":5,"CODE":1.5,"ACTION":"KEYPRESS"}]}"#,
            "NOT_SUPPORTED",
            200,
        ),
    ] {
        assert_eq!(press(&mut tv, body), (result.to_owned(), code), "{body}");
    }
    // The original presses the keys that it knows and reports success.
    let mixed = [key(0, 65), key(99, 1), key(0, 66)];
    assert_eq!(press(&mut tv, &keys(&mixed)).0, "NOT_SUPPORTED");
    let reading = answer(&mut tv, true, "GET", KEYS, b"").unwrap();
    assert_eq!(reading.body["STATUS"]["RESULT"], "NOT_SUPPORTED");
    assert!(tv.keys.is_empty());
}

#[test]
fn an_update_leaves_only_the_power_keys() {
    let mut tv = Synthetic::new();
    tv.set("uli/is_updating", 1.into());
    for list in [
        vec![key(5, 1)],
        vec![key(11, 0), key(4, 8)],
        vec![key(11, 2)],
    ] {
        assert_eq!(press(&mut tv, &keys(&list)).0, "BLOCKED");
    }
    assert!(tv.keys.is_empty());
    for code in [0, 1] {
        assert_eq!(press(&mut tv, &keys(&[key(11, code)])).0, "SUCCESS");
    }
    assert_eq!(tv.keys, [key(11, 0), key(11, 1)]);
}
