// SPDX-License-Identifier: GPL-2.0-or-later
//! Who gets the reports of a keyboard and a mouse, and the page about missing ones.
use super::super::tests::{draw, opened, tv};
use super::super::{CARD, HUB, Row};
use super::*;
use crate::hid::Button;
use crate::input::Input as Source;
use lumo_line::radio::{Device, News, State};

const PRESS: Input = Input::Key { code: 30, value: 1 };

fn key(code: u16, value: i32, event: Option<Event>) -> Local {
    Local {
        report: Input::Key { code, value },
        event,
    }
}

fn letter() -> Local {
    key(30, 1, Some(Event::Text('a')))
}

fn title(tv: &Tv) -> String {
    tv.hub_frame().unwrap().page.title
}

fn tap(tv: &mut Tv, key: Key, now: Instant) {
    tv.act_in_hub(key, false, now);
    draw(tv);
}

fn bluetooth(tv: &mut Tv, kind: Kind, link: Link) {
    let device = Device {
        slot: 0,
        kind,
        name: "K".into(),
        battery: None,
        link,
    };
    tv.radio_news(News::State(State {
        devices: vec![device],
        ..State::default()
    }));
}

#[test]
fn what_means_something_else_to_the_tv_reaches_the_desktop_as_it_was() {
    let now = Instant::now();
    let (mut tv, _) = opened(now);
    assert!(tv.desktop_wish().unwrap().has_keys);
    let down = Press::Down;
    let locals = [
        key(1, 1, Some(Event::Key(Key::Back, down))),
        key(1, 0, Some(Event::Key(Key::Back, Press::Up))),
        key(102, 1, Some(Event::Boundary { end: false })),
        key(125, 1, None),
        letter(),
        key(272, 1, Some(Event::Button(Button::Left, down))),
        Input::Motion { dx: 1, dy: -1 }.into(),
        Input::Wheel { x: 0, y: 120 }.into(),
        Input::Cancel.into(),
    ];
    for local in locals {
        assert!(tv.hid_report(local, now).is_none());
    }
    // It repeats a held key itself.
    tv.hid_report(key(103, 2, Some(Event::Key(Key::Up, Press::Held))), now);
    assert!(tv.desktop_reports() == locals.map(|local| local.report));
    assert!(tv.desktop_reports().is_empty());
    assert!(tv.desktop_shown());
    assert_eq!(format!("{:?}", tv.desktop.reports), "Reports");
}

#[test]
fn keys_do_not_stay_down_while_a_lost_radio_is_cleaned_up() {
    let now = Instant::now();
    let (mut tv, _) = opened(now);
    tv.hid_report(letter(), now);
    let mut radio = crate::hid::radio::Radio::cut_off();
    assert!(radio.take(&mut tv, now).is_none());
    assert!(tv.desktop_reports() == [PRESS, Input::Cancel]);
    assert!(radio.counts_a_fault(), "it is no wanted stop");
}

#[test]
fn some_keys_stay_with_the_tv_but_none_can_stay_down_in_the_desktop() {
    let now = Instant::now();
    for (code, what) in [
        (113, Key::Mute),
        (114, Key::Quieter),
        (115, Key::Louder),
        (139, Key::Menu),
        (172, Key::Home),
    ] {
        let (mut tv, _) = opened(now);
        let volume = tv.volume();
        tv.hid_report(key(code, 1, Some(Event::Key(what, Press::Down))), now);
        assert!(tv.desktop_reports().is_empty());
        match what {
            Key::Menu => assert!(tv.menu().is_some()),
            Key::Home => assert!(!tv.desktop_shown()),
            Key::Louder | Key::Quieter => assert_ne!(tv.volume(), volume),
            _ => {}
        }
        let (mut tv, _) = opened(now);
        tv.hid_report(key(code, 0, Some(Event::Key(what, Press::Up))), now);
        assert!(tv.desktop_reports() == [Input::Key { code, value: 0 }]);
    }
}

