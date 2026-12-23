// SPDX-License-Identifier: GPL-2.0-or-later
//! Pairing with the PIN that the TV shows. A test reads it from the TV, like the person
//! in front of it.
mod lab;

use lab::synthetic::Synthetic;
use lab::{Scratch, result};
use lumo_home::tv::Reply;
use lumo_service::pairing::Pairing;
use lumo_service::phones::{MOST, Phones};
use serde_json::{Value, json};
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

struct Room {
    scratch: Scratch,
    tv: Synthetic,
    phones: Phones,
    pairing: Pairing,
    now: Instant,
}

impl Room {
    fn new() -> Self {
        let scratch = Scratch::new();
        let phones = Phones::read(scratch.folder(), &scratch.path("none")).0;
        Self {
            scratch,
            tv: Synthetic::new(),
            phones,
            pairing: Pairing::default(),
            now: Instant::now(),
        }
    }

    fn wait(&mut self, seconds: u64) {
        self.now += Duration::from_secs(seconds);
        self.pairing.expire(&mut self.tv, self.now);
    }

    fn ask(&mut self, step: &str, body: &Value) -> Reply {
        let path = format!("/pairing/{step}");
        let body = body.to_string();
        let request = ("PUT", path.as_str(), body.as_bytes());
        let (tv, phones) = (&mut self.tv, &mut self.phones);
        let reply = self.pairing.answer(tv, phones, self.now, request);
        let reply = reply.expect("a path of its own");
        assert_eq!((reply.code, &reply.body["URI"]), (200, &path.into()));
        reply
    }

    fn start(&mut self, id: &str) -> Reply {
        let name = format!("Phone of {id}");
        self.ask("start", &json!({"DEVICE_ID": id, "DEVICE_NAME": name}))
    }

    /// The PIN in the window, or `None` if there is no window.
    fn pin(&self) -> Option<&str> {
        let mut writes = self.tv.writes.iter().rev();
        let (path, kind, value) = writes.find(|write| write.0.starts_with("pairing/"))?;
        assert_eq!(kind, "T_STRING_V1");
        (path == "pairing/start").then(|| value.as_str().unwrap())
    }

    /// How the TV was told to close the last window.
    fn closed(&self) -> Option<&str> {
        let (path, _, value) = self.tv.writes.last()?;
        (path == "pairing/stop").then(|| value.as_str().unwrap())
    }

    /// Start, then answer with this PIN or with the right one.
    fn pair(&mut self, id: &str, pin: Option<&str>) -> Reply {
        let started = self.start(id);
        assert_eq!(result(&started), "SUCCESS");
        let pin = pin.or(self.pin()).unwrap().to_owned();
        self.enter(id, &started, &pin)
    }

    fn enter(&mut self, id: &str, started: &Reply, pin: &str) -> Reply {
        let mut body = started.body["ITEM"].clone();
        body["DEVICE_ID"] = id.into();
        body["RESPONSE_VALUE"] = pin.into();
        self.ask("pair", &body)
    }
}

fn key(reply: &Reply) -> &str {
    assert_eq!(result(reply), "SUCCESS");
    reply.body["ITEM"]["AUTH_TOKEN"].as_str().unwrap()
}

#[test]
fn a_phone_pairs_with_the_pin_on_the_screen() {
    let mut room = Room::new();
    let started = room.start("one");
    let item = started.body["ITEM"].as_object().unwrap();
    assert_eq!((item.len(), &item["CHALLENGE_TYPE"]), (2, &json!(1)));
    let request = item["PAIRING_REQ_TOKEN"].as_u64().unwrap();
    assert!((100_000..1_000_000).contains(&request));
    let pin = room.pin().unwrap().to_owned();
    assert!((1000..10_000).contains(&pin.parse().unwrap()));
    assert!(!started.body.to_string().contains(&pin));
    let paired = room.enter("one", &started, &pin);
    assert_eq!(room.phones.find(key(&paired)).unwrap().name, "Phone of one");
    assert_eq!(
        (room.closed(), room.pairing.deadline()),
        (Some("PAIRED"), None)
    );
    // The PIN was for one phone and one time.
    assert_eq!(
        result(&room.enter("one", &started, &pin)),
        "INVALID_PARAMETER"
    );
    assert_eq!(room.phones.list().count(), 1);
}

