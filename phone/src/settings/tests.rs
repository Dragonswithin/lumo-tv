// SPDX-License-Identifier: GPL-2.0-or-later
//! Compares every answer about the settings with that of the `original`, in many states of
//! the TV, and tests what only this TV says: its picture, which phones it knows, and the
//! number of each entry (`HASHVAL`). A phone names the number on which its change is based,
//! so that has to stay as long as nothing is different.
use super::original::{OWN, both, differences};
use super::*;
use crate::api::tests::Lab;
use lumo_base::format::Format;
use lumo_base::input::Input;
use lumo_base::settings::Settings;
use lumo_base::settings::cast::GOOGLE_TERMS;
use lumo_base::signal::Hdr;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const LIVE: &str = "/menu_native/dynamic/tv_settings";
const FILM: &str = "picture/more_picture/film_mode";
const BACKLIGHT: &str = "picture/backlight";
const FULL_COLOR: &str = "devices/hdmi1/hdmi_color";
const ZONE: &str = "system/local_time_settings/timezone";

#[test]
fn a_new_tv_has_the_entries_of_the_original() {
    let mut lab = Lab::new("settings-new");
    assert_eq!(differences(&mut lab), [""; 0]);
    for rate in [24, 60, 120] {
        lab.show((1920, 1080), false, rate);
        assert_eq!(differences(&mut lab), [""; 0], "{rate}");
    }
}

#[test]
fn every_state_has_the_entries_of_the_original() {
    // What is not the same has a reason. Each line changes the TV of the line before it.
    let none: &[&str] = &[];
    let hue = "picture/color_calibration/color_tuner/color_tuner_table/hue/red";
    let steps: [(&str, Value, &[&str]); 26] = [
        ("picture/auto_brightness_control", "Off".into(), none),
        (BACKLIGHT, 71.into(), none),
        ("picture/auto_brightness_control", "High".into(), none),
        // The original has only one of these two at a time.
        (
            "picture/more_picture/clear_action",
            "On".into(),
            &["picture/auto_brightness_control"],
        ),
        ("picture/more_picture/clear_action", "Off".into(), none),
        ("picture/tint", (-12).into(), none),
        (
            "picture/more_picture/color_temperature",
            "Computer".into(),
            none,
        ),
        // The original knows from a star behind the word for the white that there is
        // something to reset. The words of the base have none, so it looks at the tuner.
        (
            hue,
            5.into(),
            &["picture/color_calibration/reset_color_tuner"],
        ),
        (hue, 0.into(), none),
        // The original hides Film Mode as soon as it calculates pictures of its own.
        ("picture/more_picture/reduce_judder", 3.into(), &[FILM]),
        ("picture/more_picture/reduce_judder", 0.into(), none),
        // It also hides it together with the four that need more time.
        ("picture/picture_mode", "Game".into(), &[FILM]),
        ("picture/more_picture/game_low_latency", "Off".into(), none),
        ("devices/hdmi4/name_input", "Player".into(), none),
        ("devices/hdmi2/hide_input", "Hidden".into(), none),
        ("audio/mute", "On".into(), none),
        // The original has either this or the equalizer, and the base has both.
        ("audio/surround_sound", "On".into(), &["audio/equalizer"]),
        ("audio/equalizer/100_hz", 5.into(), &["audio/equalizer"]),
        ("audio/surround_sound", "Off".into(), none),
        ("audio/tv_speakers", "Off".into(), none),
        ("audio/analog_audio_out", "Variable".into(), none),
        ("audio/tv_speakers", "On".into(), none),
        ("timers/sleep_timer", "90 minutes".into(), none),
        ("system/cast_name", "Küche".into(), none),
        // The original can only set the color of the input that is on the screen.
        (CURRENT_INPUT, "HDMI-4".into(), &[FULL_COLOR]),
        // The picture of this one always fills the screen.
        // HDMI-5 begins with low latency, so the original hides Film Mode here, too.
        (
            CURRENT_INPUT,
            "HDMI-5".into(),
            &[FULL_COLOR, FILM, "system/aspect_ratio"],
        ),
    ];
    let mut lab = Lab::new("settings-states");
    lab.show((1920, 1080), false, 60);
    for (path, value, different) in steps {
        lab.set(path, value.clone());
        assert_eq!(differences(&mut lab), *different, "{path} {value}");
    }
}

