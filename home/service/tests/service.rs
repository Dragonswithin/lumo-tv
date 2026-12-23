// SPDX-License-Identifier: GPL-2.0-or-later
//! Who gets which answer, Lumo Home from a phone, and what an event of the TV leads to.
//!
//! The room with the TV is in lab/room.rs. extras.rs has the tests of optional parts.
mod lab;

use lab::result;
use lab::room::{BACK, DOWN, EXIT, HOME, LOUDER, MENU, OK, RIGHT, Room};
use lab::synthetic::{INPUTS, Synthetic};
use lumo_home::fastcgi::Outcome;
use lumo_home::remote::{APP, INFO, INPUT, KEYS, LAUNCH, POWER};
use lumo_home::state::DEVICE;
use lumo_home::status::Refusal;
use lumo_home::tv::{Reply, Tv};
use lumo_home::{Notice, PIXEL_BYTES, Page};
use lumo_service::event::Event;
use lumo_service::launcher::home_key;
use lumo_service::television::POWER as TV_POWER;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::time::Duration;

const SOURCE: &str = "system/input/current_input";
const CURRENT: &str = "app/current";
const VERSION: &str =
    "/menu_native/dynamic/tv_settings/system/system_information/tv_information/version";
/// The key for the TV's own list of inputs.
const INPUTS_KEY: (u64, u64) = (7, 1);
/// Milliseconds: too short for Lumo Home to come back by itself, and always long enough.
const SOON: u64 = 2_000;
const LATER: u64 = 30_000;

fn fails(_: &mut Synthetic) -> Result<(), Refusal> {
    Err(Refusal::FAILURE)
}

fn app(kind: u64, id: &str) -> Value {
    json!({"VALUE": {"NAME_SPACE": kind, "APP_ID": id, "MESSAGE": null}})
}

#[test]
fn a_stranger_learns_only_what_the_tv_is() {
    let mut room = Room::new();
    let removed = room.service.phones.add("gone", "Gone").unwrap();
    room.service.phones.remove("gone").unwrap();
    for key in [None, Some(""), Some("0"), Some(removed.as_str())] {
        for path in [DEVICE, POWER] {
            let reply = room.ask(key, ("GET", &format!("{path}?format=json")), Value::Null);
            assert_eq!(result(&reply.unwrap()), "SUCCESS");
        }
        for request in [
            ("GET", APP),
            ("GET", INFO),
            ("PUT", LAUNCH),
            ("PUT", KEYS),
            ("GET", "/"),
        ] {
            let reply = room.ask(key, request, app(8, "hdmi2"));
            assert_eq!(reply, Err(Outcome::Unpaired), "{request:?}");
        }
        assert_eq!(
            (room.page(), room.input().as_str()),
            (Page::Closed, "hdmi1")
        );
    }
    assert!(room.service.tv.writes.is_empty() && room.service.tv.keys.is_empty());
}

#[test]
fn home_opens_on_the_screen_and_switches_the_input() {
    let mut room = Room::new();
    room.press(&[HOME]);
    assert_eq!(room.page(), Page::Home);
    assert_eq!(room.service.launcher.window.size, PIXEL_BYTES);
    assert!(
        room.service.tv.keys.is_empty(),
        "the TV must not open its own page"
    );
    room.press(&[RIGHT, OK]);
    assert_eq!(room.input(), "hdmi2");
    // Home stays until the TV itself names the new input.
    assert_eq!(room.page(), Page::Home);
    room.wait(500);
    assert_eq!(room.page(), Page::Closed);
    // Now the arrows are the TV's again.
    room.press(&[RIGHT]);
    assert_eq!(room.service.tv.keys.len(), 1);
}

#[test]
fn an_input_that_the_tv_does_not_show_is_not_claimed() {
    let mut room = Room::new();
    room.press(&[HOME, RIGHT, OK]);
    // The TV said yes, and then nothing happens.
    room.service.tv.select("hdmi1");
    for _ in 0..15 {
        room.wait(500);
        assert_eq!(room.page(), Page::Home);
    }
    room.wait(500);
    assert_eq!(room.page(), Page::Home);
    assert_eq!(
        room.service.launcher.screen().notice,
        Some(Notice::Unconfirmed)
    );
    // Nothing asks the TV any more, and Home still works.
    assert_eq!(room.service.deadline(), None);
    room.press(&[EXIT]);
    assert_eq!(room.page(), Page::Closed);
}

