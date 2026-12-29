// SPDX-License-Identifier: GPL-2.0-or-later
#[path = "support/capacity.rs"]
mod capacity;
mod common;

use common::{Room, catalog};
use lumo_base::canvas::Canvas;
use lumo_base::cec::Say;
use lumo_base::guest::Reply;
use lumo_base::input::{Card, Input};
use lumo_base::keys::{Button, Key};
use lumo_base::settings::general::{HUB, PHONE_CONTROL};
use lumo_base::tv::Order;
use lumo_base::view::View;
use lumo_hub::Hub;
use lumo_hub::library::Library;
use lumo_hub::package::{MAX_APPS, MAX_BYTES};
use serde_json::{Value, json};
use std::fs;
use std::time::Duration;

fn hdmi(n: u8) -> Input {
    Input::hdmi(n).unwrap()
}

#[test]
fn watch_uses_local_names_and_only_repaints_the_changed_signal() {
    use lumo_base::format::{Format, Heard};

    let mut room = Room::new("watch-signal");
    let original = room.tv.signal();
    room.push("home");
    let ask = room.tv.asks().pop().unwrap();
    assert!(!ask.order.line().contains("Console"));
    let answer = room.reply(ask);
    assert!(!answer.lines.as_ref().unwrap().join("").contains("Console"));
    room.tv.hear_guest(&answer, room.now);
    room.show();
    room.at("watch", "return");
    let home = room.frame();
    let watch = home.hub.as_ref().unwrap();
    assert_eq!(watch.page.about, "Console");
    assert_eq!(watch.signal.as_deref(), Some("1080p 60  ·  No sound"));
    let mut view = View::new();
    let mut canvas = Canvas::new();
    assert_eq!(view.draw(&mut canvas, &home, room.now), None);
    canvas.take_changes();
    let stereo = Heard {
        format: Format::Stereo,
        leaves: Format::Stereo,
    };
    for (signal, sound, text) in [
        (original, Some(stereo), "1080p 60  ·  Stereo"),
        (None, None, "No picture  ·  No sound"),
        (original, None, "1080p 60  ·  No sound"),
    ] {
        room.tv.picture(signal, room.now);
        room.tv.hears(sound);
        room.show();
        room.at("watch", "return");
        let frame = room.frame();
        assert_eq!(frame.hub.as_ref().unwrap().signal.as_deref(), Some(text));
        assert_eq!(view.draw(&mut canvas, &frame, room.now), None);
        let touched = canvas.take_changes().size();
        assert!((1..80_000).contains(&touched), "{touched}");
        let mut fresh = Canvas::new();
        View::new().draw(&mut fresh, &frame, room.now);
        assert!(canvas.pixels() == fresh.pixels());
        assert_eq!(view.draw(&mut canvas, &frame, room.now), None);
        assert_eq!(canvas.take_changes().size(), 0);
    }
    room.tv.picture(None, room.now);
    room.keys("right ok");
    room.at("signal", "back");
    assert_eq!(
        room.frame().hub.unwrap().signal.as_deref(),
        Some("No picture  ·  No sound")
    );
    room.keys("back left ok");
    room.socket(1);
    assert!(room.orders.is_empty() && room.tv.words_for_players().is_empty());
    assert_eq!(Library::load(&room.files.0).unwrap(), Library::default());
}

#[test]
fn watch_keeps_every_saved_shelf_size_and_never_pins_the_return_action() {
    let pins = ["hdmi5", "store", "signal", "assistant"];
    for count in 0..=pins.len() {
        let mut room = Room::new("watch-pins");
        let saved = Library {
            pins: Some(pins[..count].iter().map(|s| s.to_string()).collect()),
            ..Library::default()
        };
        saved.save(&room.files.0).unwrap();
        room.app = Hub::open(&room.files.0, &catalog()).unwrap();
        room.keys("home up left");
        room.at("watch", "return");
        let frame = room.frame().hub.unwrap();
        let shelf = &frame.page.rows[2..frame.page.rows.len() - 4];
        assert_eq!(shelf.len(), count.max(1));
        if count > 0 {
            assert_eq!(shelf[0].title, "Media PC");
            assert_eq!(frame.page.about, "Console");
        }
        room.keys("right right");
        room.at("watch", "details");
        room.keys("down left");
        for row in shelf {
            room.at("watch", &row.id);
            room.keys("right");
        }
        let end = if count == 0 { "first" } else { pins[count - 1] };
        room.at("watch", end);
        room.keys("down right right right down");
        room.at("watch", "edit");
        room.keys("up");
        room.at("watch", end);
        room.keys("up left ok");
        room.socket(1);
        assert!(room.orders.is_empty());
        assert_eq!(Library::load(&room.files.0).unwrap(), saved);
    }
}