#[test]
fn the_network_has_the_entries_of_the_original() {
    let mut lab = Lab::new("settings-network");
    lab.net.borrow_mut().join("Home", -50);
    assert_eq!(differences(&mut lab), [""; 0]);
    // With a cable, the name of the radio network is out of use.
    lab.net.borrow_mut().state["used"] = "cable".into();
    assert_eq!(differences(&mut lab), [""; 0]);
    let name = lab.get(&format!("{LIVE}/network/current_ssid_name"))["ITEMS"][0].clone();
    assert_eq!(
        (&name["VALUE"], &name["ENABLED"]),
        (&"Home".into(), &"FALSE".into())
    );
}

/// Every entry and folder that the TV has.
fn everything(lab: &mut Lab) -> Vec<&'static Entry> {
    let root = Place::find(LIVE).unwrap();
    let now = lab.interface.now(root).unwrap();
    let mut found = vec![root.entry];
    let mut next = 0;
    while let Some(entry) = found.get(next) {
        let below = table().below(entry).filter(|e| e.name() != OWN);
        found.extend(below.filter(|e| now.read(e).is_some()));
        next += 1;
    }
    found
}

#[test]
fn each_question_has_the_answer_of_the_original() {
    let mut lab = Lab::new("settings-questions");
    lab.show((1920, 1080), false, 60);
    let entries = everything(&mut lab);
    assert!(entries.len() > 100, "{}", entries.len());
    let paths = entries.iter().map(|entry| entry.path.as_str());
    let others = [
        "tv_settings/",
        "tv_settings/audio/",
        "tv_settings/nothing",
        "audio",
    ];
    let others = others
        .iter()
        .chain(["tv_settings/audio/volume/x", ""].iter());
    for path in paths.chain(others.copied()) {
        for tree in ["static", "dynamic", "other"] {
            for query in [
                "",
                "?FLAT=FALSE&HELPTEXT=TRUE",
                "?HASHONLY=TRUE&HELPTEXT=FALSE",
                "?FLAT=FALSE&HASHONLY=TRUE&x=y",
                "?FLAT",
                "?HELPTEXT=yes",
            ] {
                let uri = format!("/menu_native/{tree}/{path}{query}");
                let (mine, other, _) = both(&mut lab, "GET", &uri, "");
                assert_eq!(mine, other, "{uri}");
            }
            let uri = format!("/menu_native/{tree}/{path}");
            let (mine, other, _) = both(&mut lab, "DELETE", &uri, "");
            assert_eq!(mine, other, "{uri}");
        }
    }
}

/// The order for the base that means the same as a change of the original.
fn order_for((path, value): &(String, Value)) -> Value {
    let set = |path: &str, value: &Value| json!({"order": "set", "path": path, "value": value});
    let place = path.trim_start_matches("tv_settings/");
    if place == "system/input/visible" {
        let word = if value["VALUE"] == true {
            "Visible"
        } else {
            "Hidden"
        };
        let input = value["CNAME"].as_str().unwrap();
        return set(&format!("devices/{input}/hide_input"), &word.into());
    }
    if value["NAME"].is_string() {
        let input = table().find(path).unwrap().input().unwrap();
        return set(&format!("devices/{input}/name_input"), &value["NAME"]);
    }
    if let Kind::Action(_) = table().find(path).unwrap().kind {
        return json!({"order": "do", "path": place, "value": value});
    }
    let fixed = value.as_str().filter(|word| word.starts_with("hdmi"));
    set(
        place,
        &fixed.map_or(value.clone(), |word| word.replace("hdmi", "HDMI-").into()),
    )
}