#[test]
fn ok_counts_only_for_what_is_on_the_screen() {
    let mut room = Room::new();
    room.press(&[HOME]);
    let key = room.key.clone();
    let mut quick = |(set, code)| {
        let key_ = json!({"CODESET": set, "CODE": code, "ACTION": "KEYPRESS"});
        let body = json!({"KEYLIST": [key_]}).to_string();
        let request = ("PUT", KEYS, body.as_bytes());
        room.service
            .route(false, Some(&key), request, room.now)
            .unwrap();
        room.draw();
    };
    // Both keys come before the window has the picture with the new choice.
    quick(RIGHT);
    quick(OK);
    assert_eq!(room.input(), "hdmi1");
    room.after();
    room.press(&[OK]);
    assert_eq!(room.input(), "hdmi2");
}

#[test]
fn the_signal_page_shows_what_is_true_when_it_opens() {
    let mut room = Room::new();
    room.press(&[HOME, DOWN]);
    let information = "system/displayInfo";
    room.service.tv.set(
        information,
        json!({"CONTENT_FORMAT": 0, "HAS_SIGNAL": false}),
    );
    let asked = |room: &Room| {
        room.service
            .launcher
            .screen()
            .input
            .unwrap()
            .video
            .is_some()
    };
    let before = asked(&room);
    room.press(&[OK]);
    assert_eq!(room.page(), Page::Signal);
    assert!(!asked(&room), "it was {before} when Home opened");
    room.press(&[BACK]);
    assert_eq!(room.page(), Page::Home);
}

/// The TV draws its menus below Lumo's window.
#[test]
fn home_makes_room_for_everything_else() {
    let mut room = Room::new();
    for key in [MENU, (7, 1), (6, 0)] {
        room.press(&[HOME, key]);
        assert_eq!(room.page(), Page::Closed, "{key:?}");
    }
    assert_eq!(room.service.tv.keys.len(), 3);
    room.press(&[HOME, LOUDER]);
    assert_eq!(room.page(), Page::Home, "the volume is only a small bar");
    assert_eq!(room.service.tv.keys.len(), 4);
    let reply = room.phone(("PUT", LAUNCH), app(8, "hdmi9"));
    assert_eq!(result(&reply), "APP_NOT_FOUND");
    assert_eq!(room.page(), Page::Home, "nothing has changed");
    room.phone(("PUT", LAUNCH), app(2, "10"));
    assert_eq!((room.page(), room.input().as_str()), (Page::Closed, "cast"));
    room.press(&[HOME]);
    let current = room.phone(("GET", INPUT), Value::Null).body["ITEMS"][0].clone();
    let change = json!({"REQUEST": "MODIFY", "VALUE": "HDMI-3", "HASHVAL": current["HASHVAL"]});
    assert_eq!(result(&room.phone(("PUT", INPUT), change)), "SUCCESS");
    assert_eq!(
        (room.page(), room.input().as_str()),
        (Page::Closed, "hdmi3")
    );
}

#[test]
fn home_opens_only_on_a_tv_that_is_on() {
    let mut room = Room::new();
    room.service.tv.set(TV_POWER, 0.into());
    room.press(&[HOME]);
    assert_eq!((room.page(), room.service.tv.keys.len()), (Page::Closed, 1));
    // While it turns itself off, it does not even answer the question.
    let refused = Err(Refusal::FAILURE);
    room.service.tv.values.insert(TV_POWER.to_owned(), refused);
    room.press(&[HOME]);
    assert_eq!((room.page(), room.service.tv.keys.len()), (Page::Closed, 2));
    room.service.tv.set(TV_POWER, 1.into());
    room.press(&[HOME]);
    assert_eq!((room.page(), room.service.tv.keys.len()), (Page::Home, 2));
}

#[test]
fn the_home_key_of_the_tvs_own_remote_opens_and_closes() {
    let mut room = Room::new();
    room.event(Event::Home);
    assert_eq!(room.page(), Page::Home);
    room.event(Event::Home);
    assert_eq!(room.page(), Page::Closed);
    assert!(room.returned().is_empty());
    let keys = json!([{"CODESET": 4, "CODE": 17, "ACTION": "KEYPRESS"}]);
    room.event(Event::Keys(keys.clone()));
    assert_eq!(room.returned(), [&keys]);
}

