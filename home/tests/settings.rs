// SPDX-License-Identifier: GPL-2.0-or-later
//! What a paired phone sees and can change, on a TV that exists only here.
#[path = "../synthetic.rs"]
mod synthetic;

use lumo_home::settings::answer;
use lumo_home::status::Refusal;
use lumo_home::tv::Reading;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use synthetic::{INPUTS, Synthetic};

const LIVE: &str = "/menu_native/dynamic/tv_settings";
const FIXED: &str = "/menu_native/static/tv_settings";
const DISPLAY: &str = "system/displayInfo";

fn get(tv: &mut Synthetic, path: &str) -> Value {
    let reply = answer(tv, "GET", path, b"").unwrap();
    assert_eq!(reply.code, 200);
    reply.body
}

/// One live entry, asked for on its own.
fn item(tv: &mut Synthetic, place: &str) -> Value {
    get(tv, &format!("{LIVE}/{place}"))["ITEMS"][0].clone()
}

fn put(tv: &mut Synthetic, place: &str, body: Value) -> Value {
    let path = format!("{LIVE}/{place}");
    let reply = answer(tv, "PUT", &path, body.to_string().as_bytes()).unwrap();
    assert_eq!((reply.code, &reply.body["URI"]), (200, &path.into()));
    reply.body
}

/// A change based on a fresh reading, as Lumo Remote sends it.
fn change(tv: &mut Synthetic, place: &str, request: &str, value: Value) -> Value {
    let hash = item(tv, place)["HASHVAL"].clone();
    put(
        tv,
        place,
        json!({"REQUEST": request, "HASHVAL": hash, "VALUE": value}),
    )
}

fn result(reply: &Value) -> &str {
    reply["STATUS"]["RESULT"].as_str().unwrap()
}

/// Every entry of a nested listing with its path.
fn walk(folder: &str, listing: &Value, found: &mut Vec<(String, Value)>) {
    for item in listing["ITEMS"].as_array().into_iter().flatten() {
        let path = format!("{folder}{}", item["CNAME"].as_str().unwrap());
        walk(&format!("{path}/"), item, found);
        found.push((path, item.clone()));
    }
}

fn everything(tv: &mut Synthetic, tree: &str) -> Vec<(String, Value)> {
    let mut found = Vec::new();
    walk("", &get(tv, &format!("{tree}?FLAT=FALSE")), &mut found);
    found
}

#[test]
fn every_entry_of_the_fixed_listing_is_complete() {
    let mut tv = Synthetic::new();
    let entries = everything(&mut tv, FIXED);
    let paths: BTreeSet<_> = entries.iter().map(|(path, _)| path).collect();
    assert_eq!((entries.len(), paths.len()), (333, 333));
    for (path, item) in &entries {
        assert!(!item["NAME"].as_str().unwrap().is_empty(), "{path}");
        assert_eq!(
            item.get("VALUE").is_some(),
            path.ends_with("/delete_paired_device"),
            "{path}"
        );
        assert!(item.get("HASHVAL").is_none(), "{path}");
        let numbers = item.get("MINIMUM").is_some();
        assert_eq!(
            numbers,
            item["MINIMUM"].as_i64() < item["MAXIMUM"].as_i64(),
            "{path}"
        );
        let words = item["ELEMENTS"].as_array().map(Vec::len);
        assert_eq!(
            item["TYPE"] == "T_LIST_V1",
            words.is_some_and(|n| n > 1),
            "{path}"
        );
    }
    assert!(tv.writes.is_empty());
}

#[test]
fn a_folder_lists_the_same_values_as_the_whole_and_as_each_entry() {
    let mut tv = Synthetic::new();
    let fixed = everything(&mut tv, FIXED);
    let live = everything(&mut tv, LIVE);
    let paths =
        |list: &[(String, Value)]| -> Vec<_> { list.iter().map(|(p, _)| p.clone()).collect() };
    assert_eq!(paths(&fixed), paths(&live));
    for (path, item) in live {
        if item.get("ITEMS").is_none() && !item["TYPE"].as_str().unwrap().contains("MENU") {
            assert!(
                item.get("VALUE").is_some() && item["HASHVAL"].is_u64(),
                "{path}"
            );
            assert_eq!(self::item(&mut tv, &path), item);
        }
    }
    let folder = get(&mut tv, &format!("{LIVE}/audio"));
    assert_eq!(folder["CNAME"], "audio");
    assert_eq!(folder["GROUP"], "G_AUDIO");
    assert_eq!(folder["HASHLIST"].as_array().unwrap().len(), 2);
    assert_eq!(
        folder["PARAMETERS"],
        json!({"FLAT": "TRUE", "HELPTEXT": "FALSE", "HASHONLY": "FALSE"})
    );
    // Without FLAT=FALSE a listing names its folders, but not their entries.
    let equalizer = folder["ITEMS"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["CNAME"] == "equalizer")
        .unwrap();
    assert!(equalizer.get("ITEMS").is_none());
}

