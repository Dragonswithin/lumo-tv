// SPDX-License-Identifier: GPL-2.0-or-later
//! home/service/src/picture.rs in a room with a synthetic TV (lab/room.rs).
//!
//! home/tests/low_latency.rs asks which pictures need Game Low Latency. Here the question is
//! when Lumo looks, and that it keeps its hands off everything else.
mod lab;

use lab::room::Room;
use lumo_home::status::Refusal;
use lumo_home::tv::COLOR;
use lumo_service::event::Event;
use serde_json::{Value, json};

const GAME: &str = "tv_settings/picture/more_picture/game_low_latency";
const MODE: &str = "tv_settings/picture/picture_mode";

/// The codes of the keys, all in set 3 except for the last one, Volume Up.
const LEFT: (u8, u8) = (3, 1);
const OK: (u8, u8) = (3, 2);
const RIGHT: (u8, u8) = (3, 7);
const OTHERS: [(u8, u8); 5] = [(3, 0), (3, 8), (4, 0), (4, 8), (5, 1)];

/// A PC on HDMI-2 in a picture mode of the owner's that was made from Computer.
fn room(latency: &str) -> Room {
    let mut room = Room::new();
    let tv = &mut room.service.tv;
    tv.select("hdmi2");
    tv.set(COLOR, json!({"FULL_COLOR": true, "COMPUTER": true}));
    tv.set(GAME, latency.into());
    room
}

fn latency(room: &Room) -> Value {
    room.service.tv.values[GAME].clone().unwrap().value
}

/// What the TV sends, letter by letter.
fn told(mode: u8) -> Event {
    let text = format!(r#"{{"TYPE":"T_VALUE_V1","URI":"{MODE}","VALUE":{mode}}}"#);
    Event::read(text.as_bytes()).unwrap()
}

/// The same for a key that the TV has used itself.
fn pressed((set, code): (u8, u8)) -> Option<Event> {
    let key = format!(r#"{{"CODESET":{set}, "CODE":{code},"ACTION":0}}"#);
    let text = format!(r#"{{"URI": "ir_command", "VALUE": {{"IR":"0x100009","KEY":{key}}}}}"#);
    Event::read(text.as_bytes())
}

#[test]
fn a_new_picture_mode_cannot_break_the_picture() {
    let mut room = room("Off");
    room.event(told(7));
    assert!(room.service.tv.writes.is_empty(), "the TV is not there yet");
    room.wait(900);
    assert!(room.service.tv.writes.is_empty());
    room.wait(100);
    assert_eq!(latency(&room), "On");
    // The second look finds everything in order, and then there is nothing left to do.
    room.wait(3_000);
    assert_eq!(room.service.tv.writes.len(), 1);
    assert_eq!(room.service.picture.deadline(), None);
}

/// The TV's menu does not know that it should not offer the setting.
#[test]
fn the_tvs_own_menu_cannot_break_the_picture() {
    for key in [LEFT, OK, RIGHT] {
        let mut room = room("On");
        room.event(pressed(key).unwrap());
        room.service.tv.set(GAME, "Off".into());
        room.wait(1_000);
        assert_eq!(latency(&room), "On", "{key:?}");
        room.wait(3_000);
        assert_eq!(room.service.tv.writes.len(), 1, "{key:?}");
    }
}

/// Up and Down, Back and Menu, and the volume. Nobody has to ask the TV after these.
#[test]
fn a_key_that_changes_no_setting_is_no_reason_to_look() {
    assert_eq!(OTHERS.map(pressed), [const { None }; OTHERS.len()]);
}

#[test]
fn a_tv_that_takes_its_time_is_seen_as_well() {
    let mut room = room("On");
    room.event(told(7));
    room.wait(1_000);
    // Only now the new mode brings its own value.
    room.service.tv.set(GAME, "Off".into());
    room.wait(2_900);
    assert_eq!(latency(&room), "Off");
    room.wait(100);
    assert_eq!(latency(&room), "On");
}

/// Two modes in a row count from the last one.
#[test]
fn the_last_picture_mode_counts() {
    let mut room = room("Off");
    room.event(told(6));
    room.wait(900);
    room.event(told(7));
    room.wait(900);
    assert_eq!(latency(&room), "Off");
    room.wait(100);
    assert_eq!(latency(&room), "On");
}

#[test]
fn a_change_that_nobody_has_heard_of_counts_too() {
    let mut room = room("Off");
    room.event(Event::Missed);
    room.wait(1_000);
    assert_eq!(latency(&room), "On");
}

#[test]
fn nothing_happens_where_the_picture_is_whole() {
    let full = json!({"FULL_COLOR": true, "COMPUTER": true});
    for (input, color) in [
        ("hdmi5", Ok(full.clone())),
        ("cast", Ok(full)),
        ("hdmi2", Ok(json!({"FULL_COLOR": false, "COMPUTER": true}))),
        ("hdmi2", Ok(json!({"FULL_COLOR": true, "COMPUTER": false}))),
        ("hdmi2", Err(Refusal::FAILURE)),
    ] {
        let mut room = room("Off");
        let tv = &mut room.service.tv;
        tv.select(input);
        let reading = color.clone().map(Into::into);
        tv.values.insert(COLOR.to_owned(), reading);
        for event in [told(7), pressed(RIGHT).unwrap()] {
            room.event(event);
            for _ in 0..5 {
                room.wait(1_000);
            }
        }
        assert!(room.service.tv.writes.is_empty(), "{input} {color:?}");
        assert_eq!(latency(&room), "Off", "{input} {color:?}");
    }
}

/// Lumo only looks when something may have changed. It never watches the TV.
#[test]
fn without_a_reason_nobody_looks() {
    let mut room = room("Off");
    room.event(Event::Screen);
    assert_eq!(room.service.picture.deadline(), None);
    room.wait(10_000);
    assert_eq!(latency(&room), "Off");
}
