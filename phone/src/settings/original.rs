// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV's original answers to a phone if it is set like the base, for the tests.
//!
//! The answers come from `lumo_home`, which was compared with the original program over
//! 1,815 requests. `adapt` has the differences that are always there, with their reasons.
//! Those of a single state are in its test.
use super::*;
use crate::api::tests::Lab;
use lumo_home::apps::List;
use lumo_home::status::Refusal as Other;
use lumo_home::tv::{Reading as Known, Tv};
use std::collections::BTreeMap;

/// The original's settings service, with the values that the base has.
struct Original {
    values: BTreeMap<String, Known>,
    /// The values from the first change on.
    later: BTreeMap<String, Known>,
    changes: Vec<(String, Value)>,
}

impl Tv for Original {
    fn read(&mut self, path: &str) -> Result<Known, Other> {
        self.values.get(path).cloned().ok_or(Other::URI_NOT_FOUND)
    }

    fn write(&mut self, path: &str, _: &str, value: &Value) -> Result<(), Other> {
        self.changes.push((path.into(), value.clone()));
        self.values = std::mem::take(&mut self.later);
        Ok(())
    }

    fn press(&mut self, _: &Value) -> Result<(), Other> {
        unreachable!("no test here presses a key")
    }

    fn apps(&mut self) -> List {
        List::default()
    }
}

/// What the original's settings service would say if its TV were set like this.
fn values(lab: &mut Lab) -> BTreeMap<String, Known> {
    let state = State::ask(&mut lab.base.clone()).unwrap();
    let mut values = BTreeMap::new();
    let mut add = |path: String, value: Value| values.insert(path, value.into());
    let mut rows = Vec::new();
    for number in 1..=5 {
        let (id, printed) = (format!("hdmi{number}"), format!("HDMI-{number}"));
        let own = state.word(&format!("devices/{id}/name_input")).unwrap();
        let name = if own.is_empty() { &printed } else { own };
        let label = json!({"NAME": name, "METADATA": ""});
        add(
            format!("tv_settings/devices/{id}/name_input"),
            label.clone(),
        );
        add(format!("tv_settings/devices/name_input/{id}"), label);
        let hidden = state.word(&format!("devices/{id}/hide_input")) == Some("Hidden");
        let selected = state.word(CURRENT_INPUT) == Some(&printed);
        rows.push(
            json!({"CNAME": id, "NAME": printed, "CUSTOM_NAME": name, "INPUT_TYPE": 0,
            "ENABLED": true, "VISIBLE": !hidden, "SELECTED": selected}),
        );
    }
    add("system/input/list".into(), rows.into());
    let about = "tv_settings/system/system_information/tv_information/";
    for (name, value) in [
        ("cast_name", state.name()),
        ("serial_number", "LAB0123456789AB"),
        ("model_name", "M60-D1"),
        ("version", "1.2.3"),
        ("source_type", "HDMI"),
    ] {
        add(format!("{about}{name}"), value.into());
    }
    let mut display = json!({"CONTENT_FORMAT": 0, "CHROMA_SUBSAMPLING": 0, "PANEL_FREQ": 60});
    if let Some(rate) = state.picture()["rate"].as_u64() {
        display["HAS_SIGNAL"] = true.into();
        display["CONTENT_FREQ"] = rate.into();
        display["PANEL_FREQ"] = if rate % 60 == 0 { 60 } else { rate }.into();
        add(format!("{about}resolution"), "1080p".into());
        add(format!("{about}vertical_frequency"), rate.into());
        let hdr = state.picture()["hdr"].as_str().unwrap_or("NO");
        add(format!("{about}hdr"), hdr.into());
    }
    add("system/displayInfo".into(), display);
    add("tv_settings/cast/soft_ap_status".into(), "Off".into());
    // Surround sound can arrive at any time, so the form for a digital device always counts.
    let sound = json!({"IS_TRANSCODE_ENABLE": true});
    add("system/audioInfo".into(), sound);
    // Nobody has told the TV a name.
    let devices = "tv_settings/system/cec/device_discovery";
    add(devices.into(), json!([]));
    let phones = json!([{"DEVICE ID": "phone-1", "DEVICE NAME": "A phone"}]);
    add(
        "tv_settings/system/mobile_devices/paired_devices".into(),
        phones,
    );
    for setting in state.settings() {
        let path = format!("tv_settings/{}", setting["path"].as_str().unwrap());
        if path.ends_with("/name_input") {
            continue;
        }
        let mut reading = Known::from(setting["value"].clone());
        if let Some(entry) = table().find(&path)
            && let Kind::Open(_) = entry.kind
        {
            let words = table().words(entry).iter().map(|&word| word.into());
            let own = setting["choices"].as_array().into_iter().flatten();
            let own = own.map(|word| word.as_str().unwrap().into());
            reading.choices = words.chain(own).collect();
        }
        values.insert(path, reading);
    }
    // The page for the calibration repeats what is calibrated there.
    for (again, first) in [
        ("picture_mode", "picture_mode"),
        ("color_temperature", "more_picture/color_temperature"),
    ] {
        let word = Value::from(state.word(&format!("picture/{first}")).unwrap());
        let again = format!("tv_settings/picture/color_calibration/{again}");
        values.insert(again, word.into());
    }
    // `network` has tests for these values, so only the rest of each answer counts here.
    let network = Network::ask(&mut lab.net.clone()).unwrap();
    let folders = ["network", "system/system_information/network_information"];
    let folders = folders.map(|folder| table().find(&format!("{ROOT}/{folder}")).unwrap());
    let mut entries = Vec::from(folders);
    while let Some(entry) = entries.pop() {
        entries.extend(table().below(entry));
        if let Some(value) = network.value(entry.place()) {
            values.insert(entry.path.clone(), value.into());
        }
    }
    values
}