#[test]
fn nothing_reaches_a_desktop_that_nobody_sees_or_that_is_covered() {
    let now = Instant::now();
    let ways: [fn(&mut Tv, Instant); 5] = [
        |tv, now| _ = tv.press(Key::Menu, now),
        |tv, now| _ = tv.press(Key::Input, now),
        |tv, now| _ = tv.press(Key::Back, now),
        |tv, now| _ = tv.show_open(Source::ALL[0], now),
        |tv, now| _ = tv.switch_off(now),
    ];
    for (i, leave) in ways.into_iter().enumerate() {
        let (mut tv, _) = opened(now);
        leave(&mut tv, now);
        assert!(!tv.desktop_wish().unwrap().has_keys, "{i}");
        tv.hid_report(letter(), now);
        assert!(tv.desktop_reports().is_empty(), "{i}");
    }
    // Before the first picture Back still stops the opening.
    let mut tv = tv(now);
    tap(&mut tv, Key::Ok, now);
    assert!(!tv.desktop_wish().unwrap().has_keys);
    tv.hid_report(key(1, 1, Some(Event::Key(Key::Back, Press::Down))), now);
    assert_eq!(tv.desktop_wish(), None);
}

#[test]
fn the_remote_alone_can_answer_a_window_and_leave() {
    let now = Instant::now();
    let (mut tv, ticket) = opened(now);
    for (what, code) in [(Key::Right, 106), (Key::Ok, 28)] {
        tv.press(what, now);
        tv.release();
        let expected = [1, 0].map(|value| Input::Key { code, value });
        assert!(tv.desktop_reports() == expected);
    }
    tv.press(Key::Back, now);
    let wish = tv.desktop_wish().unwrap();
    assert_eq!((wish.ticket, wish.is_visible), (ticket, false));
    assert!(tv.desktop_reports().is_empty());
}

#[test]
fn typing_keeps_the_tv_on_and_the_key_that_does_so_is_not_typed() {
    let now = Instant::now();
    let (mut tv, _) = opened(now);
    // The warning of an idle TV comes a minute before it turns off.
    let late = now + std::time::Duration::from_secs(9 * 60 + 30);
    tv.pass(late);
    tv.hid_report(letter(), late);
    assert!(tv.desktop_reports().is_empty());
    assert_eq!(tv.notice.as_ref().unwrap().0, "The TV stays on.");
    tv.hid_report(letter(), late);
    assert!(tv.desktop_reports() == [PRESS]);
}

#[test]
fn without_a_keyboard_a_page_comes_first_and_gives_way_to_one() {
    let now = Instant::now();
    let asked = || {
        let mut tv = tv(now);
        tv.wired_controls(false);
        tap(&mut tv, Key::Ok, now);
        assert_eq!(title(&tv), "Desktop needs a keyboard and a mouse");
        assert_eq!(tv.desktop_wish(), None);
        tv
    };
    let on_card = |tv: &Tv| {
        tv.hub
            .as_ref()
            .unwrap()
            .row()
            .map(|row: &Row| row.id == CARD)
    };
    for key in [Key::Ok, Key::Back] {
        let mut tv = asked();
        tap(&mut tv, key, now);
        assert_eq!(tv.desktop_wish(), None);
        assert_eq!(on_card(&tv), Some(true));
    }
    let mut tv = asked();
    tap(&mut tv, Key::Down, now);
    tap(&mut tv, Key::Ok, now);
    assert!(tv.desktop_shown());

    let mut tv = asked();
    tv.pass(now);
    assert!(!tv.desktop_shown());
    tv.wired_controls(true);
    tv.pass(now);
    assert!(tv.desktop_shown());
    assert!(tv.hub.as_ref().unwrap().sheet.is_none());
}

#[test]
fn a_paired_mouse_counts_also_while_it_rests() {
    let now = Instant::now();
    for (kind, link, counts) in [
        (Kind::Mouse, Link::Connected, true),
        (Kind::Keyboard, Link::Asleep, true),
        (Kind::Mouse, Link::Nearby, false),
        (Kind::Controller, Link::Connected, false),
    ] {
        let mut tv = tv(now);
        tv.wired_controls(false);
        tv.found(vec![&HUB, &BLUETOOTH]);
        tv.settings.set(&BLUETOOTH, Source::APP, 1);
        bluetooth(&mut tv, kind, link);
        assert_eq!(tv.has_controls(), counts);
    }
}

#[test]
fn the_page_has_a_translation() {
    use crate::language::{Language, check, speak, tell};
    for page in [true, false].map(page) {
        let rows = page.rows.into_iter().flat_map(|row| [row.title, row.help]);
        for text in rows.chain([page.title]) {
            speak(Language::Spanish, || tell(&text));
            speak(Language::French, || tell(&text));
        }
    }
    assert_eq!(check::missing(), Vec::<String>::new());
}