#[test]
fn a_watch_reply_with_misplaced_controls_cannot_change_the_input() {
    for index in [0, 1, 5, 6, 7, 8] {
        let mut room = Room::new("bad-watch");
        room.push("home");
        let ask = room.tv.asks().pop().unwrap();
        let mut reply = room.reply(ask);
        // A well-formed page with two swapped rows still has unique IDs.
        let lines = reply.lines.as_mut().unwrap();
        let first = lines
            .iter()
            .position(|line| line.contains("\"row\""))
            .unwrap();
        lines.swap(first + index, first + 2);
        room.tv.hear_guest(&reply, room.now);
        room.socket(1);
        assert!(room.orders.is_empty());
    }
}

#[test]
fn the_hub_has_its_own_input_and_leaves_the_hardware_alone() {
    let mut room = Room::new("sources");
    room.input("HDMI-5");
    let saved = room.tv.settings().text();
    room.keys("input up");
    assert_eq!(room.tv.choice().unwrap().focus, Card::Hub);
    room.keys("ok");
    room.at("watch", "return");
    let screen = &room.request(json!({"order":"screen"}))[0]["screen"];
    assert_eq!(screen["input"]["id"], "lumohub");
    assert_eq!(screen["input"]["retained"]["id"], "hdmi5");
    assert_eq!(screen["hub"]["focus"], "return");
    room.keys("right ok");
    room.at("signal", "back");
    room.input("Lumo Hub");
    room.show();
    room.at("signal", "back");
    room.keys("back");
    room.at("watch", "details");
    room.keys("input");
    assert_eq!(room.tv.choice().unwrap().focus, Card::Hub);
    room.keys("back");
    room.at("watch", "details");
    room.input("HDMI-5");
    room.socket(5);
    assert_eq!(room.tv.settings().text(), saved);
    assert_eq!(room.orders, [Order::Show(hdmi(5))]);
    room.keys("home down down right ok down ok");
    room.socket(2);
    assert_eq!(room.orders, [Order::Show(hdmi(5)), Order::Show(hdmi(2))]);
    room.keys("home down ok exit");
    room.socket(2);
    room.keys("home home");
    room.socket(2);
    // The two real input changes were announced. The Hub itself must
    // never send a route, wake a player or forward a navigation key.
    let messages = room.tv.words_for_players();
    assert!(
        matches!(
            &messages[..],
            [(_, Say::Route(_, five)), (_, Say::Route(from, _))] if five == from
        ),
        "{messages:?}"
    );
}

#[test]
fn an_active_cec_player_gets_no_hub_navigation_or_transport_keys() {
    let mut room = Room::new("player");
    room.show();
    room.tv.hear(&[0x4f, 0x84, 0x10, 0, 4], room.now);
    room.now += Duration::from_secs(30);
    room.show();
    room.tv.words_for_players();
    room.keys("right");
    assert!(
        room.tv
            .words_for_players()
            .iter()
            .any(|(_, word)| matches!(word, Say::Press(_)))
    );
    room.keys("home right right ok play pause stop rewind forward back left down up exit");
    room.socket(1);
    assert!(room.tv.words_for_players().is_empty());
}

#[test]
fn hidden_omitted_off_and_absent_sources_leave_the_old_chooser() {
    let mut room = Room::new("missing");
    room.send(json!({"order":"set","path":"devices/hdmi2/hide_input","value":"Hidden"}));
    room.keys("home down down right ok");
    let frame = room.frame().hub.unwrap();
    assert_eq!(frame.page.rows.len(), 4);
    assert!(frame.page.rows.iter().all(|row| row.id != "hdmi2"));
    room.tv.change(&HUB, 0, room.now);
    room.socket(1);
    let before = room.tv.settings().text();
    assert!(before.contains("hub = Off"));
    room.keys("home right ok");
    room.socket(3);
    room.tv.change(&HUB, 1, room.now);
    room.keys("home");
    room.at("watch", "return");
    room.tv.found(vec![&PHONE_CONTROL]);
    room.socket(3);
    room.keys("home");
    assert_eq!(room.tv.choice().unwrap().focus, Card::Socket(hdmi(3)));
    let answer =
        room.request(json!({"order":"set","path":"devices/current_input","value":"Lumo Hub"}));
    assert_eq!(answer[0]["failed"], "set");
    let state = &room.request(json!({"order":"state"}))[0]["state"];
    assert_eq!(state["inputs"].as_array().unwrap().len(), 5);
}

