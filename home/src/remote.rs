// SPDX-License-Identifier: GPL-2.0-or-later
//! Pure SmartCast boundary for the disconnected lab. It has no transport,
//! authentication state, or authority to change a setting or launch a URL.
use crate::{Key, Observation, PORTS, Page, number, port};
use lumo_manager::{Port, Signal, Source};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const INPUT: &str = "/menu_native/dynamic/tv_settings/devices/current_input";
pub const INPUTS: &str = "/menu_native/dynamic/tv_settings/devices/current_inputs";
pub const KEYS: &str = "/key_command/";
pub const POWER: &str = "/state/device/power_mode";
pub const APP: &str = "/app/current";
pub const LAUNCH: &str = "/app/launch";
pub const INFO: &str = "/menu_native/dynamic/tv_settings/system/system_information/tv_information";

/// Home opens the launcher. Take other navigation only while it has focus.
/// An unowned or mixed batch goes to the existing handler in its entirety.
/// In particular, Menu, volume, wake, typing and playback stay there.
pub fn navigation(page: Page, method: &str, path: &str, body: &Value) -> Option<Key> {
    if method != "PUT" || path != KEYS || body.as_object()?.len() != 1 {
        return None;
    }
    let [key] = body.get("KEYLIST")?.as_array()?.as_slice() else {
        return None;
    };
    if key.as_object()?.len() != 3 || key.get("ACTION")? != "KEYPRESS" {
        return None;
    }
    match (key.get("CODESET")?.as_u64()?, key.get("CODE")?.as_u64()?) {
        (4, 15) => Some(Key::Home),
        _ if page == Page::Closed => None,
        (3, 8) => Some(Key::Up),
        (3, 0) => Some(Key::Down),
        (3, 1) => Some(Key::Left),
        (3, 7) => Some(Key::Right),
        (3, 2) => Some(Key::Ok),
        (4, 0) => Some(Key::Back),
        (4, 3) => Some(Key::Exit),
        _ => None,
    }
}

pub fn success(reply: &Value) -> bool {
    reply
        .pointer("/STATUS/RESULT")
        .is_some_and(|s| s == "SUCCESS")
}

fn leaf(reply: &Value) -> Option<&Value> {
    if !success(reply) {
        return None;
    }
    let [leaf] = reply["ITEMS"].as_array()?.as_slice() else {
        return None;
    };
    Some(leaf)
}

fn flag(row: &Value, name: &str, fallback: bool) -> Option<bool> {
    match row.get(name) {
        Some(Value::Bool(value)) => Some(*value),
        Some(Value::String(word)) if word == "TRUE" => Some(true),
        Some(Value::String(word)) if word == "FALSE" => Some(false),
        None => Some(fallback),
        _ => None,
    }
}

pub(crate) fn source(id: &str) -> Source {
    match id {
        "cast" | "smartcast" => Source::Apps,
        _ => PORTS
            .into_iter()
            .find(|n| id == format!("hdmi{n}"))
            .map_or(Source::Other, |p| Source::Hdmi(port(p))),
    }
}

fn choices(reply: &Value) -> Option<&[Value]> {
    Some(leaf(reply)?.get("VALUE")?.as_array()?.as_slice())
}

/// A selected but hidden port remains a valid observation. Visibility and
/// permission to switch are independent of the presence of video.
pub fn observe(reply: &Value) -> Option<Observation> {
    let mut selected = None;
    let mut available = [false; 5];
    let mut seen = BTreeSet::new();
    for row in choices(reply)? {
        let id = row.get("CNAME")?.as_str()?;
        if id.is_empty() || !seen.insert(id) {
            return None;
        }
        let input = source(id);
        if flag(row, "SELECTED", false)? && selected.replace(input).is_some() {
            return None;
        }
        if let Source::Hdmi(p) = input {
            available[number(p) as usize - 1] =
                flag(row, "ENABLED", false)? && flag(row, "VISIBLE", true)?;
        }
    }
    Some(Observation {
        source: selected?,
        signal: Signal::Unknown,
        video: None,
        available,
    })
}