#[test]
fn the_ranges_and_words_are_those_of_the_base() {
    let settings = Settings::default();
    let input = Input::ALL[0];
    let mut count = 0;
    for setting in lumo_base::settings::all() {
        let place = setting.path.replace('*', "hdmi1");
        let Some(entry) = table().find(&format!("{ROOT}/{place}")) else {
            // These are only in the menu on the TV.
            assert!(place.starts_with("lumo/"), "{place}");
            continue;
        };
        let (low, high) = settings.limits(setting);
        match entry.kind {
            Kind::Number { low: l, high: h }
            | Kind::Scale {
                low: l, high: h, ..
            } => {
                assert_eq!((l, h), (low.into(), high.into()), "{place}");
            }
            Kind::List(_) | Kind::Open(Some(_)) => {
                assert_eq!(
                    table().words(entry),
                    settings.choices(setting, input),
                    "{place}"
                );
            }
            _ => assert!([MODE, CURRENT_INPUT].contains(&&*place), "{place}"),
        }
        count += 1;
    }
    assert!(count > 25, "{count}");
}

/// Values of every form, and all that a phone would choose for this entry.
fn attempts(entry: &Entry, item: &Value) -> Vec<Value> {
    let mut values = vec![
        json!(true),
        json!(1.5),
        json!(-1000),
        json!("5"),
        json!(""),
        json!("A\nB"),
        json!("x".repeat(129)),
        json!([]),
        json!({}),
        json!({"NAME": "Player", "METADATA": ""}),
        json!({"NAME": "Player"}),
        json!({"NAME": 5}),
        json!({"NAME": "Player", "OTHER": ""}),
        json!({"METADATA": ""}),
        json!([{"NAME": "Home"}]),
        item["VALUE"].clone(),
    ];
    if let Kind::Number { low, high } | Kind::Scale { low, high, .. } = entry.kind {
        values.extend([low - 1, low, high, high + 1].map(Into::into));
    }
    let words = table().words(entry).iter().map(|&word| word.into());
    values.extend(words);
    values.extend(item["ELEMENTS"].as_array().into_iter().flatten().cloned());
    if entry.place() == CURRENT_INPUT {
        values.extend(["HDMI-2", "hdmi3", "Player"].map(Into::into));
    } else if let Kind::Plain(_) = entry.kind {
        // The longest text.
        values.push("x".repeat(128).into());
    }
    values
}

#[test]
fn each_change_does_the_same_as_with_the_original() {
    let mut refused = BTreeSet::new();
    for entry in everything(&mut Lab::new("settings-all")) {
        // These have tests of their own, and no menu leads to an unlisted folder.
        if [REMOVE_PHONE, ZONE].contains(&entry.place()) || entry.unlisted {
            continue;
        }
        let mut lab = Lab::new("settings-changes");
        let uri = format!("/menu_native/dynamic/{}", entry.path);
        let item = lab.get(&uri)["ITEMS"][0].take();
        for value in attempts(entry, &item) {
            for request in ["MODIFY", "ACTION"] {
                let hash = lab.get(&uri)["ITEMS"][0]["HASHVAL"].take();
                let body = json!({"REQUEST": request, "HASHVAL": hash, "VALUE": value});
                lab.base.borrow_mut().done();
                let (mine, other, changes) = both(&mut lab, "PUT", &uri, &body.to_string());
                let orders = lab.base.borrow_mut().done();
                let result = mine["STATUS"]["RESULT"].as_str().unwrap();
                if network::owns(entry.place()) && !changes.is_empty() {
                    // The tests of `network` go on here.
                    lab.net.borrow_mut().orders.clear();
                    continue;
                }
                assert!(lab.net.borrow().orders.is_empty(), "{uri} {body}");
                if result != "SUCCESS" && !changes.is_empty() {
                    refused.insert(format!("{} {value} {result}", entry.name()));
                    continue;
                }
                assert_eq!(mine, other, "{uri} {body}");
                let expected: Vec<_> = changes.iter().map(order_for).collect();
                assert_eq!(orders, expected, "{uri} {body}");
            }
        }
    }
    // The original's web server passes these on to the TV's main program. Here the base has
    // to know the input. A mode can only be changed while it is the present one, and it
    // needs a name that is still free.
    let expected = [
        "current_input \"\" INVALID_PARAMETER",
        "current_input \"5\" INVALID_PARAMETER",
        "current_input \"Player\" INVALID_PARAMETER",
        "delete_picture_mode \"\" INVALID_PARAMETER",
        "delete_picture_mode \"5\" INVALID_PARAMETER",
        "delete_picture_mode \"T_ACTION_V1\" INVALID_PARAMETER",
        "reset_picture_mode \"\" INVALID_PARAMETER",
        "reset_picture_mode \"5\" INVALID_PARAMETER",
        "reset_picture_mode \"T_ACTION_V1\" INVALID_PARAMETER",
        "save_picture_mode \"\" FAILURE",
        "save_picture_mode \"5\" FAILURE",
        "save_picture_mode \"T_ACTION_V1\" FAILURE",
    ];
    assert!(refused.iter().eq(&expected), "{refused:#?}");
}