#[test]
fn numbers_and_names_are_those_of_the_smartcast_interface() {
    let mut tv = Synthetic::new();
    tv.set("tv_settings/audio/volume", 80.into());
    assert_eq!(
        item(&mut tv, "audio/volume"),
        json!({"CNAME": "volume", "NAME": "Volume", "TYPE": "T_VALUE_V1", "VALUE": 80, "HASHVAL": 745_319_334, "ENABLED": "FALSE"})
    );
    assert_eq!(
        item(&mut tv, "audio/surround_sound"),
        json!({"CNAME": "surround_sound", "NAME": "Surround Sound", "TYPE": "T_LIST_V1", "VALUE": "Off", "INDEX": 0, "HASHVAL": 783_900_800})
    );
    // An action counts by its type, not by the type of the value that it needs.
    let phone = json!([{"DEVICE ID": "phone", "DEVICE NAME": "Phone"}]);
    tv.set("tv_settings/system/mobile_devices/paired_devices", phone);
    assert_eq!(
        item(&mut tv, "system/mobile_devices/delete_paired_device"),
        json!({"CNAME": "delete_paired_device", "NAME": "Delete Paired Device", "TYPE": "T_ACTION_V1", "VALUE": "T_STRING_V1", "HASHVAL": 1_308_068_680, "HIDDEN": "TRUE"})
    );
    // The TV names the choices of this list as well, although it is a fixed one.
    let clock = "system/local_time_settings/daylight_savings_time";
    let words = ["Auto", "On", "Off"];
    let reading = Reading {
        value: "Auto".into(),
        choices: words.map(str::to_owned).to_vec(),
    };
    tv.values
        .insert(format!("tv_settings/{clock}"), Ok(reading));
    let item = item(&mut tv, clock);
    let expected = if item.get("ENABLED").is_some() {
        3_340_929_028_u32
    } else {
        457_207_977
    };
    assert_eq!(item["HASHVAL"], expected);
    let fixed = get(&mut tv, &format!("{FIXED}/audio/balance"));
    assert_eq!(
        fixed["ITEMS"],
        json!([{"CNAME": "balance", "NAME": "Balance", "TYPE": "T_VALUE_ABS_V1", "GROUP": "G_AUDIO", "MINIMUM": -50, "MAXIMUM": 50, "INCREMENT": 1, "CENTER": 0, "DECMARKER": "Left", "INCMARKER": "Right"}])
    );
    let port = get(&mut tv, &format!("{FIXED}/devices/hdmi1/name_input"));
    assert_eq!(port["ITEMS"][0]["SURI"], "/state/devices/name_input/hdmi1");
}

#[test]
fn a_pin_stays_with_the_tv() {
    let mut tv = Synthetic::new();
    let place = "system/reset_and_admin/system_pin";
    tv.set(&format!("tv_settings/{place}"), "for nobody".into());
    let shown = item(&mut tv, place);
    assert_eq!(
        (&shown["VALUE"], &shown["HASHVAL"]),
        (&json!(""), &json!(4_131_520_375_u32))
    );
    for listing in ["?FLAT=FALSE", "/system/reset_and_admin"] {
        let listing = get(&mut tv, &format!("{LIVE}{listing}"));
        assert!(!listing.to_string().contains("for nobody"));
    }
}