/// Whether the TV has an entry with this path or below it.
fn has(values: &BTreeMap<String, Known>, path: &str) -> bool {
    let actions = [
        "timers/blank_screen",
        "picture/picture_mode_edit/save_picture_mode",
        "picture/picture_mode_edit/reset_picture_mode",
        "picture/picture_mode_edit/delete_picture_mode",
        "picture/color_calibration/reset_color_tuner",
        "system/reset_and_admin/factory_reset",
        "system/reset_and_admin/service_reset",
        "system/mobile_devices/delete_paired_device",
        "devices/current_inputs",
        "network/start_ap_search",
        "network/stop_ap_search",
        "network/forget_wifi_network",
        "network/test_connection/test_connection",
        "network/test_connection/retest",
    ];
    let actions = actions.map(|place| format!("tv_settings/{place}"));
    let folder = format!("{path}/");
    let mut known = values.keys().chain(&actions);
    known.any(|known| known == path || known.starts_with(&folder))
}

/// The original has product names of its maker here, some technical terms, and a wrong unit.
/// Lumo says what it is.
fn rename(path: &str, fields: &mut serde_json::Map<String, Value>) {
    let own = match path.rsplit('/').next() {
        Some("active_led_zones") => "Local Dimming",
        Some("clear_action") => "Motion Clarity",
        Some("rj45_mac_address") => "Cable MAC",
        Some("wireless_mac_address" | "wlan_mac_address") => "Wi-Fi MAC",
        Some("soft_ap_status") => "Setup Network",
        Some("1k_hz") => "1 kHz",
        Some("3k_hz") => "3 kHz",
        Some("10k_hz") => "10 kHz",
        _ => return,
    };
    if let Some(name) = fields.get_mut("NAME") {
        *name = own.into();
    }
}