#[test]
fn a_saved_copy_of_the_sound_comes_back_while_the_speakers_are_off() {
    let mut lab = Lab::new("settings-speakers");
    lab.set("audio/tv_speakers", "Off");
    for (path, value) in [
        ("audio/surround_sound", json!("On")),
        ("audio/volume_leveling", json!("On")),
        ("audio/balance", json!(4)),
        ("audio/equalizer/100_hz", json!(-3)),
        ("audio/equalizer/audio_mode", json!("Bass Boost")),
    ] {
        let uri = format!("{LIVE}/{path}");
        let item = lab.get(&uri)["ITEMS"][0].take();
        assert_eq!(item["ENABLED"], Value::Null, "{path}");
        let body = json!({"REQUEST": "MODIFY", "HASHVAL": item["HASHVAL"], "VALUE": value});
        let reply = lab.ask("PUT", &uri, &body.to_string()).body;
        assert_eq!(reply["STATUS"]["RESULT"], "SUCCESS", "{path}");
        assert_eq!(lab.get(&uri)["ITEMS"][0]["VALUE"], value, "{path}");
    }
}

#[test]
fn a_change_needs_the_number_of_what_is_true_now() {
    let mut lab = Lab::new("settings-number");
    for place in [
        "audio",
        "audio/volume",
        "devices/current_inputs",
        "devices/hdmi1/hide_input",
        "picture/picture_mode",
        "system/system_information/tv_information/serial_number",
        "timers/blank_screen",
        "nothing",
    ] {
        let uri = format!("{LIVE}/{place}");
        let hash = lab.get(&uri)["ITEMS"][0]["HASHVAL"].clone();
        let next = hash.as_u64().map(|number| number + 1);
        for body in [
            json!({}),
            json!([]),
            json!("MODIFY"),
            json!({"REQUEST": "MODIFY", "VALUE": 5}),
            json!({"REQUEST": "MODIFY", "VALUE": 5, "HASHVAL": next}),
            json!({"REQUEST": "MODIFY", "VALUE": 5, "HASHVAL": hash.to_string()}),
            json!({"REQUEST": "MODIFY", "VALUE": 5, "HASHVAL": null}),
            json!({"HASHVAL": hash, "VALUE": 5}),
            json!({"REQUEST": "RESET", "HASHVAL": hash, "VALUE": 5}),
            json!({"REQUEST": "modify", "HASHVAL": hash, "VALUE": 5}),
            json!({"REQUEST": "MODIFY", "HASHVAL": hash}),
            json!({"REQUEST": "MODIFY", "HASHVAL": hash, "VALUE": null}),
            json!({"REQUEST": "MODIFY", "HASHVAL": hash, "INDEX": 99}),
            json!({"REQUEST": "MODIFY", "HASHVAL": hash, "INDEX": "1"}),
            json!({"REQUEST": "MODIFY", "HASHVAL": hash, "INDEX": 1}),
        ] {
            let (mine, other, changes) = both(&mut lab, "PUT", &uri, &body.to_string());
            assert_eq!(mine, other, "{uri} {body}");
            let is_change = body["INDEX"] == 1 && place.contains("e_");
            assert_eq!(changes.len(), usize::from(is_change), "{uri} {body}");
        }
    }
}

/// The number of each entry that the TV has.
fn numbers(lab: &mut Lab) -> BTreeMap<&'static str, u32> {
    let root = Place::find(LIVE).unwrap();
    let entries = everything(lab);
    let now = lab.interface.now(root).unwrap();
    let numbers = entries.into_iter().map(|entry| {
        let reading = now.read(entry).unwrap();
        (entry.place(), reading.number(entry))
    });
    numbers.collect()
}

