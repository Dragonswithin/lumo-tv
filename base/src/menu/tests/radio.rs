// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::settings::general::BLUETOOTH;
use lumo_line::radio::{Command, Device, Kind, Link, News, State};

fn device(slot: u8, kind: Kind, link: Link) -> Device {
    Device {
        slot,
        kind,
        link,
        name: String::new(),
        battery: None,
    }
}

fn start(devices: Vec<Device>) -> Person {
    let mut p = Person::new(1);
    p.tv.found(vec![&BLUETOOTH]);
    p.press(&[Key::Menu])
        .open(&["System", "Keyboards & Controllers", "Bluetooth"]);
    p.tv.radio_news(News::State(State {
        devices,
        ..State::default()
    }));
    p
}

#[test]
fn only_an_installed_radio_has_a_switch_and_it_starts_off() {
    let mut p = Person::new(1);
    p.press(&[Key::Menu]).open(&["System"]);
    let title = "Keyboards & Controllers";
    assert!(p.page().rows.iter().all(|r| r.title != title));
    p.tv.found(vec![&BLUETOOTH]);
    p.open(&[title]);
    assert_eq!(p.page().rows.len(), 1);
    assert_eq!(p.row().value, Value::Switch(false));
    p.press(&[Key::Right]);
    assert_eq!(p.row().value, Value::Switch(true));
    let saved = Settings::read(&p.tv.settings().text());
    assert_eq!(saved.value(&BLUETOOTH, p.tv.input()), 1);
    p.press(&[Key::Left, Key::Back]);
    assert!(!p.tv.menu().unwrap().radio_open());
    assert_eq!(p.tv.value(&BLUETOOTH), 0);
}

#[test]
fn only_the_panel_receives_the_pairing_digits_and_cancel_returns_to_devices() {
    let mut p = start(vec![device(3, Kind::Keyboard, Link::Nearby)]);
    p.open(&["Keyboard", "Pair Device"]);
    p.tv.radio_news(News::Passkey(123));
    let code = |p: &Person| p.tv.menu().unwrap().radio_code(&p.tv);
    assert!(code(&p).is_some());
    assert!(p.page().help.contains("Bluetooth keyboard"));
    let scene = crate::screen::scene(&p.tv, false);
    assert!(scene.pin.is_none());
    let digits = format!("{:06}", code(&p).unwrap());
    assert!(!format!("{scene:?}").contains(&digits));
    p.tv.radio_news(News::ClearPasskey);
    assert!(code(&p).is_none());
    p.tv.radio_news(News::Legacy(3));
    assert_eq!(p.row().title, "Cancel");
    assert!(p.page().help.contains("less protection"));
    p.press(&[Key::Down]);
    assert_eq!(p.row().title, "Allow Older Pairing");
    p.press(&[Key::Back]);
    assert_eq!(p.page().title, "Keyboards & Controllers");
    assert!(code(&p).is_none());
}