#[test]
fn delayed_frames_and_late_responses_cannot_select_or_reopen() {
    let mut room = Room::new("late");
    room.push("home");
    let opening = room.frame();
    room.tv.presented(&opening);
    assert!(!room.tv.hub_selected());
    let first = room.tv.asks().pop().unwrap();
    room.keys("exit");
    room.input("Lumo Hub");
    let second = room.tv.asks().pop().unwrap();
    let first = room.reply(first);
    room.tv.hear_guest(&first, room.now);
    assert!(room.frame().hub.unwrap().pending);
    let second = room.reply(second);
    room.tv.hear_guest(&second, room.now);
    let first_frame = room.frame();
    room.push("ok");
    assert!(!room.tv.hub_selected());
    room.tv.presented(&first_frame);
    room.at("watch", "return");
    let mark = room.request(json!({"order":"screen"}))[0]["screen"]["mark"].clone();
    room.push("down");
    room.tv.presented(&first_frame);
    room.push("ok");
    assert!(room.tv.asks().is_empty());
    assert!(!room.tv.hub_ready());
    let stale = room.request(json!({"order":"press","key":"ok","seen":mark,"by":"assistant"}));
    assert_eq!(stale[0]["why"], "the screen has changed");
    room.show();
    room.at("watch", "store");
    room.push("ok");
    let next = room.tv.asks().pop().unwrap();
    room.input("HDMI-3");
    let stale = room.reply(next);
    room.tv.hear_guest(&stale, room.now);
    room.socket(3);
    room.push("home");
    room.now += Duration::from_secs(3);
    room.tv.pass(room.now);
    room.socket(3);
    assert!(room.tv.notice().unwrap().contains("unavailable"));
}

#[test]
fn a_departing_menu_cannot_confirm_an_install() {
    let mut room = Room::new("cover");
    let mut view = View::new();
    let mut canvas = Canvas::new();
    room.keys("home down ok ok");
    room.at("detail.lanternbay", "install");
    let old = room.frame();
    view.draw(&mut canvas, &old, room.now);
    assert!(view.hub_uncovered());
    room.keys("menu");
    let covered = room.frame();
    view.draw(&mut canvas, &covered, room.now);
    room.now += Duration::from_secs(1);
    view.draw(&mut canvas, &covered, room.now);
    assert!(!view.hub_uncovered());
    room.push("back");
    room.answer_pages();
    let next = room.frame();
    view.draw(&mut canvas, &next, room.now);
    assert!(!view.hub_uncovered());
    room.tv.presented(&old);
    room.tv.presented(&covered);
    assert!(!room.tv.hub_ready());
    room.push("ok");
    assert!(room.tv.asks().is_empty());
    room.now += Duration::from_secs(1);
    view.draw(&mut canvas, &next, room.now);
    assert!(view.hub_uncovered());
    room.tv.presented(&next);
    room.at("detail.lanternbay", "install");
    assert!(fs::read_dir(&room.files.0).unwrap().next().is_none());
    room.keys("ok");
    room.at("detail.lanternbay", "open");
}

#[test]
fn a_restart_withdraws_the_input_without_stealing_the_picture_on_return() {
    let mut room = Room::new("supervisor");
    room.keys("home down ok");
    room.at("store", "lanternbay");
    let old = room.frame();
    room.tv.hub_running(false, room.now);
    assert!(!room.tv.has_hub());
    assert!(room.tv.parts().contains(&&HUB));
    room.socket(1);
    room.keys("home");
    assert_eq!(room.tv.choice().unwrap().focus, Card::Socket(hdmi(1)));
    room.keys("right ok");
    room.socket(2);
    room.tv.hub_running(true, room.now);
    room.tv.presented(&old);
    assert!(room.tv.has_hub());
    room.socket(2);
    room.keys("input up");
    room.tv.hub_running(false, room.now);
    assert!(room.tv.choice().is_none());
    room.tv.hub_running(true, room.now);
    room.keys("home");
    room.at("watch", "return");
}

