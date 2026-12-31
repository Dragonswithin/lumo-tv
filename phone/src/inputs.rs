// SPDX-License-Identifier: GPL-2.0-or-later
//! The inputs of the TV and their three names, and the devices that name themselves.
//!
//! Programs use the short one, such as `hdmi1`. The one that is printed on the TV, such as
//! `HDMI-1`, stands where the present input is told. A person can give an input a name of
//! its own. Without one, the printed name takes its place.
use crate::program::Program;
use crate::reply::{Fields, Refusal};
use crate::settings::table::{ROOT, table};
use crate::state::State;
use lumo_line::{cast, desktop, hub};
use serde_json::{Value, json};

const CURRENT: &str = "devices/current_input";
pub const APP: &str = "/app/current";
pub const APPS: &str = "/app/list";

/// Current-app namespaces of the remote protocol. A receiver input
/// makes no assertion about which Google app is running inside it.
const INPUT: u8 = 8;
const PROGRAM: u8 = 3;
const PAGE: u8 = 4;

pub(crate) fn app_namespace(id: &str) -> Option<u8> {
    if hub::program(id) {
        Some(if id.starts_with("web.") {
            PAGE
        } else {
            PROGRAM
        })
    } else if id == desktop::CARD {
        // Only to say that it is open. `launch` and the list take what `hub::program` knows.
        Some(PAGE)
    } else if id == cast::ID || matches!(id.as_bytes(), [b'h', b'd', b'm', b'i', b'1'..=b'5']) {
        Some(INPUT)
    } else {
        None
    }
}

pub(crate) fn presented(tv: &State) -> Result<Option<&str>, Refusal> {
    let Some(id) = tv.foreground()? else {
        return Ok(None);
    };
    let source = match app_namespace(id).ok_or(Refusal::FAILURE)? {
        INPUT => id,
        _ => hub::ID,
    };
    let name = printed(source).ok_or(Refusal::FAILURE)?;
    if tv.word(CURRENT) != Some(name) || tv.inputs().filter(|i| i["id"] == source).count() != 1 {
        return Err(Refusal::FAILURE);
    }
    Ok(Some(id))
}

pub fn current_app(tv: &State) -> Result<Fields, Refusal> {
    let id = presented(tv)?;
    let value = id.map(|id| json!({"NAME_SPACE":app_namespace(id), "APP_ID":id, "MESSAGE":null}));
    let mut item = json!({"TYPE":"T_APP_V1", "VALUE":value});
    if id == Some(desktop::CARD) {
        // The list of apps, which has the other names, doesn't have the desktop.
        item["NAME"] = desktop::NAME.into();
    }
    Ok(Fields::from_iter([("ITEM".into(), item)]))
}

/// The inputs that are programs, each with its ID and its name.
const PROGRAMS: [(&str, &str); 2] = [(cast::ID, cast::NAME), (hub::ID, hub::NAME)];

/// The name of an input that is a program.
fn program(id: &str) -> Option<&'static str> {
    let mut all = PROGRAMS.into_iter();
    all.find_map(|(known, name)| (known == id).then_some(name))
}

/// The name supplied by the app is fixed. It cannot be renamed using the
/// physical input editor. Omit it from both trees if the app is absent.
pub fn program_entries(tv: &State, live: bool, short: bool) -> Vec<Value> {
    let there = |(id, _): &(&str, &str)| tv.inputs().any(|input| input["id"] == *id);
    let entry = |(id, name): (&str, &str)| {
        let mut item = json!({"CNAME": id, "NAME": name, "TYPE": "T_DEVICE_V1"});
        if live {
            item["HASHVAL"] = 1.into();
            if !short {
                item["VALUE"] = json!({"NAME": name, "METADATA": ""});
            }
        }
        if !live || !short {
            item["READONLY"] = "TRUE".into();
        }
        item
    };
    PROGRAMS.into_iter().filter(there).map(entry).collect()
}

/// The name that is printed on the TV.
pub fn printed(id: &str) -> Option<&'static str> {
    if let Some(name) = program(id) {
        return Some(name);
    }
    let folder = table().find(&format!("{ROOT}/devices/{id}"))?;
    Some(folder.label)
}

