// SPDX-License-Identifier: GPL-2.0-or-later
//! Game Low Latency and the picture of a PC, on a TV that exists only here.
//!
//! On HDMI 1 to 4 a PC's picture in picture mode Computer breaks without it, so nobody can
//! turn it off in that state (home/src/settings/rules.rs). HDMI-5 and everything else must
//! stay as free as before. `everything` compares the whole menu for that.
#[path = "../synthetic.rs"]
mod synthetic;

use lumo_home::settings::{answer, keep_picture};
use lumo_home::status::Refusal;
use lumo_home::tv::COLOR;
use serde_json::{Value, json};
use synthetic::Synthetic;

const GAME: &str = "tv_settings/picture/more_picture/game_low_latency";
const LANGUAGE: &str = "tv_settings/system/menu_language";
const DISPLAY: &str = "system/displayInfo";
/// The inputs where the TV leads such a picture past its image processing.
const DIRECT: [&str; 4] = ["hdmi1", "hdmi2", "hdmi3", "hdmi4"];

/// A PC on this input in picture mode Computer.
fn pc(input: &str, latency: &str) -> Synthetic {
    let mut tv = Synthetic::new();
    tv.select(input);
    tv.set(COLOR, json!({"FULL_COLOR": true, "COMPUTER": true}));
    tv.set(GAME, latency.into());
    tv
}

fn ask(tv: &mut Synthetic, method: &str, path: &str, body: &Value) -> Value {
    let path = format!("/menu_native/dynamic/{path}");
    let body = body.to_string();
    answer(tv, method, &path, body.as_bytes()).unwrap().body
}

fn row(tv: &mut Synthetic) -> Value {
    ask(tv, "GET", GAME, &Value::Null)["ITEMS"][0].clone()
}

/// Whether the entry can be used, and whether it is hidden.
fn state(item: &Value) -> (bool, bool) {
    (item["ENABLED"] != "FALSE", item["HIDDEN"] == "TRUE")
}

/// Ask for a new value like a phone that does not look at `ENABLED`. Returns the outcome
/// and the values that reached the TV.
fn change(tv: &mut Synthetic, mut wish: Value) -> (String, Vec<Value>) {
    wish["REQUEST"] = "MODIFY".into();
    wish["HASHVAL"] = row(tv)["HASHVAL"].clone();
    let reply = ask(tv, "PUT", GAME, &wish);
    let word = reply["STATUS"]["RESULT"].as_str().unwrap().to_owned();
    let writes = tv.writes.drain(..).map(|(path, kind, value)| {
        assert_eq!((path.as_str(), kind.as_str()), (GAME, "T_LIST_V1"));
        value
    });
    (word, writes.collect())
}

/// The state of every entry in the TV's menu.
fn everything(tv: &mut Synthetic) -> Vec<(String, (bool, bool))> {
    fn walk(folder: &str, listing: &Value, found: &mut Vec<(String, (bool, bool))>) {
        for item in listing["ITEMS"].as_array().into_iter().flatten() {
            let path = format!("{folder}/{}", item["CNAME"].as_str().unwrap());
            walk(&path, item, found);
            found.push((path, state(item)));
        }
    }
    let mut found = Vec::new();
    let listing = ask(tv, "GET", "tv_settings?FLAT=FALSE", &Value::Null);
    walk("tv_settings", &listing, &mut found);
    assert!(found.len() > 250);
    found
}

#[test]
fn a_pc_on_hdmi_1_to_4_keeps_it_on() {
    for input in DIRECT {
        let mut tv = pc(input, "On");
        assert_eq!(
            state(&row(&mut tv)),
            (false, false),
            "{input}: seen, locked"
        );
        for wish in [json!({"VALUE": "Off"}), json!({"INDEX": 0})] {
            let refused = ("READ_ONLY_ERROR".to_owned(), vec![]);
            assert_eq!(change(&mut tv, wish.clone()), refused, "{input} {wish}");
        }
        let (word, writes) = change(&mut tv, json!({"VALUE": "On"}));
        assert_eq!((word.as_str(), writes), ("SUCCESS", vec![json!("On")]));
    }
}

#[test]
fn a_broken_picture_can_always_be_repaired() {
    for input in DIRECT {
        let mut tv = pc(input, "Off");
        assert_eq!(state(&row(&mut tv)), (true, false), "{input}");
        let (word, writes) = change(&mut tv, json!({"VALUE": "On"}));
        assert_eq!((word.as_str(), writes), ("SUCCESS", vec![json!("On")]));
    }
}

