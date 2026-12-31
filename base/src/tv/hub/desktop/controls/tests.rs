// SPDX-License-Identifier: GPL-2.0-or-later
//! Who gets the reports of a keyboard, a mouse and a phone's touchpad, and the page about
//! missing controls.
use super::super::tests::{draw, opened, tv};
use super::super::{CARD, HUB, Row};
use super::*;
use crate::hid::Button;
use crate::input::Input as Source;
use lumo_line::pointer::Batch;
use lumo_line::radio::{Device, News, State};
use std::time::Duration;

const PRESS: Input = Input::Key { code: 30, value: 1 };

fn heard(tv: &mut Tv) -> Vec<Input> {
    let report = |ask| match ask {
        Ask::Input(report) => report,
        _ => panic!("nobody has typed on a phone"),
    };
    let asks = tv.desktop_reports(Instant::now());
    asks.into_iter().map(report).collect()
}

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
    assert!(heard(&mut tv) == locals.map(|local| local.report));
    assert!(heard(&mut tv).is_empty());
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
    assert!(heard(&mut tv) == [PRESS, Input::Cancel]);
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
        assert!(heard(&mut tv).is_empty());
        match what {
            Key::Menu => assert!(tv.menu().is_some()),
            Key::Home => assert!(!tv.desktop_shown()),
            Key::Louder | Key::Quieter => assert_ne!(tv.volume(), volume),
            _ => {}
        }
        let (mut tv, _) = opened(now);
        tv.hid_report(key(code, 0, Some(Event::Key(what, Press::Up))), now);
        assert!(heard(&mut tv) == [Input::Key { code, value: 0 }]);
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
        assert!(heard(&mut tv).is_empty(), "{i}");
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
        assert!(heard(&mut tv) == expected);
    }
    tv.press(Key::Back, now);
    let wish = tv.desktop_wish().unwrap();
    assert_eq!((wish.ticket, wish.is_visible), (ticket, false));
    assert!(heard(&mut tv).is_empty());
}

#[test]
fn typing_keeps_the_tv_on_and_the_key_that_does_so_is_not_typed() {
    let now = Instant::now();
    let (mut tv, _) = opened(now);
    // The warning of an idle TV comes a minute before it turns off.
    let late = now + Duration::from_secs(9 * 60 + 30);
    tv.pass(late);
    tv.hid_report(letter(), late);
    assert!(heard(&mut tv).is_empty());
    assert_eq!(tv.notice.as_ref().unwrap().0, "The TV stays on.");
    tv.hid_report(letter(), late);
    assert!(heard(&mut tv) == [PRESS]);
}

/// A batch of a phone, with its visit and its number in front.
fn touch(tv: &mut Tv, words: &str, now: Instant) {
    let order = tv.touchpad(Batch::read(words).unwrap(), now).unwrap();
    assert!(order.is_none());
}

const LEFT: [Input; 2] = [
    Input::Key {
        code: 272,
        value: 1,
    },
    Input::Key {
        code: 272,
        value: 0,
    },
];

#[test]
fn a_phones_touchpad_is_a_mouse_in_the_desktop() {
    let now = Instant::now();
    let (mut tv, _) = opened(now);
    assert!(tv.pointer_available());
    touch(&mut tv, "1 1 D 1 U 1 W 0 -120 D 2 U 2 M 40 -8", now);
    let mut first = heard(&mut tv);
    // The first part of the movement, and the rest with the next three pictures.
    assert!(matches!(
        first.pop(),
        Some(Input::Motion { dx: 10, dy: -2 })
    ));
    let right = [1, 0].map(|value| Input::Key { code: 273, value });
    let expected = [LEFT[0], LEFT[1], Input::Wheel { x: 0, y: -120 }];
    assert!(first[..3] == expected && first[3..] == right);
    let mut moved = [10, -2];
    for step in 1..=4 {
        tv.pass(now + crate::refresh::PICTURE * step);
        for report in heard(&mut tv) {
            let Input::Motion { dx, dy } = report else {
                panic!("only a movement was left")
            };
            moved = [moved[0] + dx, moved[1] + dy];
        }
    }
    assert_eq!(moved, [40, -8]);
    assert!(tv.desktop_shown(), "the second button is no Back");
}

#[test]
fn a_button_of_the_phone_never_stays_down_and_a_key_of_the_keyboard_does() {
    let now = Instant::now();
    let ways: [fn(&mut Tv, Instant); 4] = [
        |tv, now| touch(tv, "1 2 X", now),
        |tv, now| touch(tv, "2 1", now),
        |tv, now| _ = tv.pass(now + Duration::from_secs(1)),
        // Whoever takes the remote stops the touchpad. The volume leaves no other trace.
        |tv, now| _ = tv.press(Key::Louder, now),
    ];
    for (i, release) in ways.into_iter().enumerate() {
        let (mut tv, _) = opened(now);
        tv.hid_report(key(29, 1, None), now);
        touch(&mut tv, "1 1 D 1", now);
        let control = Input::Key { code: 29, value: 1 };
        assert!(heard(&mut tv) == [control, LEFT[0]], "{i}");
        release(&mut tv, now);
        assert!(heard(&mut tv) == [LEFT[1]], "{i}");
        assert!(heard(&mut tv).is_empty(), "{i}");
    }
    // A key of the keyboard doesn't end a drag. A new press after a cancel is a new one.
    let (mut tv, _) = opened(now);
    touch(&mut tv, "1 1 D 1", now);
    tv.hid_report(key(29, 1, None), now);
    heard(&mut tv);
    touch(&mut tv, "1 2 X D 1", now);
    assert!(heard(&mut tv) == [LEFT[1], LEFT[0]]);
}

#[test]
fn a_menu_over_the_desktop_gets_the_touchpad_and_the_desktop_no_late_release() {
    let now = Instant::now();
    let (mut tv, _) = opened(now);
    touch(&mut tv, "1 1 D 1", now);
    heard(&mut tv);
    tv.press(Key::Menu, now);
    tv.release();
    // It has let go of everything itself.
    assert!(!tv.desktop_wish().unwrap().has_keys);
    assert!(heard(&mut tv).is_empty());
    assert!(tv.pointer_available());
    touch(&mut tv, "1 2 M 40 40 U 1", now);
    assert!(tv.pointer().is_some() && heard(&mut tv).is_empty());
    tv.press(Key::Menu, now);
    tv.release();
    draw(&mut tv);
    assert!(tv.menu().is_none() && tv.desktop_shown() && tv.pointer_available());
    assert!(heard(&mut tv).is_empty());

    // Before its first picture it has nothing to click on.
    let mut tv = super::super::tests::tv(now);
    tap(&mut tv, Key::Ok, now);
    assert!(tv.desktop_shown() && !tv.pointer_available());
    assert!(tv.touchpad(Batch::read("1 1 D 1").unwrap(), now).is_err());
}

#[test]
fn the_touchpad_keeps_the_tv_on_and_the_click_that_does_so_goes_nowhere() {
    let now = Instant::now();
    let (mut tv, _) = opened(now);
    let late = now + Duration::from_secs(9 * 60 + 30);
    tv.pass(late);
    touch(&mut tv, "1 1 D 1 U 1", late);
    assert!(heard(&mut tv).is_empty());
    assert_eq!(tv.notice.as_ref().unwrap().0, "The TV stays on.");
    touch(&mut tv, "1 2 D 1 U 1", late);
    assert!(heard(&mut tv) == LEFT);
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