/// If the TV had the key, it would hide its input and ask Lumo for VIZIO's home page.
#[test]
fn without_a_window_the_home_key_does_nothing() {
    let mut room = Room::new();
    room.press(&[HOME]);
    room.service.launcher.window.broken = true;
    room.press(&[RIGHT]);
    // Nobody can see what a key does now.
    assert_eq!(room.page(), Page::Closed);
    room.service.launcher.window.resting = true;
    room.press(&[HOME]);
    room.event(Event::Home);
    assert_eq!(room.page(), Page::Closed);
    assert!(room.service.tv.keys.is_empty() && room.returned().is_empty());
}

#[test]
fn a_window_that_is_late_counts_as_broken() {
    let mut room = Room::new();
    let key = room.key.clone();
    let body = json!({"KEYLIST": home_key()}).to_string();
    let request = ("PUT", KEYS, body.as_bytes());
    room.service
        .route(false, Some(&key), request, room.now)
        .unwrap();
    assert!(room.draw());
    let due = room.service.deadline().unwrap();
    room.now = due;
    room.service.expire(due);
    assert_eq!(room.page(), Page::Closed);
}

#[test]
fn apps_that_the_tv_wants_to_open() {
    let mut room = Room::new();
    room.press(&[HOME]);
    room.event(Event::Open(app(2, "10")["VALUE"].clone()));
    assert_eq!((room.page(), room.input().as_str()), (Page::Closed, "cast"));
    let opened = |room: &Room| {
        let writes = room.service.tv.writes.iter();
        writes.filter(|write| write.0 == "app/launch").count()
    };
    assert_eq!(opened(&room), 1);
    // The app is in front, and the button of one that nobody knows does not end it.
    room.event(Event::Open(app(4, "99999")["VALUE"].clone()));
    assert_eq!((room.page(), opened(&room)), (Page::Home, 1));
    assert!(room.service.tv.writes.iter().all(|write| write.0 != SOURCE));
    room.press(&[EXIT]);
    assert_eq!(room.page(), Page::Closed);
    // Now terms are missing that nobody has accepted.
    room.service
        .tv
        .set("tv_settings/cast/tos_accepted", "FALSE".into());
    room.event(Event::Open(app(2, "10")["VALUE"].clone()));
    assert_eq!((room.page(), opened(&room)), (Page::Home, 1));
}

/// The TV hides the picture and the sound of its input for the app.
#[test]
fn home_makes_smartcast_the_input_in_place_of_an_app() {
    for wanted in [app(4, "99999"), app(2, "2"), app(0, "1"), Value::Null] {
        let mut room = Room::new();
        // It does not matter whether the owner has taken it off the list of inputs.
        let listed = json!({"CNAME": "cast", "VALUE": wanted.is_null()});
        let tv = &mut room.service.tv;
        tv.write("system/input/visible", "T_VALUE_V1", &listed)
            .unwrap();
        room.event(Event::Open(wanted["VALUE"].clone()));
        assert_eq!((room.page(), room.input().as_str()), (Page::Home, "cast"));
        // The TV asks for VIZIO's home page because of that.
        room.event(Event::Open(app(2, "1")["VALUE"].clone()));
        room.event(Event::Screen);
        room.press(&[EXIT]);
        assert_eq!(room.page(), Page::Home);
        let writes = room.service.tv.writes.iter();
        assert_eq!(writes.filter(|write| write.0 == SOURCE).count(), 1);
        room.press(&[OK]);
        room.wait(1_000);
        assert_eq!(
            (room.page(), room.input().as_str()),
            (Page::Closed, "hdmi1")
        );
    }
    // Someone has chosen SmartCast already, so Lumo does not choose it a second time.
    for home in [app(2, "1"), app(4, "1")] {
        let mut room = Room::new();
        room.event(Event::Open(home["VALUE"].clone()));
        assert_eq!((room.page(), room.input().as_str()), (Page::Home, "hdmi1"));
    }
}

#[test]
fn home_follows_the_tv() {
    let mut room = Room::new();
    room.event(Event::Screen);
    assert_eq!(room.page(), Page::Closed);
    for change in [|| Event::Screen, || Event::Missed] {
        room.press(&[HOME]);
        room.event(change());
        assert_eq!(room.page(), Page::Home, "it is still the same input");
        let next = if room.input() == "hdmi1" {
            "hdmi4"
        } else {
            "hdmi1"
        };
        room.service.tv.select(next);
        room.event(change());
        assert_eq!(room.page(), Page::Closed);
    }
    for dark in [Event::Menu(true), Event::Power(false)] {
        room.press(&[HOME]);
        room.event(Event::Power(true));
        assert_eq!(room.page(), Page::Home);
        room.event(dark);
        assert_eq!(room.page(), Page::Closed);
        // An input is behind it, so it stays away.
        room.event(Event::Menu(false));
        room.wait(LATER);
        assert_eq!(room.page(), Page::Closed);
    }
    assert_eq!(room.service.deadline(), None);
    // Someone has opened Home above the TV's menu, and that goes away.
    room.event(Event::Menu(true));
    room.press(&[HOME]);
    room.event(Event::Menu(false));
    assert_eq!(room.page(), Page::Home);
}