#[test]
fn options_change_the_form_of_a_listing_only() {
    let mut tv = Synthetic::new();
    let hashes = get(&mut tv, &format!("{LIVE}/audio?HASHONLY=TRUE"));
    for item in hashes["ITEMS"].as_array().unwrap() {
        assert!(item.get("VALUE").is_none() && item["HASHVAL"].is_u64());
    }
    let fixed = get(&mut tv, &format!("{FIXED}?HASHONLY=TRUE"));
    assert!(fixed.get("ITEMS").is_none() && fixed["HASHVAL"].is_u64());
    let help = get(&mut tv, &format!("{FIXED}/audio?HELPTEXT=TRUE&other=1"));
    assert_eq!(help["ITEMS"][0]["HELPTEXT"], "");
    let wrong = get(&mut tv, &format!("{LIVE}/audio?FLAT=MAYBE"));
    assert_eq!(result(&wrong), "INVALID_PARAMETER");
    for path in [
        &format!("{LIVE}/nothing"),
        &format!("{LIVE}/audio/volume/x"),
        &format!("{LIVE}/audio/"),
        "/menu_native/other/tv_settings",
    ] {
        assert_eq!(result(&get(&mut tv, path)), "URI_NOT_FOUND");
    }
    assert_eq!(result(&get(&mut tv, &format!("{LIVE}/"))), "SUCCESS");
    assert_eq!(
        answer(&mut tv, "GET", "/state/device/power_mode", b""),
        None
    );
}

#[test]
fn each_change_reaches_the_tv_and_returns_the_new_number() {
    let mut tv = Synthetic::new();
    let reply = change(&mut tv, "picture/brightness", "MODIFY", 44.into());
    assert_eq!(result(&reply), "SUCCESS");
    assert_eq!(
        reply["ITEMS"],
        json!([{"NAME": "Brightness", "HASHVAL": item(&mut tv, "picture/brightness")["HASHVAL"]}])
    );
    assert_eq!(reply["PARAMETERS"]["VALUE"], 44);
    let path = "tv_settings/picture/brightness".to_owned();
    assert_eq!(tv.writes, [(path, "T_VALUE_V1".to_owned(), 44.into())]);

    // What the TV shows can be out of date. After an app has opened it still names the
    // old input, and a phone that wants to go back there asks for the same name.
    let input = "devices/current_input";
    tv.set(&format!("tv_settings/{input}"), "HDMI-1".into());
    let reply = change(&mut tv, input, "MODIFY", "HDMI-1".into());
    assert_eq!(result(&reply), "SUCCESS");
    let back = tv.writes.pop().unwrap();
    assert_eq!(back.0, "tv_settings/devices/current_input");
    assert_eq!(back.2, "HDMI-1");

    // A position works for lists, in any language.
    let hash = item(&mut tv, "audio/surround_sound")["HASHVAL"].clone();
    let body = json!({"REQUEST": "MODIFY", "HASHVAL": hash, "INDEX": 1});
    let reply = put(&mut tv, "audio/surround_sound", body);
    assert_eq!(result(&reply), "SUCCESS");
    assert_eq!(
        reply["PARAMETERS"],
        json!({"REQUEST": "MODIFY", "HASHVAL": hash, "VALUE": "On"})
    );
    assert_eq!(item(&mut tv, "audio/surround_sound")["VALUE"], "On");

    // The TV adds a star to a changed picture mode. Clients leave it out.
    let modes = Reading {
        value: "Vivid".into(),
        choices: ["Standard*", "Vivid"].map(str::to_owned).to_vec(),
    };
    let path = "tv_settings/picture/picture_mode";
    tv.values.insert(path.to_owned(), Ok(modes));
    let reply = change(&mut tv, "picture/picture_mode", "MODIFY", "Standard".into());
    assert_eq!(result(&reply), "SUCCESS");
    assert_eq!(tv.writes.last().unwrap().2, "Standard");

    // The TV's own library cannot do this safely, so the TV never hears of it.
    let before = tv.writes.len();
    let reply = change(&mut tv, "audio/balance", "RESET", 3.into());
    assert_eq!(result(&reply), "NOT_SUPPORTED");
    assert_eq!(tv.writes.len(), before);
}