/// The name for people.
pub fn name<'a>(tv: &'a State, id: &str) -> Option<&'a str> {
    if let Some(name) = program(id) {
        return Some(name);
    }
    let own = tv.word(&format!("devices/{id}/name_input"))?;
    if own.is_empty() {
        return printed(id);
    }
    Some(own)
}

/// Reads already show Hub during startup. Finish a selection request
/// only after the first page is visible. Only repeat the read, never
/// the selection. This runs outside the display loop.
pub fn confirm_hub(base: &mut dyn crate::program::Program) -> Result<State, crate::reply::Refusal> {
    use crate::reply::Refusal;
    use std::time::{Duration, Instant};
    let until = Instant::now() + Duration::from_millis(950);
    loop {
        let state = State::ask(base)?;
        let entry = state.inputs().find(|input| input["id"] == hub::ID);
        if entry.ok_or(Refusal::FAILURE)?["opening"] != true {
            return (state.word(CURRENT) == Some(hub::NAME))
                .then_some(state)
                .ok_or(Refusal::FAILURE);
        }
        if Instant::now() >= until {
            return Err(Refusal::BUSY);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The printed name of the input that a program means by one of its two fixed names.
pub fn find(tv: &State, wanted: &str) -> Option<&'static str> {
    let ids = tv.inputs().filter_map(|input| input["id"].as_str());
    let mut names = ids.filter_map(|id| Some((id, printed(id)?)));
    let (_, printed) = names.find(|(id, printed)| wanted == *id || wanted == *printed)?;
    Some(printed)
}

/// All inputs, in the form of the interface.
pub fn list(tv: &State) -> Value {
    let row = |id: &str| {
        let printed = printed(id)?;
        let visible = tv.word(&format!("devices/{id}/hide_input"));
        Some(json!({
            "CNAME": id,
            "NAME": printed,
            "CUSTOM_NAME": name(tv, id)?,
            "INPUT_TYPE": 0,
            "ENABLED": true,
            "VISIBLE": visible != Some("Hidden"),
            "SELECTED": tv.word(CURRENT) == Some(printed),
        }))
    };
    let ids = tv.inputs().filter_map(|input| input["id"].as_str());
    ids.filter_map(row).collect()
}

/// Everybody who has told the TV a name over HDMI-CEC. The first two fields are those of the
/// interface. Lumo Remote only reads `NAME`, so that one also has to say where the device is.
pub fn devices(tv: &State) -> Value {
    let row = |device: &Value| {
        let name = device["name"].as_str()?;
        let socket = printed(device["input"].as_str()?)?;
        Some(json!({
            "OSDName": name,
            "LogicalAddress": device["address"],
            "NAME": format!("{name} ({socket})"),
        }))
    };
    tv.devices().filter_map(row).collect()
}

/// The longest list: Player, Hub's twelve packages, the web apps and the streaming apps. Lumo
/// Remote and Lumo CLI refuse a longer one, so they have the same number.
const MOST: usize = 1 + 12 + lumo_line::web::LIMIT + lumo_line::streaming::LIMIT;

/// Limit the result to the same IDs the launch route can understand.
/// A failed or older Base is different from an empty installation.
pub(crate) fn installed(base: &mut dyn Program) -> Result<Fields, Refusal> {
    let replies = base
        .ask(&json!({"order":"apps"}))
        .map_err(|failure| match failure {
            crate::program::Failure::Refused(_) => Refusal::URI_NOT_FOUND,
            other => other.into(),
        })?;
    let [reply] = replies.as_slice() else {
        return Err(Refusal::FAILURE);
    };
    inventory(&reply["apps"])
}

/// An entry that a phone could not take is left out, and so is one too many. The list then says
/// that it is not complete. The others stay, because without them no app could be opened.
fn inventory(report: &Value) -> Result<Fields, Refusal> {
    let source = report["items"].as_array().ok_or(Refusal::FAILURE)?;
    let complete = report["complete"].as_bool().ok_or(Refusal::FAILURE)?;
    let mut seen = std::collections::BTreeSet::new();
    let entry = |row| entry(row).filter(|_| seen.insert(row["id"].as_str()));
    let items: Vec<Value> = source.iter().filter_map(entry).take(MOST).collect();
    let complete = complete && items.len() == source.len();
    Ok(Fields::from_iter([
        ("ITEMS".into(), Value::Array(items)),
        ("COMPLETE".into(), json!(complete)),
    ]))
}

/// One app in the form of the interface, or none if a phone could not name or open it.
fn entry(row: &Value) -> Option<Value> {
    let id = row["id"].as_str()?;
    let title = row["name"].as_str()?;
    let named = if id == lumo_line::player::ID {
        title == lumo_line::player::NAME
    } else if id.starts_with("web.") {
        lumo_line::web::valid_title(title)
    } else {
        !title.is_empty()
            && title.trim() == title
            && title.len() <= 24
            && title.bytes().all(|b| (32..=126).contains(&b))
    };
    (named && hub::program(id) && id != hub::ID).then_some(())?;
    Some(json!({
        "NAME":title,"TYPE":"T_APP_V1","ENABLED":row["enabled"].as_bool()?,"LOCKED":row["locked"].as_bool()?,
        "VALUE":{"NAME_SPACE":app_namespace(id),"APP_ID":id,"MESSAGE":null}
    }))
}

#[test]
fn installed_entries_allow_no_catalog_actions_urls_or_duplicate_ids() {
    let web = json!({"name":"Photos", "id":"web.photos", "enabled":true, "locked":true, "login":"hidden"});
    let local =
        json!({"name":"Score", "id":"app.score", "enabled":false, "locked":false,"pins":[]});
    let list = inventory(&json!({"items":[web,local],"complete":false})).unwrap();
    assert_eq!(list["COMPLETE"], false);
    assert_eq!(
        list["ITEMS"][0],
        json!({"NAME":"Photos","TYPE":"T_APP_V1","LOCKED":true,"ENABLED":true,
        "VALUE":{"NAME_SPACE":4,"APP_ID":"web.photos","MESSAGE":null}})
    );
    assert_eq!(list["ITEMS"][1]["VALUE"]["NAME_SPACE"], 3);
    assert_eq!(list["ITEMS"][1]["ENABLED"], false);
    // What a phone could not take costs its own entry and nothing else.
    let without = |bad: &Value| {
        let list = inventory(&json!({"complete":true,"items":[bad,local,bad]})).unwrap();
        assert_eq!(list["COMPLETE"], false, "{bad}");
        list["ITEMS"].as_array().unwrap().len()
    };
    assert_eq!(without(&local), 1);
    for id in [
        "lumohub",
        "web.screen",
        desktop::CARD,
        "app.",
        "tv.player",
        "https://example.org",
        "app.score.1",
        "hdmi5",
        "chromecast",
    ] {
        let mut row = web.clone();
        row["id"] = json!(id);
        assert_eq!(without(&row), 1, "{id}");
    }
    for (field, bad) in [
        ("name", json!(" Photos")),
        ("enabled", json!(1)),
        ("locked", json!(null)),
    ] {
        let mut row = web.clone();
        row[field] = bad;
        assert_eq!(without(&row), 1, "{field}");
    }
    assert!(inventory(&json!({"items":[web]})).is_err());
    assert!(inventory(&json!({"complete":true})).is_err());
}

#[test]
fn a_phone_gets_every_one_of_many_streaming_apps() {
    let app = |n| json!({"name":format!("Service {n}"),"id":format!("web.a{n}"),"enabled":true,"locked":false});
    let list = |count: usize| {
        let apps: Vec<_> = (0..count).map(app).collect();
        let list = inventory(&json!({"complete":true,"items":apps})).unwrap();
        let answer = crate::http::answer(200, &json!(list), false).len();
        // Lumo Remote and Lumo CLI read this much of an answer.
        assert!(answer < 1 << 20, "{answer}");
        (
            list["ITEMS"].as_array().unwrap().len(),
            list["COMPLETE"] == true,
        )
    };
    assert_eq!(list(80), (80, true));
    assert_eq!(list(MOST), (MOST, true));
    assert_eq!(list(MOST + 1), (MOST, false));
}