/// The picture is right there in both cases. Whatever the TV reports, the owner decides.
#[test]
fn hdmi_5_is_never_limited() {
    for report in [
        json!({}),
        json!({"CONTENT_FORMAT": 0, "CHROMA_SUBSAMPLING": 2}),
        json!({"CONTENT_FORMAT": 1, "CHROMA_SUBSAMPLING": 2}),
        json!({"CONTENT_FORMAT": 2, "HAS_PC_TIMING": true}),
    ] {
        for (now, wish) in [("On", "Off"), ("Off", "On")] {
            let mut tv = pc("hdmi5", now);
            tv.set(DISPLAY, report.clone());
            assert_eq!(state(&row(&mut tv)), (true, false), "{report} {now}");
            let (word, writes) = change(&mut tv, json!({"VALUE": wish}));
            assert_eq!((word.as_str(), writes), ("SUCCESS", vec![json!(wish)]));
            assert_eq!(keep_picture(&mut tv), Ok(()));
            assert!(tv.writes.is_empty(), "{report}: nobody changes it back");
        }
    }
}

/// Only this one entry is locked, and only on the four inputs.
#[test]
fn no_other_setting_is_locked_because_of_it() {
    for input in ["hdmi1", "hdmi2", "hdmi3", "hdmi4", "hdmi5", "cast", "comp"] {
        let mut tv = pc(input, "On");
        let with = everything(&mut tv);
        tv.set(COLOR, json!({"FULL_COLOR": false, "COMPUTER": true}));
        let without = everything(&mut tv);
        let changed: Vec<_> = with
            .iter()
            .zip(&without)
            .filter(|(a, b)| a != b)
            .map(|(a, _)| a.0.as_str())
            .collect();
        let expected: &[&str] = if DIRECT.contains(&input) {
            &[GAME]
        } else {
            &[]
        };
        assert_eq!(changed, expected, "{input}");
    }
}

#[test]
fn it_stays_free_while_the_picture_does_not_need_it() {
    let known = |full: Value, computer: Value| json!({"FULL_COLOR": full, "COMPUTER": computer});
    for color in [
        // A console or a player, and a PC in picture mode Standard.
        Some(known(false.into(), true.into())),
        Some(known(true.into(), false.into())),
        // The TV does not say it.
        Some(known(Value::Null, true.into())),
        Some(known(true.into(), Value::Null)),
        Some(Value::Null),
        None,
    ] {
        let mut tv = pc("hdmi2", "On");
        match color.clone() {
            Some(color) => tv.set(COLOR, color),
            None => drop(tv.values.insert(COLOR.to_owned(), Err(Refusal::FAILURE))),
        }
        assert_eq!(state(&row(&mut tv)), (true, false), "{color:?}");
        let (word, writes) = change(&mut tv, json!({"VALUE": "Off"}));
        assert_eq!((word.as_str(), writes), ("SUCCESS", vec![json!("Off")]));
        assert_eq!(keep_picture(&mut tv), Ok(()));
        assert!(tv.writes.is_empty(), "{color:?}");
    }
}

/// The TV wants the words of its menus.
#[test]
fn it_works_in_each_language() {
    for (language, off, on) in [
        ("English", "Off", "On"),
        ("Español", "Apagado", "Activado"),
        ("Français", "Arrêté", "Activé"),
    ] {
        let mut tv = pc("hdmi1", on);
        tv.set(LANGUAGE, language.into());
        assert_eq!(state(&row(&mut tv)), (false, false), "{language}");
        let (word, writes) = change(&mut tv, json!({"VALUE": off}));
        assert_eq!((word.as_str(), writes.len()), ("READ_ONLY_ERROR", 0));
        tv.set(GAME, off.into());
        assert_eq!(keep_picture(&mut tv), Ok(()));
        let write = (GAME.to_owned(), "T_LIST_V1".to_owned(), on.into());
        assert_eq!(tv.writes, [write], "{language}");
    }
}

#[test]
fn only_a_broken_picture_is_repaired() {
    for input in DIRECT {
        let mut tv = pc(input, "Off");
        assert_eq!(keep_picture(&mut tv), Ok(()));
        assert_eq!(tv.writes.len(), 1, "{input}");
        // Now it is whole.
        assert_eq!(keep_picture(&mut tv), Ok(()));
        assert_eq!(tv.writes.len(), 1, "{input}");
    }
    let mut tv = pc("cast", "Off");
    assert_eq!(keep_picture(&mut tv), Ok(()));
    assert!(tv.writes.is_empty());
}