/// Home Assistant sends the numbers as it got them, others send texts.
#[test]
fn a_pin_may_be_a_number_or_a_text() {
    let mut room = Room::new();
    for number in [false, true] {
        let started = room.start("one");
        let pin = room.pin().unwrap().to_owned();
        let request = started.body["ITEM"]["PAIRING_REQ_TOKEN"].as_u64().unwrap();
        let body = match number {
            true => json!({"DEVICE_ID": "one", "CHALLENGE_TYPE": 1,
                "PAIRING_REQ_TOKEN": request, "RESPONSE_VALUE": pin.parse::<u32>().unwrap()}),
            false => json!({"DEVICE_ID": "one", "DEVICE_NAME": "ignored", "CHALLENGE_TYPE": "1",
                "PAIRING_REQ_TOKEN": request.to_string(), "RESPONSE_VALUE": format!(" {pin} ")}),
        };
        assert_eq!(result(&room.ask("pair", &body)), "SUCCESS");
    }
}

#[test]
fn an_old_key_counts_until_the_new_one_is_confirmed() {
    let mut room = Room::new();
    let first = key(&room.pair("one", None)).to_owned();
    let started = room.start("one");
    assert_eq!(
        result(&room.enter("one", &started, "0000")),
        "CHALLENGE_INCORRECT"
    );
    room.wait(600);
    assert!(
        room.phones.find(&first).is_some(),
        "anyone can ask for a window"
    );
    let second = key(&room.pair("one", None)).to_owned();
    assert!(room.phones.find(&first).is_none() && room.phones.find(&second).is_some());
}

#[test]
fn the_window_closes_by_itself_and_belongs_to_one_phone() {
    let mut room = Room::new();
    room.start("one");
    let first = room.pin().unwrap().to_owned();
    room.wait(60);
    assert_eq!(result(&room.start("two")), "BLOCKED");
    assert_eq!(room.pin(), Some(first.as_str()));
    // The same phone may ask again, for example after its app was closed.
    assert_eq!(result(&room.start("one")), "SUCCESS");
    room.wait(119);
    assert!(room.pin().is_some());
    room.wait(1);
    assert_eq!((room.closed(), room.pin()), (Some(""), None));
    assert_eq!(result(&room.start("two")), "SUCCESS");
}

#[test]
fn a_phone_can_cancel_only_its_own_window() {
    let mut room = Room::new();
    room.start("one");
    // Lumo Remote sends its name and its ID, others all four fields.
    let other = room.ask("cancel", &json!({"DEVICE_ID": "two", "DEVICE_NAME": "Two"}));
    assert_eq!(result(&other), "PAIRING_DENIED");
    assert!(room.pin().is_some());
    let own = json!({"DEVICE_ID": "one", "DEVICE_NAME": "One"});
    for _ in 0..2 {
        assert_eq!(result(&room.ask("cancel", &own)), "SUCCESS");
        assert_eq!(room.closed(), Some(""));
    }
    assert_eq!(result(&room.ask("cancel", &json!({}))), "INVALID_PARAMETER");
}

/// A stranger could otherwise try all 9000 PINs, a few with each window.
#[test]
fn wrong_pins_count_across_windows_and_each_pause_is_longer() {
    let mut room = Room::new();
    let mut pause = 90;
    for round in 0..8 {
        for (id, expected) in [
            ("one", "CHALLENGE_INCORRECT"),
            ("two", "CHALLENGE_INCORRECT"),
            ("three", "MAX_CHALLENGES_EXCEEDED"),
        ] {
            assert_eq!(
                result(&room.pair(id, Some("0000"))),
                expected,
                "round {round}"
            );
            if id != "three" {
                room.ask("cancel", &json!({"DEVICE_ID": id}));
            }
        }
        assert_eq!(room.pin(), None);
        room.wait(pause - 1);
        assert_eq!(result(&room.start("four")), "BLOCKED", "round {round}");
        room.wait(1);
        pause = 3600.min(pause * 2);
    }
    // Someone in front of the TV ends that.
    key(&room.pair("one", None));
    for expected in [
        "CHALLENGE_INCORRECT",
        "CHALLENGE_INCORRECT",
        "MAX_CHALLENGES_EXCEEDED",
    ] {
        assert_eq!(result(&room.pair("two", Some("0000"))), expected);
    }
    room.wait(90);
    assert_eq!(result(&room.start("two")), "SUCCESS");
}

