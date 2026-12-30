// SPDX-License-Identifier: GPL-2.0-or-later
//! The page that says what the optional desktop may reach.
use super::*;
use crate::settings::desktop::{HOME_NETWORK, INTERNET};

#[test]
fn only_an_installed_desktop_has_a_page_and_both_switches_start_off() {
    let mut p = Person::new(1);
    p.press(&[Key::Menu]).open(&["System"]);
    assert!(p.page().rows.iter().all(|row| row.title != "Desktop"));
    p.tv.desktop_installed(true);
    p.open(&["Desktop"]);
    assert_eq!(p.row().title, INTERNET.title);
    assert_eq!(p.row().value, Value::Switch(false));
    p.press(&[Key::Down]);
    assert_eq!(p.row().title, HOME_NETWORK.title);
    assert!(!p.row().works);
    p.press(&[Key::Right]);
    assert_eq!(p.tv.value(&HOME_NETWORK), 0);

    p.press(&[Key::Up, Key::Right, Key::Down, Key::Right]);
    let saved = Settings::read(&p.tv.settings().text());
    for setting in [&INTERNET, &HOME_NETWORK] {
        assert_eq!(saved.value(setting, p.tv.input()), 1, "{}", setting.path);
    }
    // The home network never outlives the Internet.
    p.press(&[Key::Up, Key::Left, Key::Right]);
    assert_eq!((p.tv.value(&INTERNET), p.tv.value(&HOME_NETWORK)), (1, 0));
}