#[test]
fn a_number_is_only_good_for_the_reading_it_came_with() {
    let mut tv = Synthetic::new();
    let hash = item(&mut tv, "picture/brightness")["HASHVAL"].clone();
    tv.set("tv_settings/picture/brightness", 7.into());
    let body = json!({"REQUEST": "MODIFY", "HASHVAL": hash, "VALUE": 8});
    assert_eq!(
        result(&put(&mut tv, "picture/brightness", body)),
        "HASHVAL_ERROR"
    );
    // An entry that has become unusable has a new number as well.
    let hash = item(&mut tv, "picture/backlight")["HASHVAL"].clone();
    tv.set("tv_settings/picture/auto_brightness_control", "High".into());
    let body = json!({"REQUEST": "MODIFY", "HASHVAL": hash, "VALUE": 8});
    assert_eq!(
        result(&put(&mut tv, "picture/backlight", body)),
        "HASHVAL_ERROR"
    );
    assert!(tv.writes.is_empty());
}

#[test]
fn a_phone_can_set_up_the_network() {
    let mut tv = Synthetic::new();
    let addresses = |mode, address| {
        json!({"DHCP_MODE": mode, "IP_ADDRESS": address, "SUBNET_MASK": "255.255.255.0",
               "DEFAULT_GATEWAY": "192.0.2.1", "PREF_DNS": "192.0.2.1", "ALT_DNS": "0.0.0.0"})
    };
    for (place, value, expected) in [
        ("current_access_point", json!([{"NAME": "Home"}]), "SUCCESS"),
        ("current_access_point", json!([]), "INVALID_PARAMETER"),
        (
            "current_access_point",
            json!([{"BSSID": "x"}]),
            "INVALID_PARAMETER",
        ),
        (
            "current_access_point",
            json!([{"NAME": "a"}, {"NAME": "b"}]),
            "INVALID_PARAMETER",
        ),
        ("current_access_point", json!("Home"), "TYPE_ERROR"),
        ("set_wifi_password", json!("a password"), "SUCCESS"),
        ("manual_setup", addresses("Off", "192.0.2.20"), "SUCCESS"),
        (
            "manual_setup",
            addresses("Off", "192.0.2"),
            "INVALID_PARAMETER",
        ),
        (
            "manual_setup",
            addresses("Maybe", "192.0.2.20"),
            "INVALID_PARAMETER",
        ),
        (
            "manual_setup",
            json!({"DHCP_MODE": "On", "OTHER": ""}),
            "INVALID_PARAMETER",
        ),
        (
            "manual_setup_info/ip_address",
            json!("192.0.2.21"),
            "READ_ONLY_ERROR",
        ),
        ("manual_setup_info/ip_address", json!(7), "READ_ONLY_ERROR"),
        ("manual_setup_info/dhcp", json!("On"), "READ_ONLY_ERROR"),
        ("hidden_network_info/name", json!("Home"), "READ_ONLY_ERROR"),
        (
            "hidden_network_info/password",
            json!("a password"),
            "READ_ONLY_ERROR",
        ),
    ] {
        tv.writes.clear();
        let reply = change(
            &mut tv,
            &format!("network/{place}"),
            "MODIFY",
            value.clone(),
        );
        assert_eq!(result(&reply), expected, "{place} {value}");
        let sent = tv.writes.first().map(|(_, _, value)| value);
        assert_eq!(sent, (expected == "SUCCESS").then_some(&value));
    }
}