#[test]
fn a_number_changes_only_with_what_it_stands_for() {
    let mut lab = Lab::new("settings-numbers");
    lab.net.borrow_mut().join("Home", -50);
    lab.net.borrow_mut().state["used"] = "cable".into();
    let mut before = numbers(&mut lab);
    let each: BTreeSet<_> = before.values().collect();
    assert_eq!(each.len(), before.len(), "two entries share a number");
    let mut changed = |lab: &mut Lab| -> Vec<_> {
        let now = numbers(lab);
        let is_new = |(place, number): &(&&str, &u32)| before.get(*place) != Some(number);
        let places = now.iter().filter(is_new).map(|(place, _)| *place).collect();
        before = now;
        places
    };
    assert_eq!(changed(&mut lab), [""; 0]);
    lab.set("audio/volume", 7);
    assert_eq!(changed(&mut lab), ["audio/volume"]);
    // The mode shows that it is not as it was, so somebody can reset it.
    lab.set("picture/auto_brightness_control", "Off");
    let freed = [
        "picture/auto_brightness_control",
        "picture/color_calibration/picture_mode",
        "picture/picture_mode",
        "picture/picture_mode_edit/reset_picture_mode",
    ];
    assert_eq!(changed(&mut lab), freed);
    // The signal is a little different each time, and it is still the same network.
    let point = "network/current_access_point";
    lab.net.borrow_mut().join("Home", -51);
    assert!(!changed(&mut lab).contains(&point));
    lab.net.borrow_mut().join("Other", -51);
    assert!(changed(&mut lab).contains(&point));
}

#[test]
fn the_picture_is_described_as_the_app_knows_it() {
    let mut lab = Lab::new("settings-picture");
    let about = format!("{LIVE}/system/system_information/tv_information");
    let told = |lab: &mut Lab| {
        let listing = lab.get(&about);
        let items = listing["ITEMS"].as_array().unwrap().iter();
        let word = |name: &str| {
            let mut items = items.clone().filter(|item| item["CNAME"] == name);
            Some(items.next()?["VALUE"].to_string())
        };
        ["source_type", "resolution", "vertical_frequency", "hdr"].map(word)
    };
    let nothing = [Some("\"HDMI\"".into()), None, None, None];
    assert_eq!(told(&mut lab), nothing);
    for (size, interlaced, rate, expected) in [
        ((1920, 1080), false, 60, "1080p"),
        ((1920, 1080), true, 60, "1080i"),
        ((3840, 2160), false, 24, "2160p"),
        ((1280, 720), false, 50, "720p"),
        ((720, 480), false, 60, "480p"),
        ((1440, 480), true, 60, "480i"),
        ((720, 576), true, 50, "576i"),
        ((1440, 576), true, 50, "576i"),
        ((640, 480), false, 60, "480p"),
        ((1920, 1200), false, 60, "1920x1200"),
        ((4096, 2160), false, 60, "4096x2160"),
        ((2560, 1440), false, 120, "2560x1440"),
        ((800, 600), false, 60, "800x600"),
    ] {
        lab.show(size, interlaced, rate);
        let words = [
            "\"HDMI\"",
            &format!("\"{expected}\""),
            &rate.to_string(),
            "\"NO\"",
        ];
        assert_eq!(told(&mut lab), words.map(|word| Some(word.into())));
    }
    // These names are in the app, too.
    for (hdr, name) in [
        (Hdr::Hdr10, "\"HDR10\""),
        (Hdr::Hlg, "\"HLG\""),
        (Hdr::DolbyVision, "\"Dolby Vision\""),
    ] {
        lab.show_hdr(hdr);
        assert_eq!(told(&mut lab)[3].as_deref(), Some(name));
    }
}

