// SPDX-License-Identifier: GPL-2.0-or-later
//! The rows of System and what is behind them, above all the page Phones with Add a Phone. The
//! other programs are only their answers here. `tv::setup` has the tests with a code.
use super::*;

/// What was a row of the long list has its place, and each setting is still there once.
#[test]
fn system_is_short_and_nothing_is_missing() {
    use crate::settings::general::{
        BLUETOOTH, CONTROL_WITHOUT_WIFI, HUB, PLAYER, ROOT_ACCESS, SOFTWARE_UPDATE,
    };
    let mut person = Person::new(1);
    let parts = [
        &NETWORK,
        &PHONE_CONTROL,
        &HUB,
        &PLAYER,
        &GOOGLE_TERMS,
        &BLUETOOTH,
        &ROOT_ACCESS,
        &SOFTWARE_UPDATE,
    ];
    person.tv.found(parts.to_vec());
    person.tv.found_original();
    person.press(&[Key::Menu]).open(&["System"]).wait(400);
    let titles = |person: &Person| -> Vec<String> {
        let rows = person.page().rows.into_iter();
        rows.map(|row| row.title).collect()
    };
    let system = [
        "Network",
        "Phones",
        "Keyboards & Controllers",
        "Apps",
        "Time & Language",
        "Power",
        "Software Update",
        "About This TV",
    ];
    assert_eq!(titles(&person), system);
    let mut seen = Vec::new();
    for page in system {
        person.open(&[page]).wait(400);
        assert_eq!(person.page().title, page);
        seen.extend(titles(&person));
        person.press(&[Key::Back]);
    }
    for title in [
        "Lumo Hub",
        "Lumo Player",
        "Google Chromecast",
        "Menu Language",
        "Time Zone",
        "Power Mode",
        "Auto Power Off",
        "Power Indicator",
        "Restart",
        "Name of the TV",
        "Version",
        "Root Access",
        "Original System",
        "Reset to Factory Settings",
    ] {
        assert!(seen.iter().any(|row| row == title), "{title}: {seen:?}");
    }
    let listed = index::list(&person.tv);
    for (setting, page) in [
        (&PHONE_CONTROL, "Phones"),
        (&CONTROL_WITHOUT_WIFI, "Phones"),
        (&BLUETOOTH, "Keyboards & Controllers"),
        (&crate::settings::general::LANGUAGE, "Time & Language"),
        (&crate::settings::general::POWER_MODE, "Power"),
    ] {
        let mut found = listed.iter().filter(|listed| listed.title == setting.title);
        assert_eq!(found.next().unwrap().pages, ["System", page]);
        assert!(found.next().is_none(), "{}", setting.title);
    }
}

#[test]
fn a_program_has_a_switch_only_if_it_is_there() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]).open(&["System"]);
    let count = person.page().rows.len();
    person.tv.found(vec![&NETWORK, &PHONE_CONTROL]);
    assert_eq!(person.page().rows.len(), count + 2);
    person.open(&["Phones"]);
    assert_eq!(person.row().title, "Add a Phone");
    person.open(&["Phone Control"]);
    assert_eq!(person.tv.value(&PHONE_CONTROL), 0);
    // The rows of the program come back above the switch, and one more OK is still for it.
    person.press(&[Key::Ok]);
    assert_eq!(person.tv.value(&PHONE_CONTROL), 1);
    assert_eq!(person.row().title, "Phone Control");
    person
        .press(&[Key::Back])
        .open(&["Network", "Network"])
        .press(&[Key::Back])
        .open(&["Phones"]);
    assert_eq!(person.row().title, "Add a Phone", "a phone may need none");
    person.go_to("Phone Control");
    assert!(!person.row().works && person.page().help.contains("network"));
    // The switch keeps its place for the time when the network is back.
    assert_eq!(person.tv.value(&PHONE_CONTROL), 1);
}

