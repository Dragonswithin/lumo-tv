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
fn selecting_the_hub_cuts_the_socket_without_changing_volume_or_mute() {
    use lumo_base::format::{Format, Heard};
    let mut room = Room::new("watch-signal");
    room.tv.hears(Some(Heard {
        format: Format::Stereo,
        leaves: Format::Stereo,
    }));
    let level = (room.tv.volume(), room.tv.muted());
    room.push("home");
    assert_eq!(room.orders, [Order::Show(Input::APP)]);
    assert_eq!((room.tv.input(), room.tv.shown()), (Input::APP, Input::APP));
    assert!(room.tv.signal().is_none() && room.tv.sound().is_none());
    assert_eq!((room.tv.volume(), room.tv.muted()), level);
    let ask = room.tv.asks().pop().unwrap();
    assert!(!ask.order.line().contains("Console"));
    let answer = room.reply(ask);
    assert!(!answer.lines.as_ref().unwrap().join("").contains("Console"));
    room.tv.hear_guest(&answer, room.now);
    room.show();
    room.at("watch", "store");
    let watch = room.frame().hub.unwrap();
    assert_eq!(watch.page.title, "Apps and inputs");
    assert!(!watch.page.about.contains("HDMI"));
    assert!(watch.page.rows.iter().all(|row| row.id != "return"));
    room.keys("back exit home");
    room.at("watch", "store");
    assert_eq!(room.orders, [Order::Show(Input::APP)]);
    assert_eq!(Library::load(&room.files.0).unwrap(), Library::default());
}

#[test]
fn the_optional_cards_leave_the_store_inputs_and_settings_in_reach() {
    let mut room = Room::new("home");
    room.keys("home up left");
    room.at("watch", "store");
    let home = room.frame().hub.unwrap();
    assert_eq!(
        home.page
            .rows
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        ["store", "inputs", "settings"]
    );
    room.keys("right right");
    room.at("watch", "inputs");
    room.keys("down right");
    room.at("watch", "settings");
    room.keys("ok");
    room.at("tools", "edit");
    room.keys("back up");
    room.at("watch", "inputs");
    room.keys("ok up up");
    room.at("devices", "lumohub");
    room.keys("ok");
    room.at("watch", "store");
    assert_eq!(room.orders, [Order::Show(Input::APP)]);
}

#[test]
fn installed_apps_join_the_home_row_and_keep_their_real_names() {
    use lumo_base::settings::general::{NETWORK, PLAYER};
    use lumo_line::web::{App, LIMIT};

    let mut room = Room::new("inventory");
    room.tv.found(vec![&NETWORK, &PHONE_CONTROL, &HUB, &PLAYER]);
    let mut apps: Vec<_> = (0..LIMIT)
        .map(|i| App {
            id: format!("local-{i}"),
            name: format!("Sample {i}"),
            enabled: true,
            online: false,
            saved_login: false,
        })
        .collect();
    apps[0].name = "Settings".into();
    apps[2].enabled = false;
    room.push("home");
    room.answer_pages();
    room.tv.presented(&room.frame());
    assert!(!room.tv.hub_ready());
    room.tv.web_offers(Some(&apps));
    room.show();
    room.at("watch", "tv.player");
    let home = room.frame().hub.unwrap();
    let ids = home
        .page
        .rows
        .iter()
        .map(|r| r.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), LIMIT + 3);
    assert_eq!(ids[1], "web.local-0");
    assert_eq!(home.page.rows[1].title, "Settings");
    assert!(!ids.contains(&"web.local-2"));
    assert_eq!(ids[LIMIT..], ["store", "inputs", "settings"]);
    room.keys("right right right right down");
    room.at("watch", "settings");
    room.keys("up");
    room.at("watch", "web.local-4");
}

#[test]
fn a_watch_reply_with_misplaced_controls_cannot_change_the_input() {
    for index in [0, 1, 2] {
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
        lines.swap(first + index, first + (index + 1) % 3);
        room.tv.hear_guest(&reply, room.now);
        assert!(room.tv.hub_unavailable() && room.tv.choice().is_some());
        assert_eq!(room.orders, [Order::Show(Input::APP)]);
    }
}

