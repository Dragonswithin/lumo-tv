// SPDX-License-Identifier: GPL-2.0-or-later
//! Presses keys on the real base, and compares the answers with those of `lumo_home`. They
//! were compared with the TV's original program.
use super::*;
use crate::api::tests::Lab;
use crate::settings::original::level;
use lumo_home::apps::List;
use lumo_home::status::Refusal as Other;
use lumo_home::tv::{Reading, Tv};

/// The original's TV, as long as it does what it is asked for.
struct Original {
    keys: usize,
}

impl Tv for Original {
    fn read(&mut self, _: &str) -> Result<Reading, Other> {
        Ok(Value::from(0).into())
    }

    fn write(&mut self, _: &str, _: &str, _: &Value) -> Result<(), Other> {
        unreachable!("a key is no setting")
    }

    fn press(&mut self, keys: &Value) -> Result<(), Other> {
        self.keys += keys.as_array().unwrap().len();
        Ok(())
    }

    fn apps(&mut self) -> List {
        List::default()
    }
}

/// Send the same request to both. The answer is whether they press the keys.
fn send(lab: &mut Lab, body: &str) -> bool {
    let mine = lab.ask("PUT", PATH, body);
    let mut original = Original { keys: 0 };
    let other = lumo_home::smartcast::answer(&mut original, true, "PUT", PATH, body.as_bytes());
    let (mut mine, Ok(mut other)) = (mine, other) else {
        panic!("the phone is paired");
    };
    level(&mut mine.body);
    level(&mut other.body);
    assert_eq!((mine.code, &mine.body), (other.code, &other.body), "{body}");
    let result = &mine.body["STATUS"]["RESULT"];
    assert_eq!(result == "SUCCESS", original.keys > 0, "{body}");
    original.keys > 0
}

fn key(set: u64, code: u64, action: &str) -> Value {
    json!({"CODESET": set, "CODE": code, "ACTION": action})
}

fn list(keys: &[Value]) -> String {
    json!({"KEYLIST": keys}).to_string()
}

#[test]
fn every_key_is_one_of_the_interface() {
    let mut lab = Lab::new("keys-known");
    let mut count = 0;
    for set in 0..20 {
        for code in 0..200 {
            for action in ["KEYPRESS", "KEYDOWN", "KEYUP"] {
                let body = list(&[key(set, code, action)]);
                if find(set, code).is_some() {
                    assert!(send(&mut lab, &body), "{body}");
                    count += 1;
                } else {
                    let reply = lab.ask("PUT", PATH, &body);
                    assert_eq!(reply.body["STATUS"]["RESULT"], "NOT_SUPPORTED");
                }
            }
        }
    }
    // 95 letters and signs, and 32 other keys.
    assert_eq!(count, 127 * 3);
}

/// For a TV with a tuner, Home Assistant has the numbers themselves as codes. Of these, 8
/// deletes a letter and 9 does nothing. The others are refused.
#[test]
fn the_digits_for_channels_get_the_same_answers_as_with_the_original() {
    let mut lab = Lab::new("keys-channels");
    let known = (0..10).filter(|code| send(&mut lab, &list(&[key(0, *code, "KEYPRESS")])));
    assert_eq!(known.collect::<Vec<_>>(), [8, 9]);
}

#[test]
fn a_list_counts_as_a_whole() {
    let mut lab = Lab::new("keys-list");
    let good = key(3, 8, "KEYPRESS");
    for bad in [
        json!(5),
        json!({}),
        json!({"CODESET": 3, "CODE": 8}),
        json!({"CODESET": 3, "ACTION": "KEYPRESS"}),
        json!({"CODE": 8, "ACTION": "KEYPRESS"}),
        json!({"CODESET": null, "CODE": 8, "ACTION": "KEYPRESS"}),
        json!({"CODESET": "3", "CODE": 8, "ACTION": "KEYPRESS"}),
        json!({"CODESET": 3, "CODE": -8, "ACTION": "KEYPRESS"}),
        json!({"CODESET": 3, "CODE": 8.5, "ACTION": "KEYPRESS"}),
        json!({"CODESET": 3, "CODE": 8, "ACTION": 1}),
        key(3, 8, "keypress"),
        key(3, 9, "KEYPRESS"),
    ] {
        assert!(!send(&mut lab, &list(&[good.clone(), bad])));
    }
    for body in [
        "",
        "{",
        "[]",
        "{}",
        "{\"KEYLIST\":null}",
        "{\"KEYLIST\":[]}",
        "{\"KEYLIST\":{}}",
    ] {
        assert!(!send(&mut lab, body));
    }
    assert_eq!(lab.base.borrow_mut().done(), [Value::Null; 0]);
    assert!(send(&mut lab, &list(&[good.clone(), good])));
    let sent = lab.base.borrow_mut().done();
    let stamp = sent[0]["controller_at"].as_str().unwrap();
    assert!(stamp.parse::<u64>().unwrap() <= lumo_line::controller_time().unwrap());
    let up = json!({"order": "press", "key": "up","controller_at":stamp});
    assert_eq!(sent, [up.clone(), up]);
    for (method, uri) in [("GET", PATH), ("PUT", "/key_command"), ("DELETE", PATH)] {
        let reply = lab.ask(method, uri, "{}");
        let result = if uri == PATH {
            "NOT_SUPPORTED"
        } else {
            "URI_NOT_FOUND"
        };
        assert_eq!(reply.body["STATUS"]["RESULT"], result);
    }
}