/// The original names its time zones by their distance from UTC, and nobody can choose one
/// while the network sets the clock. Here a person always says where the TV is.
fn move_zone(path: &str, fields: &mut serde_json::Map<String, Value>) {
    let words = table().words(table().find(path).unwrap());
    if let Some(known) = fields.get_mut("ELEMENTS") {
        *known = json!(words);
    }
    if let Some(value) = fields.get("VALUE") {
        let place = words.iter().position(|word| *value == **word);
        fields.insert("INDEX".into(), json!(place));
    }
    fields.remove("ENABLED");
    fields.remove("HIDDEN");
}

/// Change what the original says about this place and all below it to what is right for this
/// TV: some entries do not exist, and some are different on purpose.
fn adapt(values: &BTreeMap<String, Known>, path: &str, about: &mut Value) {
    if let Some(Value::Array(items)) = about.get_mut("ITEMS") {
        let path = |item: &Value| format!("{path}/{}", item["CNAME"].as_str().unwrap());
        let is_unlisted = |path: &str| table().find(path).is_some_and(|entry| entry.unlisted);
        items.retain(|item| has(values, &path(item)) && !is_unlisted(&path(item)));
        items
            .iter_mut()
            .for_each(|item| adapt(values, &path(item), item));
    }
    let fields = about.as_object_mut().unwrap();
    rename(path, fields);
    if path.ends_with("/timezone") {
        move_zone(path, fields);
    }
    if path.ends_with("/backlight") {
        // The original locks this while the light in the room counts, because it leaves the
        // value out then. In the base both count. So an app that brings back a saved copy can
        // bring back this value, too.
        fields.remove("ENABLED");
    }
    if path.ends_with("/picture_size") || path.ends_with("/picture_position") {
        // The base keeps these for each input. The original only offers them for the
        // picture on the screen, and not for a large or a fast one.
        fields.remove("ENABLED");
        fields.remove("HIDDEN");
    }
    if path.ends_with("/devices/current_input") {
        // The original hides this. An app that shows the settings of one input begins with
        // the present one, and by its name it does not find one that a person has renamed.
        fields.remove("HIDDEN");
    }
    if path.ends_with("/manual_setup") {
        // The original hides its form for a fixed address, and no app offers what is hidden.
        // Lumo TV finds out first whether an address works, so everybody may use the form.
        fields.remove("HIDDEN");
    }
    if path.ends_with("/test_connection/test_connection") {
        // The original hides this and shows `retest`. So an app would offer a second test,
        // and never the first.
        fields.remove("HIDDEN");
    }
    if path.ends_with("_ap_search") && fields.contains_key("HIDDEN") {
        // The original always hides the search for radio networks. An app can use it to move
        // the TV into another one, but not away from a cable.
        let connection = values.get("tv_settings/network/connection_type");
        if connection.is_some_and(|known| known.value == "Wi-Fi") {
            fields.remove("HIDDEN");
        } else {
            fields.insert("ENABLED".into(), "FALSE".into());
        }
    }
}

/// Take away what the original sends and no client is known to read: a list of numbers for
/// the folders, the request once more, and a group for each entry.
fn leave_out(answer: &mut Value) {
    match answer {
        Value::Object(fields) => {
            fields.retain(|name, _| !["HASHLIST", "PARAMETERS", "GROUP"].contains(&name.as_str()));
            fields.values_mut().for_each(leave_out);
        }
        Value::Array(rows) => rows.iter_mut().for_each(leave_out),
        _ => {}
    }
}

/// Each program has numbers of its own for what is true now, and sentences of its own for
/// people. What counts is where they are.
pub fn level(answer: &mut Value) {
    let any = |number: &mut Value| {
        if number.is_u64() {
            *number = "any number".into();
        }
    };
    match answer {
        Value::Object(fields) => {
            for (name, value) in fields {
                match (name.as_str(), value) {
                    ("HASHVAL", number) => any(number),
                    ("DETAIL", text) => *text = "any sentence".into(),
                    (_, value) => level(value),
                }
            }
        }
        Value::Array(rows) => rows.iter_mut().for_each(level),
        _ => {}
    }
}

