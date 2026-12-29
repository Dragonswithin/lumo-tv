// SPDX-License-Identifier: GPL-2.0-or-later
//! The inputs of the TV and their three names, and the devices that name themselves.
//!
//! Programs use the short one, such as `hdmi1`. The one that is printed on the TV, such as
//! `HDMI-1`, stands where the present input is told. A person can give an input a name of
//! its own. Without one, the printed name takes its place.
use crate::reply::{Fields, Refusal};
use crate::settings::table::{ROOT, table};
use crate::state::State;
use lumo_line::{cast, hub};
use serde_json::{Value, json};

const CURRENT: &str = "devices/current_input";
pub const APP: &str = "/app/current";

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
    let value = presented(tv)?
        .map(|id| json!({"NAME_SPACE":app_namespace(id), "APP_ID":id, "MESSAGE":null}));
    let item = json!({"TYPE":"T_APP_V1", "VALUE":value});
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

/// A physical source is selected as soon as the base tunes it. For the
/// optional input the first page must have reached the layer. Only repeat
/// the read, never the selection. This runs outside the display loop.
pub fn confirm_hub(base: &mut dyn crate::program::Program) -> Result<State, crate::reply::Refusal> {
    use crate::reply::Refusal;
    use std::time::{Duration, Instant};
    let until = Instant::now() + Duration::from_millis(950);
    loop {
        let state = State::ask(base)?;
        if state.word(CURRENT) == Some(hub::NAME) {
            return Ok(state);
        }
        if !state
            .inputs()
            .any(|input| input["id"] == hub::ID && input["opening"] == true)
        {
            return Err(Refusal::FAILURE);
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