#[test]
fn a_dead_program_or_unusable_page_never_blocks_the_input() {
    for lines in [None, Some(vec![r#"{"page":"other"}"#.into()]), Some(vec![])] {
        let mut room = Room::new("bad");
        room.push("home");
        let ask = room.tv.asks().pop().unwrap();
        room.tv.hear_guest(&Reply { ask, lines }, room.now);
        room.socket(1);
        room.keys("input right ok");
        room.socket(2);
    }
}

#[test]
fn volume_pin_power_and_escape_are_still_the_tvs() {
    let mut room = Room::new("keys");
    let volume = room.tv.volume();
    room.keys("home louder mute");
    assert_eq!(room.tv.volume(), volume + 1);
    assert!(room.tv.muted());
    room.at("watch", "return");
    room.send(json!({"order":"pin","pin":"3482"}));
    room.keys("right ok");
    assert!(room.tv.pin().is_some());
    let report = room.request(json!({"order":"screen"}));
    assert!(!json!(report).to_string().contains("3482"));
    room.keys("back");
    room.at("watch", "return");
    room.keys("play pause stop forward rewind");
    assert!(room.tv.words_for_players().is_empty());
    room.keys("menu");
    assert!(room.tv.menu().is_some());
    room.keys("back");
    room.at("watch", "return");
    room.keys("down right right ok");
    room.at("assistant", "phone");
    room.keys("ok");
    assert!(room.tv.menu().is_some());
    room.keys("exit");
    room.socket(1);
    room.keys("home off");
    assert!(room.tv.is_asleep());
    assert!(!room.tv.hub_selected());
    room.keys("on");
    room.socket(1);
}

#[test]
fn pairing_shows_the_advertised_tv_name_without_sending_it_to_hub() {
    let mut room = Room::new("discovery");
    room.keys("home down right right ok down");
    room.at("assistant", "add");
    let page = room.frame().hub.unwrap().page;
    assert_eq!(page.about, "Lumo TV");
    assert_eq!(page.rows[1].title, "Find this TV");
    assert_eq!(
        page.rows[1].help,
        "In Home Assistant, open Settings, then Devices & services. Select this TV by name from the discovered devices."
    );
    room.keys("exit");
    room.send(json!({"order":"set","path":"system/cast_name","value":"Front Room"}));
    room.keys("home down down right right ok down down");
    room.at("tools", "assistant");
    room.push("ok");
    let ask = room.tv.asks().pop().unwrap();
    assert!(!ask.order.line().contains("Front Room"));
    let reply = room.reply(ask);
    room.tv.hear_guest(&reply, room.now);
    room.show();
    room.keys("down");
    room.at("assistant", "add");
    let state = room.request(json!({"order":"state"}));
    assert_eq!(state[0]["state"]["name"], "Front Room");
    let page = room.frame().hub.unwrap().page;
    assert_eq!(page.about, "Front Room");
    assert!(
        !room.request(json!({"order":"screen"}))[0]["screen"]["hub"]
            .to_string()
            .contains("Front Room")
    );
    // If the name cannot be drawn, never suggest that a different device
    // called "Lumo TV" is the one to pair with.
    room.send(json!({"order":"set","path":"system/cast_name","value":"書房"}));
    assert_eq!(room.frame().hub.unwrap().page.about, "Control this TV");
    room.send(json!({"order":"set","path":"system/cast_name","value":""}));
    assert_eq!(room.frame().hub.unwrap().page.about, "Lumo TV");
    room.keys("exit");
    room.socket(1);
}

#[test]
fn the_setup_and_remote_guides_have_a_forward_and_return_path() {
    let mut room = Room::new("directions");
    room.keys("home down right right ok down");
    room.at("assistant", "add");
    room.keys("ok");
    room.at("assistant", "pair");
    room.keys("ok");
    room.at("assistant", "source");
    room.keys("ok");
    room.at("watch", "assistant");
    room.keys("down ok down ok");
    room.at("guide", "open");
    room.keys("ok ok ok");
    room.at("guide", "volume");
    room.keys("ok");
    room.at("tools", "guide");
    room.keys("exit");
    room.socket(1);
}

#[test]
fn small_remote_and_rear_buttons_can_open_and_leave_the_hub() {
    let mut room = Room::new("buttons");
    room.keys("input input input input");
    assert_eq!(room.tv.choice().unwrap().focus, Card::Hub);
    room.now += Duration::from_secs(2);
    room.show();
    room.at("watch", "return");
    for button in [Button::Louder, Button::Input] {
        room.tv.press(Key::Button(button), room.now);
        room.tv.release();
        room.show();
    }
    room.socket(1);
    room.keys("input up ok channel_down channel_down play_pause");
    room.at("store", "lanternbay");
    room.keys("last last");
    room.socket(1);
}

#[test]
fn app_install_turn_off_reopen_without_catalog_and_remove() {
    let mut room = Room::new("install");
    room.keys("home down ok down down");
    let catalog_mark = room.request(json!({"order":"screen"}))[0]["screen"]["mark"].clone();
    room.keys("ok");
    room.at("detail.scoreboard", "install");
    // A second OK sent for the catalog cannot install the selected app.
    let blocked =
        room.request(json!({"order":"press","key":"ok","seen":catalog_mark,"by":"assistant"}));
    assert_eq!(blocked[0]["why"], "the screen has changed");
    assert!(fs::read_dir(&room.files.0).unwrap().next().is_none());
    room.keys("ok");
    room.at("detail.scoreboard", "open");
    room.keys("ok ok ok down ok");
    room.at("run.scoreboard.0.2.1", "button1");
    room.keys("back down ok");
    room.at("detail.scoreboard", "enable");
    room.keys("exit");
    room.app = Hub::open(&room.files.0, &room.files.0.join("offline")).unwrap();
    room.keys("home down down ok");
    room.at("apps", "store");
    room.keys("ok ok ok");
    room.at("detail.scoreboard", "open");
    room.keys("exit home down down ok ok");
    room.at("run.scoreboard.0.0.0", "button0");
    room.keys("back down ok ok down down ok");
    room.at("remove.scoreboard", "back");
    room.keys("ok");
    room.at("detail.scoreboard", "remove");
    room.keys("ok down ok");
    room.at("store", "back");
    assert!(fs::read_dir(&room.files.0).unwrap().next().is_none());
    assert_eq!(Library::load(&room.files.0).unwrap(), Library::default());
    assert!(!room.files.0.join("library.new").exists());
}

#[test]
fn edited_favorites_survive_restarts_and_disappearing_pins() {
    let mut room = Room::new("favorites");
    room.keys("home down down right right right ok");
    room.at("edit", "hdmi1");
    room.keys("ok down ok");
    assert!(room.tv.notice().unwrap().contains("make room"));
    room.keys("up ok down ok back");
    room.at("watch", "edit");
    room.keys("exit");
    room.app = Hub::open(&room.files.0, &catalog()).unwrap();
    room.keys("home down");
    room.at("watch", "store");
    let shelf = Library::load(&room.files.0).unwrap();
    assert_eq!(
        shelf.pins.unwrap(),
        ["store", "guide", "assistant", "hdmi2"]
    );
    room.keys("right right right");
    room.at("watch", "hdmi2");
    room.send(json!({"order":"set","path":"devices/hdmi2/hide_input","value":"Hidden"}));
    room.push("ok");
    room.show();
    room.at("watch", "store");
    assert!(room.orders.is_empty());
}

#[test]
fn the_remote_can_clear_every_pin_and_restore_the_three_defaults() {
    let mut room = Room::new("defaults");
    room.keys("home down down right right right ok");
    room.at("edit", "hdmi1");
    room.keys("down down down down down ok down down ok down ok");
    assert_eq!(Library::load(&room.files.0).unwrap().pins, Some(Vec::new()));
    room.keys("back up");
    room.at("watch", "first");
    room.keys("ok up up ok");
    room.at("defaults", "back");
    room.keys("ok");
    room.at("edit", "defaults");
    assert!(room.files.0.join("library.json").exists());
    room.keys("ok");
    let before = room.request(json!({"order":"screen"}))[0]["screen"]["mark"].clone();
    room.keys("down");
    let blocked = room.request(json!({"order":"press","key":"ok","seen":before,"by":"assistant"}));
    assert_eq!(blocked[0]["why"], "the screen has changed");
    assert_eq!(Library::load(&room.files.0).unwrap().pins, Some(Vec::new()));
    let seen = room.request(json!({"order":"screen"}))[0]["screen"]["mark"].clone();
    room.send(json!({"order":"press","key":"ok","seen":seen,"by":"assistant"}));
    room.show();
    room.at("edit", "hdmi1");
    assert!(fs::read_dir(&room.files.0).unwrap().next().is_none());
    room.keys("back exit");
    room.input("HDMI-5");
    room.keys("home");
    room.at("watch", "return");
    assert_eq!(room.frame().hub.unwrap().page.about, "Media PC");
    room.keys("down right right");
    room.at("watch", "assistant");
}

#[test]
fn a_full_library_survives_a_whole_new_catalog_and_can_be_emptied_by_remote() {
    let mut room = Room::new("capacity");
    let original = common::Scratch::new("original-offers");
    capacity::supply(&original.0, 'a');
    room.app = Hub::open(&room.files.0, &original.0).unwrap();
    room.keys("home down ok");
    for i in 1..=MAX_APPS {
        let id = capacity::id('a', i);
        room.at("store", &id);
        room.keys("ok ok");
        room.at(&format!("detail.{id}"), "open");
        room.keys("back down");
    }
    room.keys("exit");
    drop(original);
    let saved = Library::load(&room.files.0).unwrap();
    assert_eq!(saved.apps.len(), MAX_APPS);
    assert!(saved.apps.iter().all(|item| item.app.bytes() == MAX_BYTES));

    let replacement = common::Scratch::new("replacement-offers");
    capacity::supply(&replacement.0, 'b');
    room.app = Hub::open(&room.files.0, &replacement.0).unwrap();
    room.keys("home down ok");
    assert_eq!(room.frame().hub.unwrap().page.rows.len(), 2 * MAX_APPS);
    room.keys("up up");
    let new = capacity::id('b', MAX_APPS);
    room.at("store", &new);
    room.keys("ok ok");
    room.at(&format!("detail.{new}"), "install");
    assert!(room.tv.notice().unwrap().contains("make room"));
    room.keys("exit home down down ok");
    for _ in 1..MAX_APPS {
        room.keys("down");
    }
    let last = capacity::id('a', MAX_APPS);
    room.at("apps", &format!("app.{last}"));
    room.keys("ok ok");
    room.at(&format!("run.{last}.1.1.0"), "button0");
    room.keys("exit home down ok");
    for i in 1..=MAX_APPS {
        room.at("store", &capacity::id('a', i));
        room.keys("ok down down ok");
        room.at(&format!("remove.{}", capacity::id('a', i)), "back");
        room.keys("down ok");
    }
    room.at("store", &capacity::id('b', 1));
    assert!(fs::read_dir(&room.files.0).unwrap().next().is_none());
    room.keys("exit");
    room.socket(1);
}

#[test]
fn catalog_ids_cannot_turn_an_app_into_a_named_input() {
    let mut room = Room::new("app-name");
    let supply = common::Scratch::new("catalog-names");
    let mut offer: Value =
        serde_json::from_slice(&fs::read(catalog().join("quickcount.lumo")).unwrap()).unwrap();
    offer["id"] = "hdmi1".into();
    fs::write(supply.0.join("hdmi1.lumo"), offer.to_string()).unwrap();
    room.app = Hub::open(&room.files.0, &supply.0).unwrap();
    room.keys("home down ok");
    let hub = room.frame().hub.unwrap();
    assert_eq!(hub.page.rows[0].title, "Quick Count");
    room.keys("ok ok ok");
    room.at("run.hdmi1.0.0.0", "button0");
    room.keys("exit");
    room.socket(1);
    assert!(room.orders.is_empty());
}

#[test]
fn changed_areas_produce_the_same_screen_as_a_fresh_draw() {
    let mut room = Room::new("pixels");
    let mut view = View::new();
    let mut canvas = Canvas::new();
    let steps = [
        "home right ok down up back down down right ok down ok ok back back exit",
        "home down ok down down ok ok ok",
        "ok ok ok ok ok ok ok ok ok ok down ok down ok down ok up ok",
        "down down down ok down ok back back back down right right right ok",
        "down down down down down down down down up up ok up up up up up up up up",
        "back left ok down down ok down down down up up back back exit",
    ];
    let mut two_digits = false;
    for key in steps.iter().flat_map(|step| step.split_whitespace()) {
        room.keys(key);
        room.now += Duration::from_secs(1);
        let frame = room.frame();
        let settle = |view: &mut View, canvas: &mut Canvas| {
            for n in 0..10 {
                if view
                    .draw(canvas, &frame, room.now + Duration::from_millis(100 * n))
                    .is_none()
                {
                    return;
                }
            }
            panic!(
                "view never settled after {key} on {:?}",
                frame.hub.as_ref().map(|h| (&h.name, h.focus))
            );
        };
        settle(&mut view, &mut canvas);
        let mut other = View::new();
        let mut rebuilt = Canvas::new();
        settle(&mut other, &mut rebuilt);
        let actual = canvas.pixels();
        let expected = rebuilt.pixels();
        if let Some(p) = actual.iter().zip(&expected).position(|(a, b)| a != b) {
            panic!(
                "after {key} on {:?} notice {:?} at ({}, {}) {:x} vs {:x}, {} total",
                frame.hub.as_ref().map(|h| (&h.name, h.focus)),
                frame.notice,
                p % 1920,
                p / 1920,
                actual[p],
                expected[p],
                actual.iter().zip(&expected).filter(|(a, b)| a != b).count()
            );
        }
        let pixels = canvas.take_changes().size();
        if let Some(hub) = frame.hub.as_ref()
            && hub.name == "run.scoreboard.0.10.0"
        {
            two_digits = true;
            // A score needs two copies of the heading. A change of side
            // needs only the two rows. Neither should repaint the page.
            let screen = lumo_base::WIDTH * lumo_base::HEIGHT;
            let limit = if key == "down" {
                screen / 10
            } else {
                screen / 4
            };
            assert!((1..limit).contains(&pixels), "{pixels} pixels after {key}");
        }
        assert_eq!(
            view.draw(&mut canvas, &frame, room.now + Duration::from_secs(1)),
            None
        );
        assert_eq!(canvas.take_changes().size(), 0);
    }
    assert!(two_digits);
}

#[test]
fn the_last_phone_read_distinguishes_the_socket_and_the_app() {
    let mut room = Room::new("compare");
    room.keys("home");
    let wrong = room.request(
        json!({"order":"set","path":"devices/current_input","from":"HDMI-1","value":"HDMI-2"}),
    );
    assert_eq!(wrong[0]["failed"], "set");
    let state: Value = room.request(json!({"order":"state"}))[0]["state"].clone();
    let input = state["settings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["path"] == "devices/current_input")
        .unwrap();
    assert_eq!(input["value"], "Lumo Hub");
    assert_eq!(state["inputs"][5]["id"], "lumohub");
    room.send(
        json!({"order":"set","path":"devices/current_input","from":"Lumo Hub","value":"HDMI-1"}),
    );
    room.socket(1);
    assert!(room.orders.is_empty());
}

#[test]
fn a_paired_shortcut_only_opens_the_presented_enabled_package() {
    let mut room = Room::new("shortcut");
    let launch = json!({"order":"app","id":"app.scoreboard"});
    let first = room.request(launch.clone())[0]["ticket"].clone();
    assert!(first.is_string());
    room.answer_pages();
    room.tv.web_offers(None);
    room.socket(1);
    // Install through the ordinary store. Back to the input, then
    // select the package using only the phone protocol.
    room.keys("home down ok down down ok ok exit");
    room.socket(1);
    let ticket = room.request(launch)[0]["ticket"].clone();
    assert_ne!(first, ticket);
    room.answer_pages();
    room.tv.web_offers(None);
    room.show();
    room.at("apps", "app.scoreboard");
    let state = room.request(json!({"order":"state"}))[0]["state"].clone();
    assert_eq!(state["shortcut"], json!({"ticket":ticket,"ready":true}));
    assert!(state["foreground"].is_null());
    let confirm = json!({"order":"app","id":"app.scoreboard","ticket":ticket});
    room.send(confirm.clone());
    room.show();
    room.at("run.scoreboard.0.0.0", "button0");
    assert_eq!(
        room.request(json!({"order":"state"}))[0]["state"]["foreground"],
        "app.scoreboard"
    );
    assert_eq!(room.request(confirm)[0]["failed"], "app");
    room.keys("back");
    room.at("apps", "app.scoreboard");
    room.keys("exit");
    room.socket(1);
    assert!(room.orders.is_empty());
}
