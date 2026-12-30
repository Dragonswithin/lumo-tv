// SPDX-License-Identifier: GPL-2.0-or-later
//! Who can allow the Internet, and what happens to the desktop under the question.
use super::super::tests::{draw, opened};
use super::super::{CARD, Key};
use super::*;
use crate::hid::Local;
use crate::input::Input as Source;
use crate::language::{Language, check, speak, tell};
use lumo_line::hid::Input as Report;

fn title(tv: &Tv) -> String {
    tv.hub_frame().unwrap().page.title
}

fn access(tv: &mut Tv) -> Access {
    tv.desktop_wish().unwrap().access
}

/// The question is on the screen, and its time to read is over at the second moment.
fn asked() -> (Tv, u64, Instant, Instant) {
    let start = Instant::now();
    let (mut tv, ticket) = opened(start);
    tv.desktop_wants_internet(ticket, start);
    draw(&mut tv);
    assert_eq!(title(&tv), page().title);
    (tv, ticket, start, start + READING)
}

#[test]
fn only_allow_allows_it_and_never_the_home() {
    let (mut tv, _, _, now) = asked();
    // Somebody had it once, and an old file can still say so.
    tv.settings.set(&HOME_NETWORK, Source::APP, 1);
    assert_eq!(access(&mut tv), Access::Nothing);
    tv.act_in_hub(Key::Down, false, now);
    draw(&mut tv);
    assert_eq!(access(&mut tv), Access::Nothing);
    tv.act_in_hub(Key::Ok, false, now);
    assert!(tv.desktop_shown());
    assert_eq!(access(&mut tv), Access::Internet);
    tv.change(&HOME_NETWORK, 1, now);
    assert_eq!(access(&mut tv), Access::InternetAndHome);
    tv.change(&INTERNET, 0, now);
    assert_eq!(access(&mut tv), Access::Nothing);
    tv.change(&INTERNET, 1, now);
    assert_eq!(access(&mut tv), Access::Internet);
}

#[test]
fn every_other_way_allows_nothing() {
    for key in [Key::Ok, Key::Back] {
        let (mut tv, ticket, _, now) = asked();
        tv.act_in_hub(key, false, now);
        assert!(tv.desktop_shown());
        let wish = tv.desktop_wish().unwrap();
        assert_eq!((wish.ticket, wish.access), (ticket, Access::Nothing));
    }
    let ways: [fn(&mut Tv, Instant); 3] = [
        |tv, now| _ = tv.act_in_hub(Key::Exit, false, now),
        |tv, now| _ = tv.show_open(Source::ALL[0], now),
        |tv, now| _ = tv.switch_off(now),
    ];
    for leave in ways {
        let (mut tv, _, _, now) = asked();
        leave(&mut tv, now);
        let wish = tv.desktop_wish().unwrap();
        assert!(!wish.is_visible && !tv.desktop_shown());
        assert_eq!(wish.access, Access::Nothing);
    }
}

#[test]
fn a_key_that_was_meant_for_the_desktop_answers_nothing() {
    let (mut tv, _, start, now) = asked();
    let early = now - Duration::from_millis(1);
    for key in [Key::Ok, Key::Down, Key::Ok] {
        tv.act_in_hub(key, false, early);
    }
    assert_eq!(title(&tv), page().title);
    assert_eq!(tv.hub.as_ref().unwrap().focus, Some(0));
    // Nobody has to wait for the way out.
    tv.act_in_hub(Key::Back, false, start);
    assert!(tv.desktop_shown());
}

#[test]
fn the_desktop_goes_on_below_without_the_keys() {
    let (mut tv, ticket, _, now) = asked();
    let wish = tv.desktop_wish().unwrap();
    assert_eq!((wish.ticket, wish.is_visible), (ticket, true));
    assert!(!wish.has_keys);
    let letter = Local::from(Report::Key { code: 30, value: 1 });
    assert!(!tv.desktop_takes(letter, now));
    assert_eq!(tv.foreground(), None);
    // It can end by itself. Then there is nothing to allow any more.
    tv.desktop_ended(ticket, None, now);
    assert!(!tv.desktop_shown());
    assert_eq!(tv.desktop_wish(), None);
    let row = tv.hub.as_ref().unwrap().row().unwrap().id.clone();
    assert_eq!(row, CARD);
}

#[test]
fn the_question_waits_until_somebody_sees_the_desktop() {
    let now = Instant::now();
    let (mut tv, ticket) = opened(now);
    tv.desktop_wants_internet(ticket + 1, now);
    assert!(tv.desktop_shown());
    // The page tried it while somebody left.
    tv.act_in_hub(Key::Back, false, now);
    let before = title(&tv);
    tv.desktop_wants_internet(ticket, now);
    assert_eq!(title(&tv), before);
    draw(&mut tv);
    tv.act_in_hub(Key::Ok, false, now);
    assert_eq!(title(&tv), page().title);

    // Meanwhile somebody has allowed it in the menu.
    let (mut tv, ticket) = opened(now);
    tv.change(&INTERNET, 1, now);
    tv.desktop_wants_internet(ticket, now);
    assert!(tv.desktop_shown());
    tv.change(&INTERNET, 0, now);
    tv.act_in_hub(Key::Back, false, now);
    draw(&mut tv);
    tv.act_in_hub(Key::Ok, false, now);
    assert!(tv.desktop_shown());
}

#[test]
fn no_phone_or_assistant_can_allow_it() {
    let now = Instant::now();
    let (mut tv, _) = opened(now);
    for setting in [&INTERNET, &HOME_NETWORK] {
        for value in ["1", "\"On\"", "true"] {
            let path = setting.path;
            let order = format!(r#"{{"order":"set","path":"{path}","value":{value}}}"#);
            let (lines, _) = tv.answer(&order, now);
            assert!(lines.concat().contains("failed"), "{lines:?}");
        }
    }
    assert_eq!(access(&mut tv), Access::Nothing);
}

#[test]
fn all_words_have_a_translation() {
    let page = page();
    let rows = page.rows.into_iter().flat_map(|row| [row.title, row.help]);
    for text in rows.chain([page.title]) {
        speak(Language::Spanish, || tell(&text));
        speak(Language::French, || tell(&text));
    }
    assert_eq!(check::missing(), Vec::<String>::new());
}