/// What a phone would send to the original instead of this request: the same with its
/// number, if the request has the right one of this program.
fn translate(original: &mut Original, mine: &Value, uri: &str, body: &str) -> Option<String> {
    let mut request: Value = serde_json::from_str(body).ok()?;
    let number = request.as_object_mut()?.get_mut("HASHVAL")?;
    let item = &mine["ITEMS"][0];
    if *number != item["HASHVAL"] {
        return None;
    }
    let now = lumo_home::smartcast::answer(original, true, "GET", uri, b"").ok()?;
    let mut items = now.body["ITEMS"].as_array()?.iter();
    *number = items.find(|other| other["CNAME"] == item["CNAME"])?["HASHVAL"].clone();
    Some(request.to_string())
}

/// The answers of this program and of the original to one request, and the changes that
/// the original's settings service was asked for.
pub fn both(
    lab: &mut Lab,
    method: &str,
    uri: &str,
    body: &str,
) -> (Value, Value, Vec<(String, Value)>) {
    let before = values(lab);
    let now = lab.ask("GET", uri, "").body;
    let mut mine = lab.ask(method, uri, body);
    let mut original = Original {
        values: before.clone(),
        later: values(lab),
        changes: Vec::new(),
    };
    let translated = translate(&mut original, &now, uri, body);
    let body = translated.as_deref().unwrap_or(body);
    let other = lumo_home::smartcast::answer(&mut original, true, method, uri, body.as_bytes());
    let Ok(mut other) = other else {
        panic!("the phone is paired");
    };
    level(&mut mine.body);
    leave_out_own(&mut mine.body);
    level(&mut other.body);
    leave_out(&mut other.body);
    assert_eq!(mine.code, other.code, "{method} {uri}");
    let path = uri.split('?').next().unwrap();
    if method == "GET"
        && let Some(Place { entry, .. }) = Place::find(path)
    {
        let place = match entry.kind {
            Kind::Folder(_) => &entry.path,
            _ => entry.folder(),
        };
        adapt(&before, place, &mut other.body);
    } else if let Some(Value::Array(items)) = other.body.get_mut("ITEMS") {
        let items = items.iter_mut().filter_map(Value::as_object_mut);
        items.for_each(|item| rename(path, item));
    }
    (mine.body, other.body, original.changes)
}

/// The entry by which a phone knows this TV from an original one. That one does not have it.
pub const OWN: &str = "software";

fn leave_out_own(body: &mut Value) {
    if let Some(items) = body.get_mut("ITEMS").and_then(Value::as_array_mut) {
        items.retain(|item| item["CNAME"] != OWN);
        items.iter_mut().for_each(leave_out_own);
    }
}

/// Every entry of a listing with its path, each without the entries below it.
fn flat(folder: &str, listing: &Value, found: &mut BTreeMap<String, Value>) {
    for item in listing["ITEMS"].as_array().into_iter().flatten() {
        let path = format!("{folder}{}", item["CNAME"].as_str().unwrap());
        flat(&format!("{path}/"), item, found);
        let mut item = item.clone();
        item.as_object_mut().unwrap().remove("ITEMS");
        found.insert(path, item);
    }
}

/// The places whose entries are not the same as those of the original.
pub fn differences(lab: &mut Lab) -> Vec<String> {
    let mut different = Vec::new();
    for tree in ["static", "dynamic"] {
        let uri = format!("/menu_native/{tree}/tv_settings?FLAT=FALSE");
        let (mine, other, _) = both(lab, "GET", &uri, "");
        let (mut one, mut two) = (BTreeMap::new(), BTreeMap::new());
        flat("", &mine, &mut one);
        flat("", &other, &mut two);
        assert!(one.keys().eq(two.keys()), "{tree}");
        let entries = one.into_iter().filter(|(place, item)| two[place] != *item);
        different.extend(entries.map(|(place, _)| place));
    }
    different
}
