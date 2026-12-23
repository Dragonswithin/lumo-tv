// SPDX-License-Identifier: GPL-2.0-or-later
//! Optional parts: who gets their answers, the owner's choice on the page for them, and
//! what becomes of that choice when a folder is updated, damaged or gone.
//!
//! home/tests/extra.rs has the tests of one part's program.
mod lab;

use lab::room::{DOWN, HOME, OK, RIGHT, Room, UP};
use lab::{contents, result};
use lumo_home::extra::page::MOST;
use lumo_home::fastcgi::Outcome;
use lumo_home::remote::{APP, KEYS};
use lumo_home::tv::Reply;
use lumo_home::{Notice, Page};
use lumo_service::extras::Extras;
use lumo_service::launcher::home_key;
use serde_json::{Value, json};
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

/// Install an optional part whose program is a small shell script.
fn install(folder: &Path, name: &str, script: &str) {
    let folder = folder.join("extras").join(name);
    fs::create_dir_all(&folder).unwrap();
    // Another process writes it, because a file that is open here cannot be started
    // while another test starts a program.
    let write = "printf '#!/bin/sh\\n%s\\n' \"$1\" > \"$2\"; chmod 755 \"$2\"";
    let mut shell = Command::new("/bin/sh");
    let done = shell
        .args(["-c", write, "sh", script])
        .arg(folder.join("run"));
    assert!(done.status().unwrap().success());
    let about = json!({"name": format!("Part {name}"), "does": "It is a test.",
        "without": "The test ends.", "serves": format!("client of {name}"), "program": "run"});
    fs::write(folder.join("extra.json"), about.to_string()).unwrap();
}

const ECHO: &str = r#"while read -r line; do echo '{"reply":{"STATUS":{"RESULT":"SUCCESS"},"FROM":"part"}}'; done"#;
/// Hands its client's request on to Lumo and returns Lumo's answer.
const RELAY: &str = r#"while read -r line; do echo "{\"ask\":$line}"; read -r reply; echo "{\"reply\":$reply}"; done"#;

fn with_parts() -> Room {
    Room::with(|scratch| {
        let folder = scratch.path("lumo");
        fs::create_dir(&folder).unwrap();
        fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
        install(&folder, "a", ECHO);
        install(&folder, "b", RELAY);
    })
}

#[test]
fn an_optional_part_answers_for_its_client() {
    let mut room = with_parts();
    let key = room.service.phones.add("client of a", "A").unwrap();
    let reply = room
        .ask(Some(&key), ("GET", &format!("{APP}?x=1")), Value::Null)
        .unwrap();
    assert_eq!(
        (&reply.body["FROM"], &reply.body["URI"]),
        (&json!("part"), &json!(APP))
    );
    // The other one asks Lumo, with the rights of a paired phone.
    let key = room.service.phones.add("client of b", "B").unwrap();
    let reply = room.ask(Some(&key), ("GET", APP), Value::Null).unwrap();
    assert_eq!(reply.body["ITEM"]["VALUE"]["APP_ID"], "hdmi1");
    let body = json!({"KEYLIST": home_key()});
    assert_eq!(
        result(&room.ask(Some(&key), ("PUT", KEYS), body).unwrap()),
        "SUCCESS"
    );
    assert_eq!(room.page(), Page::Home);
    let reply = room
        .service
        .route(false, Some(&key), ("PUT", KEYS, b"["), room.now);
    assert_eq!(reply.unwrap().code, 400);
    // A phone does not notice them.
    assert_eq!(result(&room.phone(("GET", APP), Value::Null)), "SUCCESS");
}

/// From Home to the first part on the page.
const FIRST_PART: [(u64, u64); 6] = [HOME, DOWN, RIGHT, RIGHT, OK, OK];

/// The client of part `a` asks for something, and for a window to pair.
fn ask(room: &mut Room, key: &str) -> Result<Reply, Outcome> {
    room.ask(Some(key), ("GET", APP), Value::Null)
}

fn pair(room: &mut Room) -> Result<Reply, Outcome> {
    let who = json!({"DEVICE_ID": "client of a", "DEVICE_NAME": "A"});
    room.ask(None, ("PUT", "/pairing/start"), who)
}

fn restart(room: &mut Room) {
    room.service.extras = Extras::new(room.scratch.folder());
}

