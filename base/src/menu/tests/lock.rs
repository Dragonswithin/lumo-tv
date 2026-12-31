// SPDX-License-Identifier: GPL-2.0-or-later
//! An owner chooses a PIN and what it locks.
use super::*;

fn hdmi(number: u8) -> Input {
    Input::hdmi(number).unwrap()
}

/// Somebody who has just chosen the PIN 4711.
fn owner() -> Person {
    let mut person = Person::new(1);
    let page = ["Inputs", "Locked Inputs", "Choose a PIN"];
    person.press(&[Key::Menu]).open(&page).type_text("4711");
    person
}

fn titles(person: &Person) -> Vec<String> {
    let rows = person.page().rows.into_iter();
    rows.map(|row| row.title).collect()
}

#[test]
fn a_pin_comes_before_the_locks() {
    let mut person = Person::new(1);
    person
        .press(&[Key::Menu])
        .open(&["Inputs", "Locked Inputs"]);
    assert_eq!(titles(&person), ["Choose a PIN"]);
    // One that is too short stays on the keyboard.
    person.press(&[Key::Ok]).type_text("471");
    assert!(person.tv.keyboard().is_some());
    person.type_text("1");
    let sockets = ["HDMI-1", "HDMI-2", "HDMI-3", "HDMI-4", "HDMI-5"];
    let all = [&sockets[..], &["Change PIN", "Remove PIN and Locks"]].concat();
    assert_eq!(titles(&person), all);
    assert_eq!(person.row().title, "HDMI-1");
    person.press(&[Key::Down, Key::Ok, Key::Down, Key::Right]);
    assert!(
        [2, 3]
            .iter()
            .all(|number| person.tv.is_locked(hdmi(*number)))
    );
    person.press(&[Key::Left]);
    assert!(!person.tv.is_locked(hdmi(3)));
    person.press(&[Key::Back]).go_to("Locked Inputs");
    assert_eq!(person.row().value, Value::Page("1".into()));
}

#[test]
fn one_socket_stays_open() {
    let mut person = owner();
    for _ in 0..5 {
        person.press(&[Key::Ok, Key::Down]);
    }
    assert!((1..=4).all(|number| person.tv.is_locked(hdmi(number))));
    assert!(!person.tv.is_locked(hdmi(5)));
    person.go_to("HDMI-5").press(&[Key::Right]);
    assert!(!person.tv.is_locked(hdmi(5)) && !person.row().works);
    // The one on the screen stays there, although it has a lock now.
    assert_eq!(person.tv.input(), hdmi(1));
}

#[test]
fn the_page_needs_the_pin_again_after_somebody_has_left_it() {
    let mut person = owner();
    person.press(&[Key::Back]);
    for (pin, title) in [("0000", None), ("4711", Some("Locked Inputs"))] {
        if person.tv.keyboard().is_none() {
            person.open(&["Locked Inputs"]);
        }
        assert!(person.tv.keyboard().unwrap().is_pin());
        person.type_text(pin);
        assert_eq!(person.tv.keyboard().is_none(), title.is_some());
        if let Some(title) = title {
            assert_eq!(person.page().title, title);
        }
    }
    // Back on the keyboard leads to the page before, not to an empty question.
    person.press(&[Key::Back]).open(&["Locked Inputs"]);
    person.press(&[Key::Back]);
    assert_eq!(person.page().title, "Inputs");
}

#[test]
fn another_pin_keeps_the_locks_and_none_opens_all() {
    let mut person = owner();
    person.press(&[Key::Down, Key::Ok]).open(&["Change PIN"]);
    person.type_text("12345678");
    assert!(person.tv.is_locked(hdmi(2)));
    person.press(&[Key::Back]).open(&["Locked Inputs"]);
    person.type_text("4711");
    assert!(person.tv.keyboard().is_some(), "the old one is wrong now");
    person.type_text("12345678");
    person.open(&["Remove PIN and Locks"]);
    assert!(!person.tv.is_locked(hdmi(2)));
    assert_eq!(person.page().title, "Inputs");
    person.open(&["Locked Inputs"]);
    assert_eq!(titles(&person), ["Choose a PIN"]);
}

#[test]
fn a_reset_in_the_menu_needs_the_pin() {
    let mut person = owner();
    let reset = [
        "System",
        "About This TV",
        "Reset to Factory Settings",
        "Reset",
    ];
    person.press(&[Key::Exit, Key::Menu]).open(&reset);
    assert_eq!(person.orders, []);
    person.type_text("4711");
    assert_eq!(person.orders, [Order::Reset]);
}

#[test]
fn chromecast_can_have_a_lock_behind_the_terms() {
    let mut person = owner();
    person.press(&[Key::Exit]);
    person.tv.found(vec![&NETWORK, &GOOGLE_TERMS]);
    person
        .press(&[Key::Menu])
        .open(&["Inputs", "Locked Inputs"]);
    person.type_text("4711").open(&["Chromecast"]);
    assert!(person.tv.is_locked(Input::CAST));
    person.press(&[Key::Exit]);
    person.tv.change(&CURRENT_INPUT, 5, person.now);
    assert_eq!(person.page().title, "Use Chromecast?");
    person.press(&[Key::Down, Key::Ok]);
    assert_eq!(person.tv.value(&GOOGLE_TERMS), 1);
    assert!(person.tv.keyboard().unwrap().is_pin());
    person.type_text("4711");
    assert_eq!(person.tv.input(), Input::CAST);
    // Taking the yes back leads to an open input.
    person.tv.change(&GOOGLE_TERMS, 0, person.now);
    assert_eq!(person.tv.input(), hdmi(1));
}

#[test]
fn the_question_leaves_the_picture_alone_after_a_while() {
    let mut person = owner();
    person.press(&[Key::Down, Key::Down, Key::Ok, Key::Exit]);
    person.tv.change(&CURRENT_INPUT, 2, person.now);
    assert!(person.tv.keyboard().is_some());
    assert!(person.wait(31_000).tv.menu().is_none());
}

#[test]
fn only_an_owner_changes_the_hub_lock() {
    let mut person = owner();
    person.tv.found(vec![&crate::settings::general::HUB]);
    person.go_to("Lumo Hub").press(&[Key::Right]);
    assert!(person.tv.hub_locked());
    person.press(&[Key::Left]);
    assert!(!person.tv.hub_locked());
    person.press(&[Key::Ok, Key::Back]).go_to("Locked Inputs");
    assert_eq!(person.row().value, Value::Page("1".into()));
    person.open(&["Locked Inputs"]).type_text("7400");
    assert!(person.tv.hub_locked() && person.tv.keyboard().is_some());
    person.type_text("4711").open(&["Remove PIN and Locks"]);
    assert!(!person.tv.hub_locked());
}