#[test]
fn the_hub_is_a_selected_input_until_an_explicit_change() {
    let mut room = Room::new("sources");
    room.input("HDMI-5");
    let saved = room.tv.settings().text();
    room.keys("input up");
    assert_eq!(room.tv.choice().unwrap().focus, Card::Hub);
    room.keys("ok");
    room.at("watch", "store");
    let screen = &room.request(json!({"order":"screen"}))[0]["screen"];
    assert_eq!(screen["input"]["id"], "lumohub");
    assert!(screen["input"]["retained"].is_null());
    assert_eq!(screen["hub"]["focus"], "store");
    room.keys("right ok");
    room.at("devices", "hdmi1");
    room.input("Lumo Hub");
    room.show();
    room.at("devices", "hdmi1");
    room.keys("back");
    room.at("watch", "inputs");
    room.keys("input");
    assert_eq!(room.tv.choice().unwrap().focus, Card::Hub);
    room.keys("back");
    room.at("watch", "inputs");
    room.input("HDMI-5");
    room.socket(5);
    assert_eq!(room.tv.settings().text(), saved);
    assert_eq!(
        room.orders,
        [
            Order::Show(hdmi(5)),
            Order::Show(Input::APP),
            Order::Show(hdmi(5))
        ]
    );
    room.keys("home right ok down ok");
    room.socket(2);
    room.keys("home ok exit");
    room.at("watch", "store");
    room.keys("home home");
    room.at("watch", "store");
    assert_eq!(
        &room.orders[3..],
        [
            Order::Show(Input::APP),
            Order::Show(hdmi(2)),
            Order::Show(Input::APP)
        ]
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
    room.at("watch", "store");
    assert!(
        !room
            .tv
            .words_for_players()
            .iter()
            .any(|(_, word)| matches!(word, Say::Press(_)))
    );
}

#[test]
fn hidden_omitted_off_and_absent_sources_leave_the_old_chooser() {
    let mut room = Room::new("missing");
    room.send(json!({"order":"set","path":"devices/hdmi2/hide_input","value":"Hidden"}));
    room.keys("home right ok");
    let frame = room.frame().hub.unwrap();
    assert_eq!(frame.page.rows.len(), 5);
    assert!(frame.page.rows.iter().all(|row| row.id != "hdmi2"));
    room.tv.change(&HUB, 0, room.now);
    assert!(room.tv.hub_unavailable());
    assert_eq!(room.tv.choice().unwrap().focus, Card::Socket(hdmi(1)));
    let before = room.tv.settings().text();
    assert!(before.contains("hub = Off"));
    room.keys("home right ok");
    room.socket(3);
    room.tv.change(&HUB, 1, room.now);
    room.keys("home");
    room.at("watch", "store");
    room.tv.found(vec![&PHONE_CONTROL]);
    assert!(room.tv.hub_unavailable());
    room.keys("home back exit");
    room.now += Duration::from_secs(30);
    room.show();
    assert_eq!(room.tv.choice().unwrap().focus, Card::Socket(hdmi(1)));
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
    assert!(room.tv.hub_selected() && !room.tv.hub_ready());
    let first = room.tv.asks().pop().unwrap();
    room.input("HDMI-1");
    room.input("Lumo Hub");
    let second = room.tv.asks().pop().unwrap();
    let first = room.reply(first);
    room.tv.hear_guest(&first, room.now);
    assert!(room.frame().hub.unwrap().pending);
    let second = room.reply(second);
    room.tv.hear_guest(&second, room.now);
    room.tv.web_offers(None);
    let first_frame = room.frame();
    room.push("ok");
    assert!(room.tv.hub_selected() && !room.tv.hub_ready());
    room.tv.presented(&first_frame);
    room.at("watch", "store");
    let mark = room.request(json!({"order":"screen"}))[0]["screen"]["mark"].clone();
    room.push("right");
    room.tv.presented(&first_frame);
    room.push("ok");
    assert!(room.tv.asks().is_empty());
    assert!(!room.tv.hub_ready());
    let stale = room.request(json!({"order":"press","key":"ok","seen":mark,"by":"assistant"}));
    assert_eq!(stale[0]["why"], "the screen has changed");
    room.show();
    room.at("watch", "inputs");
    room.push("ok");
    let next = room.tv.asks().pop().unwrap();
    room.input("HDMI-3");
    let stale = room.reply(next);
    room.tv.hear_guest(&stale, room.now);
    room.socket(3);
    room.push("home");
    room.now += Duration::from_secs(3);
    room.tv.pass(room.now);
    assert!(room.tv.hub_unavailable() && room.tv.choice().is_some());
    assert!(room.tv.notice().unwrap().contains("unavailable"));
}

#[test]
fn a_departing_menu_cannot_confirm_an_install() {
    let mut room = Room::new("cover");
    let mut view = View::new();
    let mut canvas = Canvas::new();
    room.keys("home ok ok");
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
    room.keys("home ok");
    room.at("store", "lanternbay");
    let old = room.frame();
    room.tv.hub_running(false, room.now);
    assert!(!room.tv.has_hub());
    assert!(room.tv.parts().contains(&&HUB));
    assert!(room.tv.hub_unavailable());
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
    room.at("watch", "store");
}

#[test]
fn a_dead_program_or_unusable_page_never_blocks_the_input() {
    for lines in [None, Some(vec![r#"{"page":"other"}"#.into()]), Some(vec![])] {
        let mut room = Room::new("bad");
        room.push("home");
        let ask = room.tv.asks().pop().unwrap();
        room.tv.hear_guest(&Reply { ask, lines }, room.now);
        assert!(room.tv.hub_unavailable() && room.tv.choice().is_some());
        room.keys("right ok");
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
    room.at("watch", "store");
    room.send(json!({"order":"pin","pin":"3482"}));
    room.keys("right ok");
    assert!(room.tv.pin().is_some());
    let report = room.request(json!({"order":"screen"}));
    assert!(!json!(report).to_string().contains("3482"));
    room.keys("back");
    room.at("watch", "store");
    room.keys("play pause stop forward rewind");
    assert!(
        !room
            .tv
            .words_for_players()
            .iter()
            .any(|(_, word)| matches!(word, Say::Press(_)))
    );
    room.keys("menu");
    assert!(room.tv.menu().is_some());
    room.keys("back");
    room.at("watch", "store");
    room.keys("down ok down down down down ok");
    room.at("assistant", "phone");
    room.keys("ok");
    assert!(room.tv.menu().is_some());
    room.keys("exit");
    room.at("watch", "store");
    room.keys("home off");
    assert!(room.tv.is_asleep());
    assert!(!room.tv.hub_selected());
    room.keys("on");
    room.at("watch", "store");
    assert_eq!(room.orders.last(), Some(&Order::Wake(Input::APP)));
}

#[test]
fn pairing_shows_the_advertised_tv_name_without_sending_it_to_hub() {
    let mut room = Room::new("discovery");
    room.keys("home down ok down down down down ok down");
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
    room.keys("home down ok down down down down");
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
    room.at("watch", "store");
}

#[test]
fn the_setup_and_remote_guides_have_a_forward_and_return_path() {
    let mut room = Room::new("directions");
    room.keys("home down ok down down down down ok down");
    room.at("assistant", "add");
    room.keys("ok");
    room.at("assistant", "pair");
    room.keys("ok");
    room.at("assistant", "source");
    room.keys("ok");
    room.at("tools", "assistant");
    room.keys("up ok");
    room.at("guide", "open");
    room.keys("ok");
    room.at("guide", "arrows");
    room.keys("ok");
    room.at("guide", "keyboard");
    room.keys("ok ok");
    room.at("guide", "volume");
    room.keys("ok");
    room.at("tools", "guide");
    room.keys("exit");
    room.at("watch", "store");
}

#[test]
fn small_remote_and_rear_buttons_can_open_and_leave_the_hub() {
    let mut room = Room::new("buttons");
    room.keys("input input input input");
    assert_eq!(room.tv.choice().unwrap().focus, Card::Hub);
    room.now += Duration::from_secs(2);
    room.show();
    room.at("watch", "store");
    for button in [Button::Louder, Button::Input] {
        room.tv.press(Key::Button(button), room.now);
        room.tv.release();
        room.show();
    }
    assert_eq!(room.tv.choice().unwrap().focus, Card::Hub);
    room.keys("back home channel_down channel_up play_pause");
    room.at("store", "lanternbay");
    room.keys("last last");
    room.at("watch", "store");
}

#[test]
fn app_install_turn_off_reopen_without_catalog_and_remove() {
    let mut room = Room::new("install");
    room.keys("home ok down down");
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
    room.keys("home down ok down ok");
    room.at("apps", "store");
    room.keys("ok ok ok");
    room.at("detail.scoreboard", "open");
    room.keys("exit home ok");
    room.at("run.scoreboard.0.0.0", "button0");
    room.keys("back right ok ok down down ok");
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
fn moving_one_card_needs_confirmation_and_survives_a_restart() {
    let mut room = Room::new("favorites");
    room.keys("home down ok ok");
    room.at("edit", "store");
    room.keys("ok down back");
    room.at("edit", "store");
    assert!(Library::load(&room.files.0).unwrap().pins.is_none());
    room.keys("ok down ok");
    room.at("edit", "store");
    assert_eq!(
        Library::load(&room.files.0).unwrap().pins.unwrap(),
        ["inputs", "store"]
    );
    room.keys("back back");
    room.at("watch", "settings");
    room.keys("exit");
    room.app = Hub::open(&room.files.0, &catalog()).unwrap();
    room.input("HDMI-5");
    room.keys("home");
    room.at("watch", "inputs");
    room.keys("ok");
    room.at("devices", "hdmi1");
}

#[test]
fn old_socket_shortcuts_migrate_once_and_defaults_can_be_restored() {
    let mut room = Room::new("defaults");
    let old = json!({"pins":["hdmi1", "hdmi5", "guide", "store"], "assistant":false, "apps":[]});
    fs::write(room.files.0.join("library.json"), old.to_string()).unwrap();
    room.app = Hub::open(&room.files.0, &catalog()).unwrap();
    room.keys("home down ok ok");
    room.at("edit", "inputs");
    room.keys("down down ok");
    room.at("defaults", "back");
    room.keys("ok");
    room.at("edit", "defaults");
    assert!(room.files.0.join("library.json").exists());
    room.keys("ok");
    let before = room.request(json!({"order":"screen"}))[0]["screen"]["mark"].clone();
    room.keys("down");
    let blocked = room.request(json!({"order":"press","key":"ok","seen":before,"by":"assistant"}));
    assert_eq!(blocked[0]["why"], "the screen has changed");
    assert_eq!(
        Library::load(&room.files.0).unwrap().pins.unwrap(),
        ["inputs", "store"]
    );
    let seen = room.request(json!({"order":"screen"}))[0]["screen"]["mark"].clone();
    room.send(json!({"order":"press","key":"ok","seen":seen,"by":"assistant"}));
    room.show();
    room.at("edit", "store");
    assert!(fs::read_dir(&room.files.0).unwrap().next().is_none());
    room.keys("back exit");
    room.input("HDMI-5");
    room.keys("home");
    room.at("watch", "store");
}

#[test]
fn a_full_library_survives_a_whole_new_catalog_and_can_be_emptied_by_remote() {
    let mut room = Room::new("capacity");
    let original = common::Scratch::new("original-offers");
    capacity::supply(&original.0, 'a');
    room.app = Hub::open(&room.files.0, &original.0).unwrap();
    room.keys("home ok");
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
    room.keys("home down ok down ok up up ok");
    assert_eq!(room.frame().hub.unwrap().page.rows.len(), 2 * MAX_APPS);
    room.keys("up up");
    let new = capacity::id('b', MAX_APPS);
    room.at("store", &new);
    room.keys("ok ok");
    room.at(&format!("detail.{new}"), "install");
    assert!(room.tv.notice().unwrap().contains("make room"));
    room.keys("exit home");
    for _ in 1..MAX_APPS {
        room.keys("right");
    }
    let last = capacity::id('a', MAX_APPS);
    room.keys("down up");
    room.at("watch", &format!("app.{last}"));
    room.keys("ok ok");
    room.at(&format!("run.{last}.1.1.0"), "button0");
    room.keys("back right ok");
    for i in 1..=MAX_APPS {
        room.at("store", &capacity::id('a', i));
        room.keys("ok down down ok");
        room.at(&format!("remove.{}", capacity::id('a', i)), "back");
        room.keys("down ok");
    }
    room.at("store", &capacity::id('b', 1));
    assert!(fs::read_dir(&room.files.0).unwrap().next().is_none());
    room.keys("exit");
    room.at("watch", "store");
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
    room.keys("home ok");
    let hub = room.frame().hub.unwrap();
    assert_eq!(hub.page.rows[0].title, "Quick Count");
    room.keys("ok ok ok");
    room.at("run.hdmi1.0.0.0", "button0");
    room.keys("exit");
    room.at("watch", "app.hdmi1");
    assert_eq!(room.orders, [Order::Show(Input::APP)]);
}

#[test]
fn only_an_open_opted_in_package_suspends_automatic_power_off() {
    use lumo_base::settings::general::SLEEP_TIMER;
    use lumo_hub::library::{Catalog, Installed};

    let mut room = Room::new("display");
    let mut app = Catalog::load(&catalog())
        .offers
        .remove("scoreboard")
        .unwrap();
    app.keep_awake = true;
    let library = Library {
        apps: vec![Installed { app, enabled: true }],
        ..Default::default()
    };
    library.save(&room.files.0).unwrap();
    room.app = Hub::open(&room.files.0, &catalog()).unwrap();
    room.keys("home ok");
    room.at("run.scoreboard.0.0.0", "button0");
    room.now += Duration::from_secs(11 * 60);
    assert_eq!(room.tv.pass(room.now), None);
    assert!(room.tv.hub_ready());
    room.at("run.scoreboard.0.0.0", "button0");
    room.tv.change(&SLEEP_TIMER, 1, room.now);
    assert_eq!(
        room.tv.pass(room.now + Duration::from_secs(30 * 60)),
        Some(Order::Off)
    );

    let mut room = Room::new("return");
    library.save(&room.files.0).unwrap();
    room.app = Hub::open(&room.files.0, &catalog()).unwrap();
    room.keys("home ok back");
    room.at("watch", "app.scoreboard");
    // A device polling a stationary mouse is not user activity.
    room.tv.hid(
        lumo_base::hid::Event::Motion { dx: 0, dy: 0 },
        room.now + Duration::from_secs(8 * 60),
    );
    assert_eq!(
        room.tv.pass(room.now + Duration::from_secs(10 * 60)),
        Some(Order::Off)
    );
}

#[test]
fn an_ordinary_app_needs_a_key_or_real_input_to_stay_on() {
    use lumo_base::hid::Event::Motion;
    let mut room = Room::new("activity");
    room.keys("home ok down down ok ok ok");
    room.at("run.scoreboard.0.0.0", "button0");
    // Base counts a hidden pointer only from four pixels on.
    room.now += Duration::from_secs(8 * 60);
    room.tv.hid(Motion { dx: 4, dy: 0 }, room.now);
    room.now += Duration::from_secs(8 * 60);
    assert_eq!(room.tv.pass(room.now), None);
    room.keys("down");
    room.now += Duration::from_secs(8 * 60);
    assert_eq!(room.tv.pass(room.now), None);
    // Less than that is a table that shakes, and nobody has to be there for it.
    room.tv.hid(Motion { dx: 1, dy: 0 }, room.now);
    room.now += Duration::from_secs(2 * 60);
    assert_eq!(room.tv.pass(room.now), Some(Order::Off));
}

#[test]
fn changed_areas_produce_the_same_screen_as_a_fresh_draw() {
    let mut room = Room::new("pixels");
    let mut view = View::new();
    let mut canvas = Canvas::new();
    let steps = [
        "home right ok down up back left ok down up back exit",
        "home ok down down ok ok ok",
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
    assert_eq!(room.orders, [Order::Show(Input::APP), Order::Show(hdmi(1))]);
}

#[test]
fn a_paired_shortcut_only_opens_the_presented_enabled_package() {
    let mut room = Room::new("shortcut");
    let launch = json!({"order":"app","id":"app.scoreboard"});
    let first = room.request(launch.clone())[0]["ticket"].clone();
    assert!(first.is_string());
    room.answer_pages();
    room.tv.web_offers(None);
    room.show();
    room.at("watch", "store");
    // Install through the ordinary store. Back to the input, then
    // select the package using only the phone protocol.
    room.keys("home ok down down ok ok exit");
    room.at("watch", "app.scoreboard");
    room.input("HDMI-1");
    room.socket(1);
    let ticket = room.request(launch)[0]["ticket"].clone();
    assert_ne!(first, ticket);
    room.answer_pages();
    room.tv.web_offers(None);
    room.show();
    room.at("watch", "app.scoreboard");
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
    room.at("watch", "app.scoreboard");
    room.keys("back");
    room.at("watch", "app.scoreboard");
    room.keys("exit");
    room.at("watch", "app.scoreboard");
    assert_eq!(
        room.orders,
        [
            Order::Show(Input::APP),
            Order::Show(hdmi(1)),
            Order::Show(Input::APP)
        ]
    );
}

#[test]
fn pointer_opens_settings_and_previews_a_new_order_before_saving() {
    use lumo_base::controller::Press;
    use lumo_base::hid::{Button as Mouse, Event};
    let mut room = Room::new("pointer-edit");
    room.keys("home right");
    let mut view = View::new();
    let mut canvas = Canvas::new();
    let mut click = |room: &mut Room, dx, dy| {
        let frame = room.frame();
        for _ in 0..4 {
            room.now += Duration::from_millis(300);
            view.draw(&mut canvas, &frame, room.now);
        }
        lumo_base::screen::acknowledge(&mut room.tv, &view, &frame, None);
        room.tv.hid(Event::Motion { dx, dy }, room.now);
        for press in [Press::Down, Press::Up] {
            room.tv.hid(Event::Button(Mouse::Left, press), room.now);
        }
        room.show();
    };
    click(&mut room, 738, 423); // Settings at 1698, 963.
    room.at("tools", "edit");
    click(&mut room, -798, -647); // Favorites at 900, 316.
    room.at("edit", "store");
    click(&mut room, 1, 0); // Pick up the store.
    click(&mut room, 0, 102); // Move it into the second slot.
    room.at("edit", "store");
    assert_eq!(room.frame().hub.unwrap().focus, Some(1));
    assert!(Library::load(&room.files.0).unwrap().pins.is_none());
    click(&mut room, 1, 0); // Confirm the displayed order.
    assert_eq!(
        Library::load(&room.files.0).unwrap().pins.unwrap(),
        ["inputs", "store"]
    );
}

#[test]
fn pointer_chooses_a_drawn_card_and_cannot_activate_its_replacement() {
    use lumo_base::controller::Press;
    use lumo_base::hid::{Button as Mouse, Event};
    let mut room = Room::new("pointer");
    room.keys("home");
    let mut view = View::new();
    let mut canvas = Canvas::new();
    let frame = room.frame();
    for _ in 0..6 {
        room.now += Duration::from_millis(300);
        view.draw(&mut canvas, &frame, room.now);
    }
    lumo_base::screen::acknowledge(&mut room.tv, &view, &frame, None);
    let mouse = |p| Event::Button(Mouse::Left, p);
    room.tv.hid(Event::Motion { dx: 430, dy: -78 }, room.now);
    room.tv.hid(mouse(Press::Down), room.now);
    room.tv.hid(mouse(Press::Up), room.now);
    room.show();
    room.at("devices", "hdmi1");
    // The last painted image was still the first page. No second
    // click on that stale geometry may choose an input here.
    room.tv.hid(mouse(Press::Down), room.now);
    room.tv.hid(mouse(Press::Up), room.now);
    room.show();
    room.at("devices", "hdmi1");
}