/// A room whose TV has SmartCast as its input and no app open, so it shows nothing.
fn empty() -> Room {
    let mut room = Room::new();
    // A phone has chosen that input. The TV first asks for the original's home page and
    // then changes its input.
    room.event(Event::Open(app(4, "1")["VALUE"].clone()));
    assert_eq!(room.page(), Page::Home);
    room.service.tv.select("cast");
    room.event(Event::Screen);
    assert_eq!(room.page(), Page::Home);
    room
}

#[test]
fn home_stays_if_there_is_nothing_behind_it() {
    let mut room = empty();
    room.press(&[EXIT]);
    assert_eq!(room.page(), Page::Home);
    room.press(&[DOWN, OK]);
    assert_eq!(room.page(), Page::Signal);
    room.press(&[EXIT]);
    assert_eq!(room.page(), Page::Home);
    // The TV's own remote cannot do anything in Lumo Home. Its Home key gives the TV's
    // list of inputs a chance.
    room.event(Event::Home);
    room.wait(SOON);
    assert_eq!(room.page(), Page::Closed);
    room.wait(LATER);
    assert_eq!(room.page(), Page::Home);
    // Its window breaks and has to rest. After that, Home comes back by itself.
    room.service.launcher.window.broken = true;
    room.press(&[RIGHT]);
    assert_eq!(room.page(), Page::Closed);
    room.service.launcher.window.broken = false;
    room.service.launcher.window.resting = true;
    room.wait(LATER);
    assert_eq!(room.page(), Page::Closed);
    room.service.launcher.window.resting = false;
    room.wait(LATER);
    assert_eq!(room.page(), Page::Home);
}

/// The TV tells each change once. If a question about it fails, Lumo asks again.
#[test]
fn a_failed_question_does_not_leave_the_wrong_picture() {
    const AGAIN: u64 = 4_000;
    // It is time for Home to come back by itself.
    for question in [TV_POWER, INPUTS, CURRENT] {
        let mut room = empty();
        room.event(Event::Home);
        room.service.tv.next = Some((question, fails));
        room.wait(LATER);
        assert_eq!(room.page(), Page::Closed, "{question}");
        room.wait(AGAIN);
        assert_eq!(room.page(), Page::Home, "{question}");
    }
    // Home closes above an input, because SmartCast is the new one.
    let mut room = Room::new();
    room.press(&[HOME]);
    room.service.tv.select("cast");
    room.service.tv.next = Some((CURRENT, fails));
    room.event(Event::Screen);
    room.wait(AGAIN);
    assert_eq!(room.page(), Page::Home);
    // An app starts behind Home.
    room.service.tv.set(CURRENT, app(0, "1")["VALUE"].clone());
    room.service.tv.next = Some((CURRENT, fails));
    room.event(Event::Screen);
    assert_eq!(room.page(), Page::Home);
    room.wait(AGAIN);
    assert_eq!(room.page(), Page::Closed);
    // Another one follows. Nobody knows that when Home opens, and it does not close later.
    room.service.tv.set(CURRENT, app(0, "2")["VALUE"].clone());
    room.service.tv.next = Some((CURRENT, fails));
    room.press(&[HOME]);
    for _ in 0..2 {
        room.wait(AGAIN);
        room.event(Event::Screen);
        assert_eq!(room.page(), Page::Home);
    }
    // The TV has hidden its input for an app, and it would stay black.
    let mut room = Room::new();
    room.service.tv.next = Some((INPUTS, fails));
    room.event(Event::Open(app(4, "99999")["VALUE"].clone()));
    assert_eq!((room.page(), room.input().as_str()), (Page::Home, "cast"));
}