#[test]
fn refused_changes_never_reach_the_tv() {
    let mut tv = Synthetic::new();
    let long = "x".repeat(129);
    for (place, request, value, expected) in [
        (
            "picture/brightness",
            "MODIFY",
            json!(101),
            "VALUE_OUT_OF_RANGE",
        ),
        ("picture/tint", "MODIFY", json!(-33), "VALUE_OUT_OF_RANGE"),
        ("picture/brightness", "MODIFY", json!("20"), "TYPE_ERROR"),
        ("picture/brightness", "MODIFY", json!(20.5), "TYPE_ERROR"),
        (
            "picture/brightness",
            "MODIFY",
            Value::Null,
            "INVALID_PARAMETER",
        ),
        (
            "picture/brightness",
            "ACTION",
            json!(20),
            "INVALID_PARAMETER",
        ),
        (
            "picture/brightness",
            "OTHER",
            json!(20),
            "INVALID_PARAMETER",
        ),
        (
            "audio/surround_sound",
            "MODIFY",
            json!("Maybe"),
            "INVALID_PARAMETER",
        ),
        (
            "audio/surround_sound",
            "MODIFY",
            json!(1),
            "INVALID_PARAMETER",
        ),
        (
            "picture/picture_mode",
            "MODIFY",
            json!("Unknown"),
            "INVALID_PARAMETER",
        ),
        (
            "system/cast_name",
            "MODIFY",
            json!(long),
            "INVALID_PARAMETER",
        ),
        (
            "system/cast_name",
            "MODIFY",
            json!("two\nlines"),
            "INVALID_PARAMETER",
        ),
        (
            "devices/hdmi2/name_input",
            "MODIFY",
            json!("Desk"),
            "TYPE_ERROR",
        ),
        (
            "system/system_information/tv_information/version",
            "MODIFY",
            json!("1"),
            "READ_ONLY_ERROR",
        ),
        (
            "system/mobile_devices/paired_devices",
            "MODIFY",
            json!([]),
            "READ_ONLY_ERROR",
        ),
        (
            "system/reset_and_admin/system_pin",
            "MODIFY",
            json!("0000"),
            "NOT_SUPPORTED",
        ),
        (
            "picture/picture_mode_edit/lock_unlock_picture_mode",
            "MODIFY",
            json!("On"),
            "REQUIRES_NEW_SYSTEM_PIN",
        ),
    ] {
        let reply = change(&mut tv, place, request, value);
        assert_eq!(result(&reply), expected, "{place} {request}");
    }
    let hash = item(&mut tv, "picture/brightness")["HASHVAL"].clone();
    for body in [
        json!({"REQUEST": "MODIFY", "VALUE": 20}),
        json!({"REQUEST": "MODIFY", "HASHVAL": hash}),
        json!({"HASHVAL": hash, "VALUE": 20}),
        json!([]),
    ] {
        assert_eq!(
            result(&put(&mut tv, "picture/brightness", body)),
            "INVALID_PARAMETER"
        );
    }
    let text = json!({"REQUEST": "MODIFY", "HASHVAL": hash.to_string(), "VALUE": 20});
    assert_eq!(
        result(&put(&mut tv, "picture/brightness", text)),
        "HASHVAL_ERROR"
    );
    let position = json!({"REQUEST": "MODIFY", "HASHVAL": hash, "INDEX": 1});
    assert_eq!(
        result(&put(&mut tv, "picture/brightness", position)),
        "NOT_SUPPORTED"
    );
    let folder = json!({"REQUEST": "MODIFY", "HASHVAL": 1, "VALUE": 1});
    assert_eq!(result(&put(&mut tv, "audio", folder)), "TYPE_ERROR");

    let reply = answer(&mut tv, "PUT", &format!("{LIVE}/audio/volume"), b"nothing").unwrap();
    assert_eq!(
        (reply.code, result(&reply.body)),
        (400, "INVALID_PARAMETER")
    );
    let reply = answer(&mut tv, "PUT", &format!("{FIXED}/audio/volume"), b"{}").unwrap();
    assert_eq!(result(&reply.body), "URI_NOT_FOUND");
    let reply = answer(&mut tv, "DELETE", &format!("{LIVE}/audio/volume"), b"").unwrap();
    assert_eq!(result(&reply.body), "NOT_SUPPORTED");
    assert!(tv.writes.is_empty());
}

#[test]
fn a_failed_reading_marks_its_own_entry_and_nothing_else() {
    let mut tv = Synthetic::new();
    let path = "tv_settings/audio/lip_sync";
    tv.values
        .insert(path.to_owned(), Err(Refusal::from_code(1)));
    let folder = get(&mut tv, &format!("{LIVE}/audio"));
    assert_eq!(result(&folder), "SUCCESS");
    for item in folder["ITEMS"].as_array().unwrap() {
        let failed = item["CNAME"] == "lip_sync";
        assert_eq!(item.get("STATUS").is_some(), failed);
        assert_eq!(
            item.get("VALUE").is_none(),
            failed || item["TYPE"] == "T_MENU_V1"
        );
    }
    let reply = change(&mut tv, "audio/lip_sync", "MODIFY", 1.into());
    assert_eq!(result(&reply), "BLOCKED");
    assert!(tv.writes.is_empty());
}