#[test]
fn rear_buttons_add_a_phone_and_remove_a_lost_one() {
    use lumo_line::page::{Order as AskFor, Page as Sheet, Row as Item, Value as Kind};
    const SELECT: Key = Key::Button(Button::Input);
    let mut owner = Person::new(1);
    owner.tv.found(vec![&NETWORK, &PHONE_CONTROL]);
    owner.programs = Box::new(|ask| {
        let AskFor::Page(id) = &ask.order else {
            panic!("navigation never changes a setting")
        };
        let row = match (ask.part.path, id.as_str()) {
            ("lumo/network", _) => Item::new("first", "Ready", Kind::Fact("".into())),
            ("lumo/phone_control", "") => {
                let id = "remove a".into();
                let summary = "Remove".into();
                Item::new("a", "Lab phone", Kind::Page { id, summary })
            }
            ("lumo/phone_control", "remove a") => Item::new("back", "Cancel", Kind::Leave),
            _ => return None,
        };
        let title = match id.as_str() {
            "wifi" => "Wi-Fi",
            "remove a" => "Remove This Device?",
            _ => ask.part.title,
        };
        Some(
            Sheet {
                title: title.into(),
                rows: vec![row],
                ..Sheet::default()
            }
            .lines(id),
        )
    });
    let before = owner.tv.settings().text();
    let choose = |owner: &mut Person, name: &str| {
        for _ in 0..=owner.page().rows.len() {
            if owner.page().row().is_some_and(|r| r.title == name) {
                owner.press(&[SELECT]);
                return;
            }
            owner.press(&[DOWN]);
        }
        panic!("missing {name}");
    };
    owner.press(&[SELECT, UP, SELECT]);
    choose(&mut owner, "System");
    choose(&mut owner, "Phones");
    let titles: Vec<_> = owner.page().rows.into_iter().map(|r| r.title).collect();
    assert_eq!(titles, ["Add a Phone", "Lab phone", "Phone Control"]);
    choose(&mut owner, "Add a Phone");
    assert_eq!(owner.page().title, "Add a Phone");
    assert_eq!(owner.page().about, "Lumo TV", "the name to look for");
    owner.wait(45_000);
    choose(&mut owner, "Use a Number");
    assert_eq!(owner.page().title, "Wi-Fi");
    // By way of the titles, back to the list of the phones.
    owner.press(&[UP, SELECT, UP, SELECT]);
    assert_eq!(owner.page().title, "Phones");
    choose(&mut owner, "Lab phone");
    assert_eq!(owner.page().title, "Remove This Device?");
    choose(&mut owner, "Cancel");
    assert_eq!(owner.row().title, "Lab phone");
    owner.press(&[Key::Exit]);
    assert!(owner.tv.menu().is_none());

    // A new TV begins with the same page, and there Not Now is enough to leave.
    owner.tv.offer_phone_setup(owner.now);
    assert_eq!(owner.page().title, "Add a Phone");
    assert!(owner.page().about.contains("Input selects"));
    choose(&mut owner, "Bluetooth");
    // A release says that this is not for a real TV. Here only the radio is missing.
    let why = if cfg!(feature = "bluetooth-setup") {
        "Bluetooth isn’t installed on this TV."
    } else {
        "available only in the virtual setup"
    };
    assert!(!owner.row().works && owner.page().help.contains(why));
    choose(&mut owner, "Not Now");
    assert!(owner.tv.menu().is_none());
    assert_eq!(owner.tv.settings().text(), before);
    assert_eq!(owner.tv.input(), Input::hdmi(1).unwrap());
    assert_eq!(owner.tv.volume(), 20);
    assert!(owner.orders.is_empty());
}

#[test]
fn adding_a_phone_respects_missing_or_disabled_extras_and_remote_exit() {
    let mut owner = Person::new(5);
    owner.press(&[Key::Menu]).open(&["System"]);
    let rows = owner.page().rows;
    assert!(rows.iter().all(|row| row.title != "Phones"));
    owner.tv.found(vec![&PHONE_CONTROL]);
    owner.open(&["Phones", "Add a Phone"]);
    assert!(!owner.row().works, "the program for the network is missing");
    owner.press(&[Key::Exit]);
    owner.tv.found(vec![&NETWORK, &PHONE_CONTROL]);
    owner.tv.change(&NETWORK, 0, owner.now);
    let before = owner.tv.settings().text();
    owner
        .press(&[Key::Menu])
        .open(&["System", "Phones", "Add a Phone"]);
    assert!(owner.row().works);
    assert_eq!(owner.row().value, Value::Page("Off".into()));
    owner.press(&[Key::Ok]);
    assert_eq!(owner.page().title, "Network");
    owner.press(&[Key::Back, Key::Back]);
    assert_eq!(owner.row().title, "Add a Phone");
    owner.press(&[Key::Exit]);
    assert!(owner.tv.menu().is_none());
    assert_eq!(owner.tv.settings().text(), before);
    // Without Phone Control there is nothing to add, and its switch has the focus.
    owner.tv.change(&PHONE_CONTROL, 0, owner.now);
    owner.press(&[Key::Menu]).open(&["System", "Phones"]);
    assert_eq!(owner.row().title, "Phone Control");
    owner.go_to("Add a Phone").press(&[Key::Ok]);
    assert_eq!(owner.page().title, "Phones");
    assert!(owner.page().help.contains("Turn it on first"));
}

#[test]
fn the_link_key_shows_how_to_pair_a_phone() {
    let mut person = Person::new(1);
    person.press(&[Key::Link]);
    assert!(person.tv.menu().is_none());
    let why = "Phone Control is not on this TV.";
    assert_eq!(person.tv.notice(), Some(why));
    person.tv.found(vec![&NETWORK, &PHONE_CONTROL]);
    // Nobody sees another page while the program takes its time.
    person.tv.press(Key::Link, person.now);
    assert!(person.tv.menu().unwrap().is_hidden());
    for open in [None, Some(Key::Input), Some(Key::Menu), Some(Key::Size)] {
        person.press(open.as_slice()).press(&[Key::Link]).wait(400);
        assert!(!person.tv.menu().unwrap().is_hidden());
        let titles = person.tv.menu().unwrap().titles(&person.tv);
        assert_eq!(titles, ["Menu", "System", "Phones"]);
        assert_eq!(person.row().title, "Add a Phone");
        person.press(&[Key::Back]);
        assert_eq!(person.row().title, "Phones");
        person.press(&[Key::Back]);
        assert_eq!(person.row().title, "System");
        person.press(&[Key::Back]);
        assert!(person.tv.menu().is_none());
    }
    // On the keyboard it does nothing.
    person
        .press(&[Key::Menu])
        .open(&["System", "About This TV", "Name of the TV"]);
    person.press(&[Key::Link]);
    assert!(person.tv.keyboard().is_some());
}