/// Something else comes up while Home opens, or while it waits for an input.
#[test]
fn home_sees_an_app_that_comes_in_between() {
    fn film(tv: &mut Synthetic) -> Result<(), Refusal> {
        tv.write("app/launch", "", &app(0, "1")["VALUE"])
    }
    let mut room = empty();
    room.event(Event::Home);
    // Home asks for the version among other things, after it has seen that there is nothing.
    let version = VERSION.trim_start_matches("/menu_native/dynamic/");
    room.service.tv.next = Some((version, film));
    room.wait(LATER);
    assert_eq!(room.page(), Page::Home);
    room.event(Event::Screen);
    assert_eq!(room.page(), Page::Closed);
    // The next look follows half a second after the end of the last one. If that has taken long,
    // none is due when the time for the input is over. Here the clock of the room is late for that.
    for late in [0, 10] {
        let mut room = Room::new();
        room.now -= Duration::from_secs(late);
        room.press(&[HOME, RIGHT, OK]);
        film(&mut room.service.tv).unwrap();
        room.event(Event::Screen);
        // The input can still come, so Home gives it its time.
        room.wait(500);
        assert_eq!(room.page(), Page::Home);
        for _ in 0..16 {
            room.wait(500);
        }
        assert_eq!(room.page(), Page::Closed, "{late}");
    }
}

/// The TV has one connection for picture and sound. An input that keeps it while Home is
/// there for SmartCast is black when someone goes back to it.
#[test]
fn home_takes_the_connection_if_there_is_nothing_behind_it() {
    let taken = |room: &Room| room.service.launcher.window.taken;
    let mut room = empty();
    assert_eq!(taken(&room), 1);
    room.press(&[RIGHT, DOWN, OK, BACK]);
    room.wait(LATER);
    assert_eq!(taken(&room), 1, "once is enough");
    room.service.tv.select("hdmi1");
    room.event(Event::Screen);
    room.press(&[HOME, RIGHT, DOWN, OK, EXIT]);
    assert_eq!((room.page(), taken(&room)), (Page::Closed, 1));
    // The picture comes first, also after a phone's key.
    let mut room = Room::new();
    room.service.tv.select("cast");
    room.press(&[HOME]);
    assert_eq!((room.page(), taken(&room)), (Page::Home, 1));
    // An app that Lumo cannot open leads to SmartCast, too.
    let mut room = Room::new();
    room.event(Event::Open(app(4, "99999")["VALUE"].clone()));
    assert_eq!((room.page(), taken(&room)), (Page::Home, 1));
    // Someone chooses an input while the first picture is still on its way.
    let mut room = Room::new();
    room.service.tv.select("cast");
    let event = Event::Open(app(4, "1")["VALUE"].clone());
    room.service.event(event, room.now);
    assert!(room.draw());
    room.service.tv.select("hdmi2");
    room.after();
    assert_eq!((room.page(), taken(&room)), (Page::Home, 0));
    room.event(Event::Screen);
    assert_eq!((room.page(), taken(&room)), (Page::Closed, 0));
}

#[test]
fn a_failed_question_only_delays_the_connection() {
    let taken = |room: &Room| room.service.launcher.window.taken;
    // It fails when Home opens.
    let mut room = empty();
    room.event(Event::Home);
    room.service.tv.next = Some((CURRENT, fails));
    room.press(&[HOME]);
    assert_eq!((room.page(), taken(&room)), (Page::Home, 2));
    // It fails once the picture is there.
    let mut room = Room::new();
    room.service.tv.select("cast");
    room.service.event(Event::Home, room.now);
    assert!(room.draw());
    room.service.tv.next = Some((CURRENT, fails));
    room.after();
    assert_eq!((room.page(), taken(&room)), (Page::Home, 0));
    room.wait(4_000);
    assert_eq!((room.page(), taken(&room)), (Page::Home, 1));
}

#[test]
fn home_comes_back_if_the_window_fails_with_the_connection() {
    let mut room = Room::new();
    room.service.tv.select("cast");
    let event = Event::Open(app(4, "1")["VALUE"].clone());
    room.service.event(event, room.now);
    assert!(room.draw());
    room.service.launcher.receipt(room.now);
    assert_eq!(room.page(), Page::Home);
    // The picture was fine, and what comes next is not.
    room.service.launcher.window.broken = true;
    room.service.expire(room.now);
    assert_eq!(room.page(), Page::Closed);
    room.service.launcher.window.broken = false;
    room.wait(LATER);
    assert_eq!(room.page(), Page::Home);
}