#[test]
fn the_devices_are_listed_with_their_names() {
    let mut lab = Lab::new("settings-devices");
    let place = format!("{LIVE}/system/cec/device_discovery");
    let list = |lab: &mut Lab| lab.get(&place)["ITEMS"][0]["VALUE"].clone();
    assert_eq!(list(&mut lab), json!([]));
    lab.hear(&[0x4f, 0x84, 0x10, 0, 4]);
    assert_eq!(list(&mut lab), json!([]), "it has not told its name yet");
    lab.hear(b"\x40\x47Chromecast");
    let row = json!({"OSDName": "Chromecast", "LogicalAddress": 4, "NAME": "Chromecast (HDMI-1)"});
    assert_eq!(list(&mut lab), json!([row]));
    // The TV does not talk to them with this setting, so nobody is there for it.
    lab.set("system/cec/cec_function", "Disabled");
    lab.hear(b"\x40\x47Chromecast");
    assert_eq!(list(&mut lab), json!([]));
}

#[test]
fn the_sound_is_described_as_it_comes_in_and_goes_out() {
    let mut lab = Lab::new("settings-sound");
    let told = |lab: &mut Lab| {
        let folder = format!("{LIVE}/system/system_information/tv_information");
        ["audio_type", "audio_type_out"].map(|name| {
            let answer = lab.get(&format!("{folder}/{name}"));
            let item = answer.pointer("/ITEMS/0/VALUE");
            item.cloned().unwrap_or_default()
        })
    };
    assert_eq!(told(&mut lab), [Value::Null, Value::Null]);
    lab.play(Format::DolbyDigital, false);
    assert_eq!(told(&mut lab), ["Dolby Digital", "Stereo"]);
    lab.play(Format::Dts, true);
    assert_eq!(told(&mut lab), ["DTS", "DTS"]);
}

#[test]
fn a_phone_sees_the_time_only_if_the_tv_knows_it() {
    let mut lab = Lab::new("settings-time");
    let folder = format!("{LIVE}/system/local_time_settings");
    let told = |lab: &mut Lab, name: &str| {
        let listing = lab.get(&folder);
        let mut items = listing["ITEMS"].as_array().unwrap().iter();
        let item = items.find(|item| item["CNAME"] == name)?;
        Some(["VALUE", "ENABLED", "HIDDEN"].map(|field| item[field].clone()))
    };
    let change = |lab: &mut Lab, place: &str, value: &str| {
        let uri = format!("{LIVE}/{place}");
        let hash = lab.get(&uri)["ITEMS"][0]["HASHVAL"].take();
        let body = json!({"REQUEST": "MODIFY", "HASHVAL": hash, "VALUE": value});
        lab.ask("PUT", &uri, &body.to_string()).body["STATUS"]["RESULT"].take()
    };
    let usable = |value: &str| Some([json!(value), Value::Null, Value::Null]);
    let time = Some(Duration::from_secs(1_798_125_931));
    let there = "Thu, 24 Dec 2026 10:25:31 -0500";
    for (time, zone, date) in [
        (None, "Not Set", None),
        (time, "Not Set", None),
        (None, "Eastern Time", None),
        (time, "Eastern Time", Some(there)),
    ] {
        lab.base.borrow_mut().tv.tell_time(time, Instant::now());
        assert_eq!(change(&mut lab, ZONE, zone), "SUCCESS");
        assert_eq!(told(&mut lab, "timezone"), usable(zone));
        // Nobody can change the time from here.
        let date = date.map(|date| [json!(date), json!("FALSE"), Value::Null]);
        assert_eq!(told(&mut lab, "date_time"), date);
        // Without a zone there is no summer that could be switched on or off.
        let daylight = match zone {
            "Not Set" => Some([json!("Auto"), json!("FALSE"), json!("TRUE")]),
            _ => usable("Auto"),
        };
        assert_eq!(told(&mut lab, "daylight_savings_time"), daylight);
        assert_eq!(told(&mut lab, "automatic_time"), usable("Enabled"));
        assert_eq!(told(&mut lab, "time_format"), usable("12 hour"));
    }
    // A word of the original means nothing here, and the time comes from the network.
    assert_eq!(change(&mut lab, ZONE, "EST (GMT-5)"), "INVALID_PARAMETER");
    let date = "system/local_time_settings/date_time";
    assert_ne!(change(&mut lab, date, there), "SUCCESS");
    assert_eq!(told(&mut lab, "timezone"), usable("Eastern Time"));
}

