// SPDX-License-Identifier: GPL-2.0-or-later
//! What of a phone's typing reaches the desktop, how fast, and what is done only once.
use super::super::Key;
use super::super::tests::{draw, opened, tv};
use super::*;
use lumo_line::hid::Input;
use lumo_line::pointer;
use lumo_line::typing::Typed;
use std::time::Duration;

fn put(tv: &mut Tv, words: &str, now: Instant) -> Result<(), &'static str> {
    tv.type_in_desktop(&Batch::read(words).unwrap(), now)
}

/// Its texts, with `#` and the number for a key.
fn heard(tv: &mut Tv, now: Instant) -> String {
    let word = |ask| match ask {
        Ask::Type(Typed::Char(char)) => char.to_string(),
        Ask::Type(Typed::Stroke(stroke)) => format!("#{}", stroke.code()),
        _ => panic!("nothing else was sent"),
    };
    tv.desktop_reports(now).into_iter().map(word).collect()
}

#[test]
fn a_repeated_batch_is_a_success_and_typed_once() {
    let now = Instant::now();
    let (mut tv, _) = opened(now);
    for _ in 0..2 {
        assert_eq!(put(&mut tv, "5 1 S 2 a€ K 28 0 S 1 b", now), Ok(()));
    }
    assert_eq!(heard(&mut tv, now), "a€#28b");
    assert_eq!(put(&mut tv, "5 3 S 1 c", now), Ok(()));
    assert_eq!(put(&mut tv, "5 2 S 1 d", now), Ok(()));
    assert_eq!(heard(&mut tv, now), "c", "an earlier number is an old one");
    // Also after a menu has come over the desktop, where a new one is refused.
    tv.press(Key::Menu, now);
    tv.release();
    assert_eq!(put(&mut tv, "5 3 S 1 c", now), Ok(()));
    assert_eq!(put(&mut tv, "5 4 S 1 e", now), Err("unavailable"));
    tv.press(Key::Menu, now);
    tv.release();
    draw(&mut tv);
    assert_eq!(
        put(&mut tv, "5 4 S 1 e", now),
        Ok(()),
        "it was not done before"
    );
    assert_eq!(heard(&mut tv, now), "e");
    // Seven more visits, and an eighth one that pushes the first out.
    for visit in 10..17 {
        put(&mut tv, &format!("{visit} 1 K 15 0"), now).unwrap();
    }
    heard(&mut tv, now);
    put(&mut tv, "5 4 S 1 e", now).unwrap();
    assert_eq!(heard(&mut tv, now), "");
    put(&mut tv, "17 1 K 15 0", now).unwrap();
    put(&mut tv, "5 4 S 1 e", now).unwrap();
    assert_eq!(heard(&mut tv, now), "#15e");
}

#[test]
fn a_long_text_goes_in_small_parts_and_a_click_waits_behind_it() {
    let now = Instant::now();
    let (mut tv, _) = opened(now);
    put(&mut tv, "1 1 S 20 abcdefghijklmnopqrst", now).unwrap();
    let click = pointer::Batch::read("1 1 D 1").unwrap();
    assert!(tv.touchpad(click, now).unwrap().is_none());
    assert_eq!(heard(&mut tv, now), "abcdefgh");
    let next = now + crate::refresh::PICTURE;
    assert_eq!(tv.desktop_typing_at(), Some(next));
    assert!(tv.next().is_some_and(|at| at <= next));
    assert_eq!(heard(&mut tv, next), "ijklmnop");
    let mut rest = tv.desktop_reports(next + crate::refresh::PICTURE);
    let press = Input::Key {
        code: 272,
        value: 1,
    };
    assert!(rest.pop() == Some(Ask::Input(press)));
    assert_eq!(rest.len(), 4);
    assert_eq!(tv.desktop_typing_at(), None);
}

#[test]
fn what_waits_is_dropped_when_a_menu_takes_the_keys() {
    let now = Instant::now();
    let (mut tv, _) = opened(now);
    let long = format!("1 1 S 256 {}", "x".repeat(256));
    put(&mut tv, &long, now).unwrap();
    heard(&mut tv, now);
    tv.press(Key::Menu, now);
    tv.release();
    assert_eq!(heard(&mut tv, now), "");
    assert_eq!(tv.desktop_typing_at(), None);
    tv.press(Key::Menu, now);
    tv.release();
    draw(&mut tv);
    assert_eq!(heard(&mut tv, now), "");
    // More than can wait is refused as a whole and can come again later.
    for seq in 2..10 {
        let more = long.replacen("1 1", &format!("1 {seq}"), 1);
        assert_eq!(put(&mut tv, &more, now), Ok(()));
    }
    assert_eq!(put(&mut tv, "1 10 S 1 y", now), Err("busy"));
    for _ in 0..256 {
        assert_eq!(heard(&mut tv, now), "xxxxxxxx");
    }
    assert_eq!(put(&mut tv, "1 10 S 1 y", now), Ok(()));
    assert_eq!(heard(&mut tv, now), "y");
}

#[test]
fn a_text_that_keeps_the_tv_on_is_typed_and_a_key_only_keeps_it_on() {
    let now = Instant::now();
    let late = now + Duration::from_secs(9 * 60 + 30);
    for (words, typed) in [("1 1 S 1 a", "a"), ("1 1 K 28 0", "")] {
        let (mut tv, _) = opened(now);
        tv.pass(late);
        put(&mut tv, words, late).unwrap();
        assert_eq!(tv.notice.as_ref().unwrap().0, "The TV stays on.");
        assert_eq!(heard(&mut tv, late), typed);
    }
}

#[test]
fn there_is_no_keyboard_before_the_first_picture_or_without_a_desktop() {
    let now = Instant::now();
    let mut tv = tv(now);
    assert_eq!(put(&mut tv, "1 1 S 1 a", now), Err("unavailable"));
    tv.act_in_hub(Key::Ok, false, now);
    draw(&mut tv);
    assert!(tv.desktop_shown());
    assert_eq!(put(&mut tv, "1 1 S 1 a", now), Err("unavailable"));
    assert!(tv.desktop_reports(now).is_empty());
}