/// The TV draws its menu and a PIN below Lumo's window.
#[test]
fn home_comes_back_after_something_of_the_tvs_own() {
    let mut room = empty();
    room.press(&[MENU]);
    assert_eq!(room.page(), Page::Closed);
    room.event(Event::Menu(true));
    room.wait(LATER);
    assert_eq!(room.page(), Page::Closed, "the owner is still in the menu");
    // Nothing is due before the menu closes, or the manager would never rest.
    assert_eq!(room.service.deadline(), None);
    room.press(&[EXIT]);
    assert_eq!(room.page(), Page::Closed);
    room.event(Event::Menu(false));
    assert_eq!(room.page(), Page::Home);
    // The TV never tells that its list of inputs is gone. Exit says it as well.
    for out in [&[][..], &[EXIT], &[BACK]] {
        room.press(&[INPUTS_KEY]);
        room.wait(10_000);
        room.press(out);
        room.wait(SOON);
        assert_eq!(room.page(), Page::Closed);
        room.wait(if out.is_empty() { LATER } else { SOON });
        assert_eq!(room.page(), Page::Home);
    }
    // The event about a closed menu can get lost.
    room.event(Event::Menu(true));
    room.event(Event::Missed);
    room.wait(LATER);
    assert_eq!(room.page(), Page::Home);
    let who = json!({"DEVICE_ID": "new", "DEVICE_NAME": "New"});
    for cancelled in [true, false] {
        let started = room.ask(None, ("PUT", "/pairing/start"), who.clone());
        assert_eq!(result(&started.unwrap()), "SUCCESS");
        room.wait(LATER);
        assert_eq!(room.page(), Page::Closed, "the PIN is still there");
        if cancelled {
            let done = room.ask(None, ("PUT", "/pairing/cancel"), who.clone());
            assert_eq!(result(&done.unwrap()), "SUCCESS");
        } else {
            room.wait(120_000);
        }
        assert_eq!(room.page(), Page::Home);
    }
}

#[test]
fn home_makes_way_for_an_app_and_comes_back_after_it() {
    let mut room = empty();
    // Something is cast to the TV, and later something else.
    for film in ["1", "2"] {
        let film = app(0, film)["VALUE"].clone();
        room.service.tv.set("app/current", film);
        room.event(Event::Screen);
        assert_eq!(room.page(), Page::Closed);
        room.press(&[HOME]);
        room.event(Event::Screen);
        assert_eq!(room.page(), Page::Home, "it is still the same app");
    }
    room.press(&[EXIT]);
    room.wait(LATER);
    assert_eq!(room.page(), Page::Closed);
    // The app ends by itself. Another one may follow, and the last event counts.
    room.service.tv.set("app/current", Value::Null);
    for _ in 0..3 {
        room.event(Event::Screen);
        room.wait(SOON);
        assert_eq!(room.page(), Page::Closed);
    }
    room.wait(LATER);
    assert_eq!(room.page(), Page::Home);
    // A phone opens one. The TV takes it, but it takes a while, and then it fails. Just before,
    // the phone may have chosen an input that has not come yet.
    let mut changing = Room::new();
    changing.press(&[HOME, RIGHT, OK]);
    for mut room in [room, changing] {
        let opened = room.phone(("PUT", LAUNCH), app(2, "10"));
        assert_eq!(result(&opened), "SUCCESS");
        room.service.tv.set("app/current", Value::Null);
        room.event(Event::Screen);
        // Lumo has given up the input by now, but not the app.
        room.wait(9_000);
        assert_eq!(room.page(), Page::Closed);
        room.wait(LATER);
        assert_eq!(room.page(), Page::Home);
    }
}

/// The TV wakes up with nothing on its screen, and does not say which app it wants.
#[test]
fn home_opens_on_a_tv_that_wakes_up_empty() {
    let mut room = empty();
    // The TV's menu goes with the light. Nobody says so.
    room.event(Event::Menu(true));
    room.service.tv.set(TV_POWER, 0.into());
    room.event(Event::Power(false));
    room.wait(LATER);
    room.event(Event::Screen);
    room.wait(LATER);
    assert_eq!(room.page(), Page::Closed, "it is dark");
    room.service.tv.set(TV_POWER, 1.into());
    room.event(Event::Power(true));
    room.wait(SOON);
    assert_eq!(room.page(), Page::Closed);
    room.wait(LATER);
    assert_eq!(room.page(), Page::Home);
}