#[test]
fn the_tv_reports_a_value_or_a_status() {
    let reading = |value: Value| Reading::parse(&value);
    assert_eq!(
        reading(json!({"SUCCESS": 0, "VALUE": 5})),
        Ok(json!(5).into())
    );
    let choices = json!({"SUCCESS": 0, "VALUE": "a", "ELEMENTS": ["a", "b"]});
    assert_eq!(reading(choices).unwrap().choices, ["a", "b"]);
    assert_eq!(reading(json!({"SUCCESS": 1})), Err(Refusal::from_code(1)));
    let network = reading(json!({"SUCCESS": 2004})).unwrap_err().words();
    assert_eq!(network["RESULT"], "NET_WIFI_NEEDS_VALID_SSID");
    assert_eq!(reading(json!({"SUCCESS": 12345})), Err(Refusal::FAILURE));
    assert_eq!(reading(json!({"SUCCESS": 0})), Err(Refusal::FAILURE));
}

/// The numbers and words are those of the original interface.
#[test]
fn names_and_choices_are_in_the_language_that_the_tv_shows() {
    let mut tv = Synthetic::new();
    let english = everything(&mut tv, FIXED);
    let number = get(&mut tv, FIXED)["HASHVAL"].clone();
    tv.set(DISPLAY, json!({"CONTENT_FORMAT": 2}));
    for (language, own, root, mode, words) in [
        (
            "Español",
            332_604_811_u32,
            "Preferencias de Pantalla",
            "Modo de Imagen HDR10",
            ["Apagado", "Activado"],
        ),
        (
            "Français",
            1_314_072_181,
            "Paramètres L'écran",
            "Mode Image HDR10",
            ["Arrêté", "Activé"],
        ),
    ] {
        tv.set("tv_settings/system/menu_language", language.into());
        assert_eq!(item(&mut tv, "system/menu_language")["HASHVAL"], own);
        assert_eq!(get(&mut tv, LIVE)["NAME"], root);
        assert_eq!(item(&mut tv, "picture/picture_mode")["NAME"], mode);
        assert_ne!(get(&mut tv, FIXED)["HASHVAL"], number);
        for ((path, item), (_, before)) in everything(&mut tv, FIXED).iter().zip(&english) {
            let count = |item: &Value| item["ELEMENTS"].as_array().map(Vec::len);
            assert_eq!(count(item), count(before), "{path}");
            let name = item["NAME"].as_str().unwrap();
            assert_eq!(name, name.trim(), "{path}");
        }
        let choice = "audio/surround_sound";
        let found = get(&mut tv, &format!("{FIXED}/{choice}"));
        assert_eq!(found["ITEMS"][0]["ELEMENTS"], json!(words));
        tv.set(&format!("tv_settings/{choice}"), words[0].into());
        let reply = change(&mut tv, choice, "MODIFY", words[1].into());
        assert_eq!(result(&reply), "SUCCESS");
        assert_eq!(item(&mut tv, choice)["INDEX"], 1);
    }
}

#[test]
fn an_input_can_be_renamed_and_hidden() {
    let mut tv = Synthetic::new();
    let name = json!({"NAME": "Desk", "METADATA": ""});
    assert_eq!(
        result(&change(
            &mut tv,
            "devices/hdmi2/name_input",
            "MODIFY",
            name.clone()
        )),
        "SUCCESS"
    );
    assert_eq!(
        tv.writes.pop().unwrap(),
        (
            "tv_settings/devices/hdmi2/name_input".into(),
            "T_DEVICE_V1".into(),
            name
        )
    );

    assert_eq!(
        item(&mut tv, "devices/hdmi2/hide_input")["VALUE"],
        "Visible"
    );
    assert_eq!(
        result(&change(
            &mut tv,
            "devices/hdmi2/hide_input",
            "MODIFY",
            "Hidden".into()
        )),
        "SUCCESS"
    );
    let shown = json!({"CNAME": "hdmi2", "PROPERTY": "VISIBLE", "TYPE": 2, "VALUE": false});
    assert_eq!(
        tv.writes,
        [(
            "system/input/visible".into(),
            "T_INPUT_PROPERTY_V1".into(),
            shown
        )]
    );
    assert_eq!(item(&mut tv, "devices/hdmi2/hide_input")["VALUE"], "Hidden");
    assert_eq!(
        item(&mut tv, "devices/hdmi1/hide_input")["VALUE"],
        "Visible"
    );
    assert_eq!(
        item(&mut tv, "devices/current_inputs")["VALUE"],
        tv.values[INPUTS].as_ref().unwrap().value
    );
}