#[test]
fn a_prompt_requires_the_pairing_page_and_is_private_even_there() {
    let mut mouse = device(0, Kind::Mouse, Link::Connected);
    mouse.name = "Sample mouse".into();
    let mut p = start(vec![mouse, device(3, Kind::Keyboard, Link::Nearby)]);
    let screen = |p: &mut Person| {
        p.tv.answer(r#"{"order":"screen"}"#, Instant::now())
            .0
            .join("")
    };
    let text = screen(&mut p);
    assert!(text.contains(r#""connected":1"#));
    assert!(!text.contains("Sample mouse"));
    p.open(&["Keyboard", "Pair Device"]);
    assert!(p.tv.radio_commands() == [Command::Pair(3)]);
    p.tv.radio_news(News::Passkey(123));
    assert!(!screen(&mut p).contains("000123"));
    p.press(&[Key::Back]);
    assert!(p.tv.radio_commands() == [Command::Cancel]);
    p.tv.radio_news(News::Passkey(123));
    p.tv.radio_news(News::Legacy(3));
    assert!(p.tv.radio_passkey().is_none() && p.tv.radio_legacy().is_none());
    p.press(&[Key::Exit]);
    assert!(p.tv.radio_commands() == [Command::Cancel]);
}

#[test]
fn names_and_battery_stay_out_of_the_settings_index() {
    let mut saved = device(0, Kind::Keyboard, Link::Connected);
    saved.name = "Room keyboard".into();
    saved.battery = Some(80);
    let mut p = start(vec![]);
    let before = format!("{:?}", index::list(&p.tv));
    p.tv.radio_news(News::State(State {
        devices: vec![saved, device(3, Kind::Mouse, Link::Nearby)],
        ..State::default()
    }));
    p.go_to("Room keyboard");
    assert_eq!(p.row().value, Value::Page("Connected · 80%".into()));
    let listed = format!("{:?}", index::list(&p.tv));
    assert!(listed == before);
    p.press(&[Key::Ok]).open(&["Rename"]);
    assert_eq!(p.tv.keyboard().unwrap().title(), "Device Name");
    p.press(&[Key::Exit]).open(&["Remove"]);
    assert_eq!(p.row().title, "Cancel");
    p.press(&[Key::Ok, Key::Back]).open(&["Mouse"]);
    assert_eq!(p.row().title, "Pair Device");
}

#[test]
fn a_restart_only_reports_unavailable_when_retries_are_exhausted() {
    let mut p = start(vec![]);
    p.tv.radio_ended(false);
    assert_eq!(p.page().rows[1].title, "Starting Bluetooth…");
    p.tv.radio_ended(true);
    assert_eq!(p.page().rows[1].title, "Bluetooth unavailable");
}

fn searching() -> Person {
    let mut p = start(vec![]);
    p.open(&["Find Devices"]);
    assert!(p.tv.radio_commands() == [Command::Search]);
    p.tv.radio_news(News::State(State {
        searching: true,
        ..State::default()
    }));
    assert_eq!(p.row().title, "Stop Search");
    p
}

#[test]
fn interrupted_search_stays_visible_through_a_restart_until_an_explicit_retry() {
    let mut p = searching();
    p.tv.radio_ended(false);
    assert_eq!(p.row().title, "Starting Bluetooth…");
    assert_eq!(p.page().about, "Search stopped");
    assert!(p.page().help.contains("Find Devices"));
    assert!(p.tv.radio_commands().is_empty());
    p.tv.radio_ended(false);
    p.tv.radio_news(News::State(State::default()));
    assert!(p.tv.radio_commands().is_empty());
    assert_eq!(p.row().title, "Find Devices");
    assert_eq!(p.page().about, "Search stopped");
    assert!(p.page().help.contains("try again"));
    p.press(&[Key::Ok]);
    assert!(p.tv.radio_commands() == [Command::Search]);
    assert_ne!(p.page().about, "Search stopped");
    // The new worker can fail before it acknowledges Find Devices.
    p.tv.radio_ended(false);
    assert_eq!(p.page().about, "Search stopped");
}

#[test]
fn interrupted_search_does_not_outlive_the_page_or_the_switch() {
    let mut p = searching();
    p.tv.radio_ended(false);
    assert!(p.tv.radio_commands().is_empty());
    p.tv.radio_news(News::State(State::default()));
    p.press(&[Key::Back]);
    assert!(p.tv.radio_commands() == [Command::Cancel]);
    p.open(&["Keyboards & Controllers"]);
    assert_eq!(p.page().about, "Bluetooth LE");
    assert!(p.tv.radio_commands().is_empty());

    let mut p = searching();
    p.tv.radio_ended(true);
    assert_eq!(p.row().title, "Bluetooth unavailable");
    assert!(p.page().help.contains("off and on"));
    p.press(&[Key::Up, Key::Left]);
    assert!(!p.tv.radio_enabled());
    assert!(p.tv.radio_commands().is_empty());
    p.press(&[Key::Right]);
    p.tv.radio_news(News::State(State::default()));
    assert_eq!(p.page().about, "Bluetooth LE");
    assert!(p.tv.radio_commands().is_empty());
}

#[test]
fn a_stopped_or_finished_search_is_not_a_worker_interruption() {
    let mut p = searching();
    p.press(&[Key::Ok]);
    assert!(p.tv.radio_commands() == [Command::Cancel]);
    p.tv.radio_ended(false);
    assert_eq!(p.page().about, "Bluetooth LE");

    let mut p = searching();
    p.tv.radio_news(News::State(State::default()));
    p.tv.radio_ended(false);
    assert_eq!(p.page().about, "Bluetooth LE");
}

#[test]
fn rejected_devices_require_new_pairing_and_full_storage_blocks_adding() {
    let mut p = start(vec![
        device(0, Kind::Controller, Link::Rejected),
        device(1, Kind::Remote, Link::Asleep),
        device(2, Kind::Keyboard, Link::Connected),
    ]);
    p.go_to("Find Devices");
    assert!(!p.row().works);
    p.open(&["Game Controller"]);
    assert_eq!(p.page().help, "Remove and pair again.");
    assert!(p.page().rows.iter().all(|r| r.title != "Reconnect"));
    p.press(&[Key::Back]).open(&["Remote Control"]);
    assert_eq!(p.row().title, "Reconnect");
    p.press(&[Key::Back]).open(&["Compatible Devices"]);
    assert!(p.page().help.contains("Bluetooth LE"));
    p.press(&[Key::Down]);
    assert!(p.page().help.contains("1914"));
    p.press(&[Key::Down]);
    assert!(p.page().help.contains("classic Bluetooth"));
}

#[test]
fn paired_phone_switch_is_independent_and_the_address_stays_private() {
    use crate::settings::general::{CONTROL_WITHOUT_WIFI, NETWORK, PHONE_CONTROL};
    let mut p = Person::new(1);
    p.tv.found(vec![&NETWORK, &PHONE_CONTROL, &BLUETOOTH]);
    p.press(&[Key::Menu])
        .open(&["System", "Keyboards & Controllers"]);
    let rows = p.page().rows;
    assert!(rows.iter().all(|r| r.title != CONTROL_WITHOUT_WIFI.title));
    p.press(&[Key::Back]).open(&["Phones"]);
    p.go_to(CONTROL_WITHOUT_WIFI.title);
    assert!(!p.tv.remote_enabled());
    p.press(&[Key::Right]);
    assert!(p.tv.remote_enabled() && !p.tv.radio_enabled());
    p.tv.remote_address(Some([0xC3; 6]));
    let start = Instant::now();
    let order = r#"{"order":"bluetooth-remote"}"#;
    assert!(p.tv.answer(order, start).0[0].contains("C3:C3"));
    for query in ["settings", "screen", "state", "focus"] {
        let reply = p.tv.answer(&format!(r#"{{"order":"{query}"}}"#), start);
        assert!(!reply.0.join("").contains("C3:C3"));
    }
    let path = CONTROL_WITHOUT_WIFI.path;
    let refused = p.tv.answer(
        &format!(r#"{{"order":"set","path":"{path}","value":0}}"#),
        start,
    );
    assert!(refused.1.is_none() && p.tv.remote_enabled());
    p.press(&[Key::Left]);
    assert!(!p.tv.remote_enabled());
    assert!(p.tv.answer(order, Instant::now()).0[0].contains("false"));
}

#[test]
fn a_paired_controller_can_wake_without_network_or_input_devices() {
    let now = Instant::now();
    let settings =
        Settings::read("network = Off\ncontrol_without_wifi = On\npower_mode = Quick Start\n");
    let mut tv = Tv::asleep(settings, now);
    tv.found(vec![&NETWORK, &PHONE_CONTROL, &BLUETOOTH]);
    assert!(tv.remote_enabled() && !tv.radio_enabled());
    assert!(tv.obstacle(&PHONE_CONTROL).is_none());
    assert!(matches!(tv.press(Key::On, now), Some(Order::Wake(_))));
    assert!(tv.remote_enabled());
    assert_eq!(tv.press(Key::Off, now), Some(Order::Sleep));
    assert!(tv.remote_enabled());
    tv.change(&PHONE_CONTROL, 0, now);
    assert!(!tv.remote_enabled());
    assert_eq!(tv.value(&NETWORK), 0);
}