#[test]
fn the_pin_is_never_below_lumos_window() {
    let mut room = Room::new();
    room.press(&[HOME]);
    let who = json!({"DEVICE_ID": "new", "DEVICE_NAME": "New"});
    let wrong = room.ask(None, ("PUT", "/pairing/start"), json!({"DEVICE_ID": "new"}));
    assert_eq!(result(&wrong.unwrap()), "INVALID_PARAMETER");
    assert_eq!(room.page(), Page::Home);
    let started = room
        .ask(None, ("PUT", "/pairing/start"), who.clone())
        .unwrap();
    assert_eq!((result(&started), room.page()), ("SUCCESS", Page::Closed));
    let (path, _, pin) = room.service.tv.writes.last().unwrap().clone();
    assert_eq!(path, "pairing/start");
    let mut body = started.body["ITEM"].clone();
    body["DEVICE_ID"] = "new".into();
    body["RESPONSE_VALUE"] = pin;
    let paired = room.ask(None, ("PUT", "/pairing/pair"), body).unwrap();
    let key = paired.body["ITEM"]["AUTH_TOKEN"].as_str().unwrap();
    let reply = room.ask(Some(key), ("GET", APP), Value::Null);
    assert_eq!(result(&reply.unwrap()), "SUCCESS");
}

#[test]
fn a_phone_sees_and_removes_the_paired_phones() {
    let mut room = Room::new();
    let key = room.service.phones.add("tablet", "Tablet").unwrap();
    let settings = "/menu_native/dynamic/tv_settings/system/mobile_devices";
    let listed = room.phone(("GET", &format!("{settings}/paired_devices")), Value::Null);
    let phones = json!([{"DEVICE ID": "phone", "DEVICE NAME": "Phone"},
                        {"DEVICE ID": "tablet", "DEVICE NAME": "Tablet"}]);
    assert_eq!(listed.body["ITEMS"][0]["VALUE"], phones);
    let path = format!("{settings}/delete_paired_device");
    let entry = room.phone(("GET", &path), Value::Null).body["ITEMS"][0].clone();
    for (id, expected) in [("nobody", "VALUE_OUT_OF_RANGE"), ("tablet", "SUCCESS")] {
        let hash = entry["HASHVAL"].clone();
        let body = json!({"REQUEST": "ACTION", "VALUE": id, "HASHVAL": hash});
        assert_eq!(result(&room.phone(("PUT", &path), body)), expected);
    }
    let reply = room.ask(Some(&key), ("GET", APP), Value::Null);
    assert_eq!(reply, Err(Outcome::Unpaired));
}

/// A request from the TV's own address.
fn local(room: &mut Room, key: Option<&str>, method: &str, uri: &str) -> Result<Reply, Outcome> {
    room.service.route(true, key, (method, uri, b""), room.now)
}