#[test]
fn a_locked_picture_mode_needs_the_pin() {
    let mut tv = Synthetic::new();
    let edit = "picture/picture_mode_edit/";
    let save = change(
        &mut tv,
        &format!("{edit}save_picture_mode"),
        "ACTION",
        "Mine".into(),
    );
    assert_eq!(result(&save), "SUCCESS");
    assert_eq!(item(&mut tv, "picture/picture_mode")["VALUE"], "Mine");
    tv.set("pin/is_pin_default", 0.into());
    tv.set("pin/is_pin_confirmed", 0.into());
    let lock = format!("{edit}lock_unlock_picture_mode");
    assert_eq!(
        result(&change(&mut tv, &lock, "MODIFY", "On".into())),
        "SUCCESS"
    );
    for (place, value, expected) in [
        ("picture/brightness", json!(1), "REQUIRES_SYSTEM_PIN"),
        (
            "picture/picture_mode_edit/lock_unlock_picture_mode",
            json!("Off"),
            "REQUIRES_SYSTEM_PIN",
        ),
        (
            "system/reset_and_admin/factory_reset",
            json!("T_ACTION_V1"),
            "REQUIRES_SYSTEM_PIN",
        ),
        ("audio/lip_sync", json!(1), "SUCCESS"),
        ("picture/picture_mode", json!("Vivid"), "SUCCESS"),
        ("picture/brightness", json!(1), "SUCCESS"),
    ] {
        assert_eq!(
            result(&change(&mut tv, place, "MODIFY", value)),
            expected,
            "{place}"
        );
    }
}

/// Whether an entry can be used and whether it is hidden, from its folder.
fn state(tv: &mut Synthetic, entry: &str) -> (bool, bool) {
    let (folder, name) = entry.rsplit_once('/').unwrap_or(("", entry));
    let listing = get(tv, format!("{LIVE}/{folder}").trim_end_matches('/'));
    let mut items = listing["ITEMS"].as_array().unwrap().iter();
    let item = items.find(|item| item["CNAME"] == name).unwrap();
    (item["ENABLED"] != "FALSE", item["HIDDEN"] == "TRUE")
}