#[test]
fn the_owners_choice_survives_a_restart_and_an_update() {
    let mut room = with_parts();
    let key = room.service.phones.add("client of a", "A").unwrap();
    room.press(&FIRST_PART);
    room.press(&[OK]);
    let folder = room.scratch.path("lumo");
    let part = folder.join("extras/a");
    let mark = fs::read_to_string(folder.join("extras/a.off"));
    assert_eq!(mark.unwrap(), "client of a");
    // An update replaces the folder and can stop at each step, also because the power
    // goes off.
    let steps: [&dyn Fn(); 5] = [
        &|| {},
        &|| fs::remove_file(part.join("run")).unwrap(),
        &|| fs::write(part.join("extra.json"), "{").unwrap(),
        &|| fs::remove_dir_all(&part).unwrap(),
        &|| install(&folder, "a", ECHO),
    ];
    for (number, step) in steps.iter().enumerate() {
        step();
        for _ in 0..2 {
            assert_eq!(ask(&mut room, &key), Err(Outcome::Unavailable), "{number}");
            assert_eq!(pair(&mut room), Err(Outcome::Unavailable), "{number}");
            restart(&mut room);
        }
    }
    room.press(&FIRST_PART);
    room.press(&[OK]);
    for _ in 0..2 {
        assert_eq!(ask(&mut room, &key).unwrap().body["FROM"], "part");
        restart(&mut room);
    }
    assert_eq!(result(&pair(&mut room).unwrap()), "SUCCESS");
}

#[test]
fn a_client_is_no_phone_while_its_part_is_replaced() {
    let mut room = with_parts();
    let key = room.service.phones.add("client of a", "A").unwrap();
    assert_eq!(ask(&mut room, &key).unwrap().body["FROM"], "part");
    let folder = room.scratch.path("lumo");
    for file in ["run", "extra.json"] {
        fs::remove_file(folder.join("extras/a").join(file)).unwrap();
        assert_eq!(ask(&mut room, &key), Err(Outcome::Unavailable), "{file}");
    }
    install(&folder, "a", ECHO);
    assert_eq!(ask(&mut room, &key).unwrap().body["FROM"], "part");
}

#[test]
fn parts_that_do_not_fit_on_the_page_work_as_well() {
    let mut room = with_parts();
    let folder = room.scratch.path("lumo");
    for number in 0..MOST {
        install(&folder, &format!("0{number}"), RELAY);
    }
    let key = room.service.phones.add("client of a", "A").unwrap();
    assert_eq!(ask(&mut room, &key).unwrap().body["FROM"], "part");
    let rows = room.service.extras.report(room.now);
    let shown = rows.iter().any(|row| &*row.name == "Part a");
    assert_eq!((rows.len(), shown), (MOST, false));
}

#[test]
fn a_removed_part_takes_its_permission_with_it() {
    let mut room = with_parts();
    let key = room.service.phones.add("client of a", "A").unwrap();
    room.press(&FIRST_PART);
    // Remove, then Remove again on the page that asks.
    room.press(&[DOWN, OK, DOWN, OK]);
    let extras = room.scratch.path("lumo/extras");
    assert!(!extras.join("a").exists() && !extras.join("a.off").exists());
    assert!(extras.join("b").exists());
    assert_eq!(
        room.ask(Some(&key), ("GET", APP), Value::Null),
        Err(Outcome::Unpaired)
    );
    assert!(!contents(&room.scratch.path("lumo")).contains("client of a"));
    assert_eq!(room.service.launcher.screen().notice, Some(Notice::Removed));
    // Its client may pair again as an ordinary one.
    assert_eq!(result(&pair(&mut room).unwrap()), "SUCCESS");
}

#[test]
fn a_removal_that_fails_leaves_the_part_off() {
    let mut room = with_parts();
    let key = room.service.phones.add("client of a", "A").unwrap();
    let part = room.scratch.path("lumo/extras/a");
    room.press(&FIRST_PART);
    fs::set_permissions(&part, Permissions::from_mode(0o500)).unwrap();
    room.press(&[DOWN, OK, DOWN, OK]);
    fs::set_permissions(&part, Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        room.service.launcher.screen().notice,
        Some(Notice::Unchanged)
    );
    assert_eq!(
        room.ask(Some(&key), ("GET", APP), Value::Null),
        Err(Outcome::Unpaired)
    );
    restart(&mut room);
    assert!(!room.service.extras.report(room.now)[0].on);
    // Now the power goes off after the folder is gone. The rest is in nobody's way.
    fs::remove_dir_all(&part).unwrap();
    restart(&mut room);
    assert_eq!(result(&pair(&mut room).unwrap()), "SUCCESS");
}

#[test]
fn parts_come_and_go_while_the_tv_runs() {
    let mut room = Room::new();
    room.press(&[HOME, DOWN, RIGHT, RIGHT, OK]);
    assert_eq!(
        room.page(),
        Page::Guide,
        "without parts there is no page for them"
    );
    let key = room.service.phones.add("client of a", "A").unwrap();
    assert_eq!(ask(&mut room, &key).unwrap().body["FROM"], Value::Null);
    install(&room.scratch.path("lumo"), "a", ECHO);
    assert_eq!(ask(&mut room, &key).unwrap().body["FROM"], "part");
    room.press(&[HOME, UP, DOWN, RIGHT, RIGHT, OK]);
    assert_eq!(room.page(), Page::Extras);
    fs::remove_dir_all(room.scratch.path("lumo/extras/a")).unwrap();
    room.press(&[HOME]);
    assert!(room.service.launcher.screen().extras.is_none());
    assert_eq!(ask(&mut room, &key).unwrap().body["FROM"], Value::Null);
}