#[test]
fn a_program_of_the_tv_signs_in_with_the_word_in_its_file() {
    let mut room = Room::new();
    let file = room.scratch.path("word");
    assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o640);
    let word = fs::read_to_string(file).unwrap();
    // These programs put the whole file into an address, so it must not end with a line.
    assert!(word.len() == 10 && word.starts_with('C'));
    assert!(word.bytes().all(|letter| letter.is_ascii_alphanumeric()));
    let sign_in = |word: &str| format!("/pairing/getSessionAuthToken?CRED={word}");
    for (uri, expected) in [
        ("/pairing/getSessionAuthToken".to_owned(), "FAILURE"),
        (sign_in("Cxxxxxxxxx"), "INVALID_PARAMETER"),
        (sign_in(""), "INVALID_PARAMETER"),
    ] {
        assert_eq!(
            result(&local(&mut room, None, "GET", &uri).unwrap()),
            expected
        );
    }
    let reply = local(&mut room, None, "GET", &sign_in(&word)).unwrap();
    let key = reply.body["ITEM"]["SESSION"].as_str().unwrap().to_owned();
    assert!(key.len() == 10 && key.starts_with('Q'));
    for path in [VERSION, DEVICE, POWER] {
        let reply = local(&mut room, Some(&key), "GET", &format!("{path}?format=json"));
        assert_eq!(result(&reply.unwrap()), "SUCCESS", "{path}");
    }
    // Without an answer, the TV would be announced as one whose first setup is not done.
    let setup = r#"{"CS":"ALL_SET"}"#;
    room.service.tv.set("oobe/currentstate", setup.into());
    let reply = local(
        &mut room,
        Some(&key),
        "GET",
        "/oobe/currentstate?format=json",
    )
    .unwrap();
    assert_eq!(
        reply.body["ITEM"],
        json!({"TYPE": "T_STRING_V1", "VALUE": setup})
    );
    let reply = local(&mut room, Some(&key), "GET", "/uli/update_status").unwrap();
    assert_eq!(
        (result(&reply), reply.body.get("ITEM")),
        ("URI_NOT_FOUND", None)
    );
    // It opens nothing else, not even what a paired phone may do.
    for (method, path) in [
        ("GET", APP),
        ("PUT", LAUNCH),
        ("PUT", KEYS),
        ("PUT", VERSION),
        ("GET", INFO),
        ("PUT", "/oobe/currentstate"),
        ("GET", "/system/tvad_id"),
    ] {
        let reply = local(&mut room, Some(&key), method, path).unwrap();
        assert_eq!(result(&reply), "URI_NOT_FOUND", "{method} {path}");
    }
    let out = local(
        &mut room,
        Some(&key),
        "GET",
        "/pairing/deleteSessionAuthToken",
    );
    assert_eq!(result(&out.unwrap()), "SUCCESS");
    assert_eq!(
        result(&local(&mut room, Some(&key), "GET", VERSION).unwrap()),
        "SUCCESS"
    );
    // Without that key it is a stranger, and with a phone's key a phone.
    assert_eq!(
        local(&mut room, None, "GET", VERSION),
        Err(Outcome::Unpaired)
    );
    let phone = room.key.clone();
    assert_eq!(
        result(&local(&mut room, Some(&phone), "GET", APP).unwrap()),
        "SUCCESS"
    );
    // Nobody else in the home can use the word or the key.
    let asked = room.ask(None, ("GET", &sign_in(&word)), Value::Null);
    assert_eq!(asked, Err(Outcome::Unpaired));
    let asked = room.ask(Some(&key), ("GET", VERSION), Value::Null);
    assert_eq!(asked, Err(Outcome::Unpaired));
}

#[test]
fn what_the_tv_tells_its_manager() {
    let read = |event: Value| Event::read(event.to_string().as_bytes());
    let key = |set: u64, code: u64, action: &str| {
        let keys = json!([{"CODESET": set, "CODE": code, "ACTION": action}]);
        read(json!({"URI": "key_command", "VALUE": {"KEYLIST": keys}}))
    };
    assert_eq!(key(4, 15, "KEYPRESS"), Some(Event::Home));
    assert_eq!(key(4, 15, "KEYDOWN"), Some(Event::Home));
    assert_eq!(key(4, 15, "KEYUP"), None);
    let other = json!([{"CODESET": 4, "CODE": 17, "ACTION": "KEYUP"}]);
    assert_eq!(key(4, 17, "KEYUP"), Some(Event::Keys(other)));
    let value = json!({"NAME_SPACE": 4, "APP_ID": "1", "MESSAGE": null});
    let launch = json!({"TYPE": "PUT", "URI": "app/launch", "VALUE": value});
    assert_eq!(read(launch), Some(Event::Open(value)));
    let changed = |path: &str| read(json!({"URI": path, "VALUE": null})).unwrap();
    assert_eq!(
        ["app/current", INPUTS, SOURCE].map(changed),
        [(); 3].map(|()| Event::Screen)
    );
    // The TV puts a comma after this value.
    let power = |value: u8| {
        let text = format!("{{\n\"URI\": \"{TV_POWER}\", \"VALUE\": {value}, \n}}");
        Event::read(text.as_bytes()).unwrap()
    };
    assert_eq!([0, 1, 2].map(power), [false, true, false].map(Event::Power));
    let menu =
        |value: u8| read(json!({"TYPE": "EVENT", "URI": "system_menu/enabled", "VALUE": value}));
    assert_eq!(
        [menu(1), menu(0)],
        [true, false].map(|open| Some(Event::Menu(open)))
    );
    for nothing in [
        "",
        "}",
        ",}",
        "[]",
        "null",
        r#"{"URI":7}"#,
        r#"{"URI":"key_command"}"#,
        r#"{"URI":"app/current",,}"#,
        r#"{"URI":"app/current","#,
    ] {
        assert_eq!(Event::read(nothing.as_bytes()), None, "{nothing}");
    }
    assert_eq!(
        read(json!({"URI": "key_command", "VALUE": {"KEYLIST": []}})),
        None
    );
    assert_eq!(
        read(json!({"URI": "tv_settings/audio/volume", "VALUE": 3})),
        None
    );
}