/// Each row changes one value, and that alone changes the state of the entry.
#[test]
#[rustfmt::skip]
fn entries_follow_what_the_tv_is_doing() {
    const USABLE: (bool, bool) = (true, false);
    const DISABLED: (bool, bool) = (false, false);
    const HIDDEN: (bool, bool) = (false, true);
    const DEMO: &str = "tv_settings/system/reset_and_admin/store_demo";
    const GAME: &str = "tv_settings/picture/more_picture/game_low_latency";
    const MODE: &str = "tv_settings/picture/picture_mode";
    const TINT: &str = "tv_settings/picture/more_picture/color_temperature";
    const PLAY: &str = "tv_settings/system/system_information/tv_information/airplay_version";
    let listed = |tv: &Synthetic| tv.values[INPUTS].clone().unwrap().value;
    let input = |id: &str| {
        let mut tv = Synthetic::new();
        tv.select(id);
        listed(&tv)
    };
    let mut hidden = input("hdmi1");
    hidden[0]["VISIBLE"] = false.into();
    for (path, value, entry, expected) in [
        ("tv_settings/picture/auto_brightness_control", json!("Low"), "picture/backlight", DISABLED),
        ("tv_settings/picture/more_picture/clear_action", json!("On"), "picture/auto_brightness_control", DISABLED),
        (DISPLAY, json!({"CONTENT_FORMAT": 1}), "picture/auto_brightness_control", DISABLED),
        (DISPLAY, json!({"CHROMA_SUBSAMPLING": 2}), "picture/auto_brightness_control", DISABLED),
        (DEMO, json!("Enabled"), "picture/auto_brightness_control", DISABLED),
        (DISPLAY, json!({"IS_DVISIGNAL": true}), "picture/sharpness", HIDDEN),
        (DISPLAY, json!({"CHROMA_SUBSAMPLING": 2}), "picture/sharpness", HIDDEN),
        (DISPLAY, json!({"HAS_PC_TIMING": true}), "picture/more_picture/black_detail", HIDDEN),
        (GAME, json!("On"), "picture/more_picture/reduce_judder", HIDDEN),
        (GAME, json!("On"), "picture/more_picture/reduce_motion_blur", HIDDEN),
        (GAME, json!("On"), "picture/more_picture/reduce_signal_noise", HIDDEN),
        (GAME, json!("On"), "picture/more_picture/film_mode", HIDDEN),
        ("tv_settings/picture/more_picture/reduce_judder", json!(3), "picture/more_picture/film_mode", HIDDEN),
        (DISPLAY, json!({"CONTENT_FREQ": 120}), "picture/more_picture/film_mode", HIDDEN),
        (DISPLAY, json!({"CHROMA_SUBSAMPLING": 2}), "picture/more_picture/reduce_block_noise", HIDDEN),
        (DISPLAY, json!({"CHROMA_SUBSAMPLING": 2}), "picture/more_picture/game_low_latency", HIDDEN),
        (DISPLAY, json!({"CONTENT_FORMAT": 2}), "picture/more_picture/color_space", DISABLED),
        (INPUTS, input("cast"), "picture/more_picture/color_space", DISABLED),
        (INPUTS, input("cast"), "picture/color_calibration/calibration_tests", DISABLED),
        (DISPLAY, json!({"HAS_PC_TIMING": true}), "picture/color_calibration/color_tuner", HIDDEN),
        (TINT, json!("Cool*"), "picture/color_calibration/reset_color_tuner", USABLE),
        (MODE, json!("Standard*"), "picture/picture_mode_edit/reset_picture_mode", USABLE),
        (MODE, json!("Mine"), "picture/picture_mode_edit/save_picture_mode", DISABLED),
        (MODE, json!("Mine"), "picture/picture_mode_edit/delete_picture_mode", USABLE),
        (MODE, json!("Mine"), "picture/picture_mode_edit/lock_unlock_picture_mode", USABLE),
        ("tv_settings/audio/surround_sound", json!("On"), "audio/equalizer", DISABLED),
        ("tv_settings/audio/equalizer/audio_mode", json!("Mine"), "audio/delete_audio_mode", USABLE),
        ("system/audioInfo", json!({"IS_TRANSCODE_ENABLE": false}), "audio/digital_audio_out", DISABLED),
        ("tv_settings/network/connection_type", json!("Wi-Fi"), "network/current_ssid_name", (true, true)),
        (INPUTS, input("cast"), "closed_captions", USABLE),
        (INPUTS, input("hdmi2"), "devices/hdmi1/picture_size", HIDDEN),
        (INPUTS, input("hdmi2"), "devices/hdmi2/picture_size", USABLE),
        (INPUTS, hidden, "devices/hdmi1/picture_size", HIDDEN),
        (INPUTS, input("hdmi2"), "devices/hdmi1/hdmi_color", HIDDEN),
        (DISPLAY, json!({"HAS_SIGNAL": true, "IS_SOURCE_UHD": true}), "devices/hdmi1/picture_position", HIDDEN),
        ("tv_settings/system/local_time_settings/automatic_time", json!("Disabled"), "system/local_time_settings/timezone", USABLE),
        ("tv_settings/cast/tos_accepted", json!("TRUE"), "system/reset_and_admin/smart_interactivity", USABLE),
        ("tv_settings/system/mobile_devices/paired_devices", json!([{}]), "system/mobile_devices/delete_paired_device", (true, true)),
        (DEMO, json!("Enabled"), "timers/auto_power_off_timer", DISABLED),
        (PLAY, json!("1.2"), "system/system_information/tv_information/airplay_version", USABLE),
    ] {
        let mut tv = Synthetic::new();
        assert_ne!(state(&mut tv, entry), expected, "{entry} before");
        tv.set(path, value.clone());
        assert_eq!(state(&mut tv, entry), expected, "{path} {value} {entry}");
    }
}

#[test]
fn the_picture_mode_is_named_after_the_video() {
    let mut tv = Synthetic::new();
    assert_eq!(
        item(&mut tv, "picture/picture_mode")["NAME"],
        "Picture Mode"
    );
    for (format, name) in [(1, "Dolby Vision"), (2, "HDR10"), (3, "HLG"), (4, "HDR10+")] {
        tv.set(DISPLAY, json!({"CONTENT_FORMAT": format}));
        assert_eq!(
            item(&mut tv, "picture/picture_mode")["NAME"],
            format!("Picture Mode {name}")
        );
    }
}