/// Accept a paired reader's information reply between two independent
/// current-input lists. Keep a known selection even if the TV cannot
/// describe its video. An empty reply alone cannot prove "No signal".
pub fn observe_signal(before: &Value, information: &Value, after: &Value) -> Option<Observation> {
    let view = observe(before)?;
    if !success(information)
        || observe(after)? != view
        || choices(before)? != choices(after)?
        || leaf(before)?["CNAME"] != "current_inputs"
        || leaf(after)?["CNAME"] != "current_inputs"
    {
        return None;
    }
    let fields = information["ITEMS"].as_array()?;
    if let Source::Hdmi(port) = view.source
        && let Some(video) = crate::signal::Video::from_items(port, fields)
    {
        return Some(view.with_video(video));
    }
    Some(view)
}

/// Build a single MODIFY body only from fresh, consistent device responses.
/// Use NAME on the wire, never CNAME or the viewer's label. A change while
/// obtaining HASHVAL invalidates the request before dispatch.
pub fn switch_body(before: &Value, current: &Value, after: &Value, target: Port) -> Option<Value> {
    let view = observe(before)?;
    if !view.allows(target)
        || view.source == Source::Hdmi(target)
        || observe(after)? != view
        || choices(before)? != choices(after)?
    {
        return None;
    }
    let item = leaf(current)?;
    if item.get("CNAME")? != "current_input"
        || !flag(item, "ENABLED", true)?
        || flag(item, "READONLY", false)?
    {
        return None;
    }
    let hash = item.get("HASHVAL")?;
    if !(hash.is_i64() || hash.is_u64() || hash.as_str().is_some_and(|s| !s.is_empty())) {
        return None;
    }
    let active = item.get("VALUE")?.as_str()?;
    let list = choices(after)?;
    let selected = list
        .iter()
        .find(|r| flag(r, "SELECTED", false) == Some(true))?;
    if active.is_empty() || (selected["NAME"] != active && selected["CUSTOM_NAME"] != active) {
        return None;
    }
    let cname = format!("hdmi{}", number(target));
    let row = list.iter().find(|r| r["CNAME"] == cname)?;
    let name = row.get("NAME")?.as_str()?;
    if name.trim().is_empty() || list.iter().filter(|r| r["NAME"] == name).count() != 1 {
        return None;
    }
    Some(json!({"REQUEST":"MODIFY","HASHVAL":hash,"VALUE":name}))
}

/// Current app identity is useful only on the apps source. It is never
/// by itself proof of a ready window. A web page has a separate identity.
pub fn reported_app(inputs: &Value, current: &Value, wanted: &Value) -> bool {
    if !matches!(
        observe(inputs),
        Some(Observation {
            source: Source::Apps,
            ..
        })
    ) || !success(current)
    {
        return false;
    }
    let Some(app) = current.pointer("/ITEM/VALUE") else {
        return false;
    };
    let Some(id) = wanted["APP_ID"].as_str().filter(|s| !s.is_empty()) else {
        return false;
    };
    if app["APP_ID"] != id {
        return false;
    }
    let Some(namespace) = wanted["NAME_SPACE"].as_u64() else {
        return false;
    };
    let Some(actual) = app["NAME_SPACE"].as_u64().or_else(|| {
        let raw = app["NAME_SPACE"].as_str()?;
        let n = raw.parse::<u64>().ok()?;
        (n.to_string() == raw).then_some(n)
    }) else {
        return false;
    };
    if id == "17" && (namespace == 4 || actual == 4) {
        return namespace == actual
            && wanted
                .get("MESSAGE")
                .is_some_and(|m| (m.is_null() || m.is_string()) && app.get("MESSAGE") == Some(m));
    }
    namespace == actual || matches!((namespace, actual), (2, 4) | (4, 2))
}