#[test]
fn only_a_controllers_fresh_press_has_a_tv_time() {
    let mut lab = Lab::new("keys-origin");
    let assistant = lab
        .interface
        .phones
        .add_assistant("assist", "Assistant")
        .unwrap();
    lab.interface.phones.allow("assist", true).unwrap();
    let mut ok = key(3, 2, "KEYPRESS");
    ok["controller_at"] = "1".into();
    let body = list(&[ok, key(3, 2, "KEYDOWN"), key(3, 2, "KEYUP")]);
    assert_eq!(lab.ask_with(Some(&assistant), "PUT", PATH, &body).code, 403);
    assert!(lab.base.borrow_mut().done().is_empty());
    let start = lumo_line::controller_time().unwrap();
    assert_eq!(
        lab.ask("PUT", PATH, &body).body["STATUS"]["RESULT"],
        "SUCCESS"
    );
    let sent = lab.base.borrow_mut().done();
    assert_eq!(sent.len(), 3);
    assert!(
        sent[0]["controller_at"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            >= start
    );
    assert_eq!(sent[1], json!({"order":"hold","key":"ok"}));
    assert_eq!(sent[2], json!({"order":"release","key":"ok"}));
}

/// The orders for the base when the app presses these keys.
fn orders(lab: &mut Lab, keys: &[(u64, u64)]) -> Vec<String> {
    let keys = keys.iter().map(|(set, code)| key(*set, *code, "KEYPRESS"));
    orders_for(lab, &keys.collect::<Vec<_>>())
}

fn orders_for(lab: &mut Lab, keys: &[Value]) -> Vec<String> {
    assert!(send(lab, &list(keys)));
    let orders = lab.base.borrow_mut().done().into_iter();
    let words = orders.map(|order| {
        let name = ["key", "text", "value"]
            .iter()
            .find_map(|name| order[name].as_str());
        format!("{} {}", order["order"].as_str().unwrap(), name.unwrap())
    });
    words.collect()
}

#[test]
fn each_key_of_lumo_remote_does_what_it_says() {
    let mut lab = Lab::new("keys-app");
    for (set, code, expected) in [
        (3, 8, "press up"),
        (3, 0, "press down"),
        (3, 1, "press left"),
        (3, 7, "press right"),
        (3, 2, "press ok"),
        (4, 0, "press back"),
        (4, 3, "press exit"),
        (4, 15, "press home"),
        (4, 8, "press menu"),
        (4, 6, "press info"),
        (5, 1, "press louder"),
        (5, 0, "press quieter"),
        (5, 4, "press mute"),
        (2, 0, "press forward"),
        (2, 1, "press rewind"),
        (2, 2, "press pause"),
        (2, 3, "press play"),
        (6, 0, "press picture_mode"),
        (6, 2, "press size"),
        (7, 1, "press input"),
        (8, 0, "press channel_down"),
        (8, 1, "press channel_up"),
        (8, 2, "press last"),
        // Home Assistant says which of the two it wants.
        (5, 3, "set On"),
        (5, 2, "set Off"),
        (11, 1, "press on"),
        // The app calls this one "Screen on".
        (9, 0, "press on"),
        (11, 2, "press power"),
        (11, 0, "press off"),
    ] {
        assert_eq!(orders(&mut lab, &[(set, code)]), [expected]);
    }
    for (set, code) in [(4, 4), (0, 9)] {
        assert_eq!(orders(&mut lab, &[(set, code)]), [""; 0]);
    }
}

#[test]
fn a_key_that_comes_up_does_nothing_new() {
    let mut lab = Lab::new("keys-up");
    let mut both = |set, code| {
        let actions = ["KEYDOWN", "KEYUP"];
        orders_for(&mut lab, &actions.map(|action| key(set, code, action)))
    };
    assert_eq!(both(3, 8), ["hold up", "release up"]);
    // There is nothing to hold here.
    assert_eq!(both(0, 65), ["type A"]);
    assert_eq!(both(5, 3), ["set On"]);
    assert_eq!(both(4, 4), [""; 0]);
}

#[test]
fn text_goes_to_the_keyboard_and_digits_are_also_keys() {
    let mut lab = Lab::new("keys-text");
    let text = |text: &str| -> Vec<_> { text.bytes().map(|b| (0, b.into())).collect() };
    // Nothing asks for text yet.
    let typed = orders(&mut lab, &text("a5-1"));
    assert_eq!(typed, ["type a5-1", "press 5", "press 1"]);
    let mut mixed = text("Hi");
    mixed.push((3, 2));
    mixed.extend(text("9"));
    let typed = orders(&mut lab, &mixed);
    assert_eq!(typed, ["type Hi", "press ok", "type 9", "press 9"]);
    open_keyboard(&mut lab);
    let typed = orders(&mut lab, &text("ab\u{8}5"));
    assert_eq!(typed, ["type ab\u{8}5"]);
    let base = lab.base.borrow();
    assert_eq!(base.tv.keyboard().unwrap().text(), ['a', '5']);
}

/// Go through the menu, as a person with the app does it, until the TV asks for a text.
fn open_keyboard(lab: &mut Lab) {
    orders(lab, &[(4, 8)]);
    for title in ["Picture", "Save Picture Mode"] {
        let is_there = |lab: &Lab| {
            let tv = &lab.base.borrow().tv;
            let page = tv.menu().unwrap().page(tv);
            page.focus.is_some_and(|row| page.rows[row].title == title)
        };
        while !is_there(lab) {
            orders(lab, &[(3, 0)]);
        }
        orders(lab, &[(3, 2)]);
    }
}