#[test]
fn a_phone_can_be_removed() {
    let mut lab = Lab::new("settings-phones");
    lab.interface.phones.add("phone-2", "Küche").unwrap();
    let phones = &mut lab.interface.phones;
    phones.add_assistant("ai-1", "Helper").unwrap();
    let folder = format!("{LIVE}/system/mobile_devices");
    let listing = lab.get(&folder);
    let rows = json!([{"DEVICE ID": "phone-1", "DEVICE NAME": "A phone"},
        {"DEVICE ID": "phone-2", "DEVICE NAME": "Küche"},
        {"DEVICE ID": "ai-1", "DEVICE NAME": "Helper (AI assistant)"}]);
    assert_eq!(listing["ITEMS"][0]["VALUE"], rows);
    let hash = &listing["ITEMS"][1]["HASHVAL"];
    let mut remove = |id: Value| {
        let body = json!({"REQUEST": "ACTION", "HASHVAL": hash, "VALUE": id});
        let uri = format!("{folder}/delete_paired_device");
        let mut reply = lab.ask("PUT", &uri, &body.to_string());
        reply.body["STATUS"]["RESULT"].take()
    };
    for (id, result) in [
        (json!(5), "TYPE_ERROR"),
        (json!(""), "INVALID_PARAMETER"),
        (json!("phone-3"), "VALUE_OUT_OF_RANGE"),
        (json!("phone-2"), "SUCCESS"),
        (json!("phone-2"), "VALUE_OUT_OF_RANGE"),
        (json!("ai-1"), "SUCCESS"),
        // The last one is the phone that asks.
        (json!("phone-1"), "SUCCESS"),
    ] {
        assert_eq!(remove(id.clone()), result, "{id}");
    }
    assert_eq!(lab.ask("GET", &folder, "").code, 403);
}

#[test]
fn nothing_is_known_without_the_base() {
    let mut lab = Lab::new("settings-silent");
    let uri = format!("{LIVE}/audio/volume");
    let hash = lab.get(&uri)["ITEMS"][0]["HASHVAL"].take();
    lab.base.borrow_mut().runs = false;
    let body = json!({"REQUEST": "MODIFY", "HASHVAL": hash, "VALUE": 5}).to_string();
    for (method, body) in [("GET", ""), ("PUT", &body)] {
        let reply = lab.ask(method, &uri, body);
        assert_eq!(reply.body["STATUS"]["RESULT"], "BUSY");
    }
}

#[test]
fn the_tuner_can_be_reset_as_soon_as_something_is_tuned() {
    let mut lab = Lab::new("settings-tuner");
    let folder = format!("{LIVE}/picture/color_calibration");
    let reset = format!("{folder}/reset_color_tuner");
    let is_usable = |lab: &mut Lab| lab.get(&reset)["ITEMS"][0]["ENABLED"].is_null();
    assert!(!is_usable(&mut lab));
    for (place, value) in [
        ("color_tuner_table/hue/red", json!(5)),
        ("color_tuner_table/header/blue", json!("Off")),
        ("11_point_balance/50_ire/green", json!(-3)),
    ] {
        let place = format!("picture/color_calibration/color_tuner/{place}");
        lab.set(&place, value);
        assert!(is_usable(&mut lab), "{place}");
        lab.base.borrow_mut().done();
        let item = lab.get(&reset)["ITEMS"][0].take();
        let body = json!({"REQUEST": "ACTION", "HASHVAL": item["HASHVAL"], "VALUE": item["VALUE"]});
        let done = lab.ask("PUT", &reset, &body.to_string());
        assert_eq!(done.body["STATUS"]["RESULT"], "SUCCESS");
        let orders = lab.base.borrow_mut().done();
        assert_eq!(orders[0]["path"], reset[LIVE.len() + 1..]);
        assert!(!is_usable(&mut lab), "{place}");
    }
    // The page also repeats which mode and which white are calibrated.
    lab.set("picture/picture_mode", "Vivid");
    let word =
        |lab: &mut Lab, name| lab.get(&format!("{folder}/{name}"))["ITEMS"][0]["VALUE"].take();
    assert_eq!(word(&mut lab, "picture_mode"), "Vivid");
    assert_eq!(word(&mut lab, "color_temperature"), "Cool");
}