/// A wrong PIN leaves more time, because someone is typing.
#[test]
fn a_wrong_pin_can_be_corrected() {
    let mut room = Room::new();
    let started = room.start("one");
    let pin = room.pin().unwrap().to_owned();
    room.wait(110);
    assert_eq!(
        result(&room.enter("one", &started, "0000")),
        "CHALLENGE_INCORRECT"
    );
    room.wait(39);
    key(&room.enter("one", &started, &pin));
}

#[test]
fn an_answer_has_to_fit_its_window() {
    let mut room = Room::new();
    let started = room.start("one");
    let pin = room.pin().unwrap().to_owned();
    let good = json!({"DEVICE_ID": "one", "CHALLENGE_TYPE": 1, "RESPONSE_VALUE": pin,
        "PAIRING_REQ_TOKEN": started.body["ITEM"]["PAIRING_REQ_TOKEN"]});
    for (field, value, expected) in [
        ("DEVICE_ID", json!("two"), "PAIRING_DENIED"),
        ("CHALLENGE_TYPE", json!(2), "PAIRING_DENIED"),
        ("PAIRING_REQ_TOKEN", json!(1), "PAIRING_DENIED"),
        ("PAIRING_REQ_TOKEN", Value::Null, "INVALID_PARAMETER"),
        ("RESPONSE_VALUE", json!([pin]), "INVALID_PARAMETER"),
        ("RESPONSE_VALUE", json!(""), "INVALID_PARAMETER"),
    ] {
        let mut body = good.clone();
        body[field] = value;
        assert_eq!(result(&room.ask("pair", &body)), expected, "{field}");
    }
    // None of these was a guess.
    key(&room.ask("pair", &good));
}

#[test]
fn names_are_plain_and_short() {
    let mut room = Room::new();
    let long = "x".repeat(129);
    for (id, name) in [
        ("", "One"),
        ("one", ""),
        ("one", " "),
        ("one", "a\nb"),
        (&long, "One"),
    ] {
        let reply = room.ask("start", &json!({"DEVICE_ID": id, "DEVICE_NAME": name}));
        assert_eq!(result(&reply), "INVALID_PARAMETER");
    }
    let nobody = room.ask("start", &json!({"DEVICE_ID": "one"}));
    assert_eq!(result(&nobody), "INVALID_PARAMETER");
    assert!(room.tv.writes.is_empty());
}

#[test]
fn a_full_list_opens_no_window_for_another_phone() {
    let mut room = Room::new();
    for number in 0..MOST {
        room.phones.add(&number.to_string(), "Phone").unwrap();
    }
    assert_eq!(result(&room.start("one more")), "TOO_MANY_PAIRED_DEVICES");
    assert!(room.tv.writes.is_empty());
    key(&room.pair("7", None));
}

/// The phone must not believe that it is paired if the TV forgets that.
#[test]
fn a_phone_that_cannot_be_saved_is_not_paired() {
    let mut room = Room::new();
    let folder = room.scratch.path("lumo");
    fs::set_permissions(&folder, Permissions::from_mode(0o500)).unwrap();
    let reply = room.pair("one", None);
    fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
    assert_eq!((result(&reply), reply.body.get("ITEM")), ("FAILURE", None));
    assert_eq!((room.phones.list().count(), room.closed()), (0, Some("")));
}

#[test]
fn other_requests_change_nothing() {
    let mut room = Room::new();
    let mut ask = |method, path, body: &str| {
        let request = (method, path, body.as_bytes());
        let (tv, phones) = (&mut room.tv, &mut room.phones);
        room.pairing.answer(tv, phones, room.now, request)
    };
    let body = r#"{"DEVICE_ID": "one", "DEVICE_NAME": "One"}"#;
    assert_eq!(ask("PUT", "/pairing/start", "no list").unwrap().code, 400);
    let reply = ask("GET", "/pairing/start", body).unwrap();
    assert_eq!(result(&reply), "NOT_SUPPORTED");
    for path in [
        "/pairing/unpair",
        "/pairing",
        "/pairing/start/",
        "/key_command/",
    ] {
        assert!(ask("PUT", path, body).is_none());
    }
    assert!(room.tv.writes.is_empty());
}