#[test]
fn a_phone_can_make_the_tv_as_new_but_no_assistant_can() {
    let mut lab = Lab::new("settings-as-new");
    let place = "system/reset_and_admin/factory_reset";
    let uri = format!("{LIVE}/{place}");
    let item = lab.get(&uri)["ITEMS"][0].take();
    // Lumo Remote sends back the value that it has read.
    let (hash, value) = (&item["HASHVAL"], &item["VALUE"]);
    let body = json!({"REQUEST": "ACTION", "VALUE": value, "HASHVAL": hash}).to_string();
    let phones = &mut lab.interface.phones;
    let assistant = phones.add_assistant("ai-1", "Assistant").unwrap();
    lab.base.borrow_mut().done();
    for key in [None, Some(&*assistant)] {
        assert_eq!(lab.ask_with(key, "PUT", &uri, &body).code, 403);
    }
    assert_eq!(lab.base.borrow_mut().done(), [""; 0]);
    assert_eq!(
        lab.ask("PUT", &uri, &body).body["STATUS"]["RESULT"],
        "SUCCESS"
    );
    let order = json!({"order": "do", "path": place, "value": value});
    assert_eq!(lab.base.borrow_mut().done(), [order]);
}

#[test]
fn an_app_learns_that_there_is_no_advertising() {
    // Lumo Remote asks for VIZIO's advertising settings when it pairs. To it, no answer
    // means that something may be left open, and no entry that there is no advertising.
    let mut lab = Lab::new("settings-empty");
    for tree in ["static", "dynamic"] {
        let folder = format!("/menu_native/{tree}/tv_settings/system/reset_and_admin");
        let answer = lab.get(&format!("{folder}/advertising"));
        assert_eq!(
            (&answer["STATUS"]["RESULT"], &answer["ITEMS"]),
            (&"SUCCESS".into(), &json!([]))
        );
        let around = lab.get(&folder)["ITEMS"].take();
        let names: Vec<_> = around
            .as_array()
            .unwrap()
            .iter()
            .map(|item| &item["CNAME"])
            .collect();
        assert_eq!(names, ["factory_reset", "service_reset", "power_indicator"]);
    }
}

#[test]
fn a_phone_has_googles_choices_only_with_googles_program() {
    // Lumo Remote knows by this word that these choices can be there.
    let mut lab = Lab::new("settings-google");
    let about = format!("{LIVE}/system/system_information/tv_information/software");
    assert_eq!(lab.get(&about)["ITEMS"][0]["VALUE"], "Lumo TV");
    let names = ["terms", "reports"];
    let paths = names.map(|name| format!("cast/google_{name}"));
    for path in &paths {
        let answer = lab.get(&format!("{LIVE}/{path}"));
        assert_eq!(
            answer["STATUS"]["RESULT"], "URI_NOT_FOUND",
            "{path} {answer}"
        );
    }
    lab.base.borrow_mut().tv.found(vec![&GOOGLE_TERMS]);
    let value =
        |lab: &mut Lab, path: &str| lab.get(&format!("{LIVE}/{path}"))["ITEMS"][0]["VALUE"].take();
    for path in &paths {
        assert_eq!(value(&mut lab, path), "Off", "{path}");
        lab.set(path, "On");
        assert_eq!(value(&mut lab, path), "On", "{path}");
    }
    // The owner takes it back.
    lab.set(&paths[0], "Off");
    assert_eq!(value(&mut lab, &paths[0]), "Off");
    // SmartCast's own entry would make Lumo Remote refuse to open apps.
    let terms = lab.get(&format!("{LIVE}/cast/tos_accepted"));
    assert_eq!(terms["STATUS"]["RESULT"], "URI_NOT_FOUND");
}

#[test]
fn an_app_learns_that_there_is_no_setup_network() {
    // Lumo Remote says on its page about the network whether the TV has one.
    let mut lab = Lab::new("settings-cast");
    let answer = lab.get(&format!("{LIVE}/cast/soft_ap_status"));
    assert_eq!(answer["ITEMS"][0]["VALUE"], "Off");
    // A folder of its own in the app would be empty.
    let folders = lab.get(LIVE)["ITEMS"].take();
    let mut folders = folders.as_array().unwrap().iter();
    assert!(folders.all(|folder| folder["CNAME"] != "cast"));
}
