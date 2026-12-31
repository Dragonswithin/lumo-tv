// SPDX-License-Identifier: GPL-2.0-or-later
//! An open desktop when the TV wants to turn off or to start again, with and without unsaved
//! work and with every answer. No program runs here.
use super::super::tests::{draw, opened, show_hub, tv};
use super::*;
use crate::input::Input;
use crate::language::{Language, check, speak, tell};
use crate::tv::DesktopLeave;
use lumo_line::desktop::Why;

const SECOND: Duration = Duration::from_secs(1);
/// The menu closes after that time without a key.
const UNANSWERED: Duration = Duration::from_secs(30);

/// An open desktop on a TV in Eco Mode.
fn eco(now: Instant) -> (Tv, u64) {
    let (mut tv, ticket) = opened(now);
    tv.settings.set(&POWER_MODE, Input::ALL[0], 0);
    (tv, ticket)
}

fn leave(tv: &mut Tv) -> Option<Leave> {
    let wish = tv.desktop_wish().unwrap();
    assert!(wish.leave.is_none() || !wish.is_visible && !wish.has_keys);
    wish.leave
}

/// Up to the question.
fn asked(cause: Cause, now: Instant) -> (Tv, u64) {
    let (mut tv, ticket) = eco(now);
    assert_eq!(tv.turn_off(cause, now), None);
    assert!(leave(&mut tv).is_some());
    tv.desktop_unsaved(ticket);
    assert_eq!(tv.pass(now), None);
    assert!(tv.menu.as_ref().unwrap().asks_about_work());
    (tv, ticket)
}

fn notice(tv: &Tv) -> &str {
    &tv.notice.as_ref().unwrap().0
}

#[test]
fn its_windows_close_first_and_then_the_tv_turns_off() {
    let now = Instant::now();
    for (key, order) in [(Key::Power, Order::Off), (Key::Off, Order::Off)] {
        let (mut tv, ticket) = eco(now);
        assert_eq!(tv.press(key, now), None);
        assert_eq!(leave(&mut tv), Some(DesktopLeave::Close(End::Power)));
        assert_eq!(notice(&tv), CLOSING);
        // Somebody presses again because nothing seems to happen.
        for key in [key, Key::Home, Key::Louder] {
            assert_eq!(tv.press(key, now), None);
            assert_eq!(tv.pass(now), None);
        }
        assert!(tv.menu.is_none() && tv.desktop_shown());
        tv.desktop_ended(ticket, None, now);
        assert_eq!(tv.pass(now), Some(order));
        assert!(tv.is_asleep() && tv.desktop.leaving.is_none());
    }
}

#[test]
fn nothing_is_asked_when_nothing_can_be_lost() {
    let now = Instant::now();
    let (mut quick, ticket) = opened(now);
    quick.settings.set(&POWER_MODE, Input::ALL[0], 1);
    assert_eq!(quick.press(Key::Power, now), Some(Order::Sleep));
    let wish = quick.desktop_wish().unwrap();
    assert_eq!((wish.ticket, wish.leave), (ticket, None), "it only pauses");

    // There is no picture yet, or no desktop at all.
    for opens in [true, false] {
        let mut tv = tv(now);
        tv.settings.set(&POWER_MODE, Input::ALL[0], 0);
        if opens {
            tv.act_in_hub(Key::Ok, false, now);
            assert!(tv.desktop_wish().is_some());
        }
        assert_eq!(tv.press(Key::Power, now), Some(Order::Off));
    }
}

#[test]
fn without_an_answer_only_power_gives_the_work_up() {
    let now = Instant::now();
    let late = now + UNANSWERED;

    let (mut tv, ticket) = asked(Cause::Power, now);
    assert_eq!(tv.pass(late - SECOND), None);
    assert!(tv.menu.is_some());
    assert_eq!(tv.pass(late), None);
    assert_eq!(leave(&mut tv), Some(DesktopLeave::GiveUp));
    tv.desktop_ended(ticket, None, late);
    assert_eq!(tv.pass(late), Some(Order::Off));

    let (mut tv, _) = asked(Cause::Timer, now);
    assert_eq!(tv.pass(late), Some(Order::Sleep), "with power");
    assert!(tv.is_asleep());
    assert_eq!(leave(&mut tv), None);
    // It is still there in the morning, and the card says why.
    let morning = late + 1000 * UNANSWERED;
    assert_eq!(tv.pass(morning), None);
    assert!(matches!(
        tv.press(Key::Power, morning),
        Some(Order::Wake(_))
    ));
    show_hub(&mut tv, ROOT, morning);
    assert!(tv.desktop.run.as_ref().unwrap().is_unsaved);

    let (mut tv, _) = asked(Cause::Restart(Order::Restart), now);
    assert_eq!(tv.pass(late), None);
    assert_eq!((leave(&mut tv), notice(&tv)), (None, NO_RESTART));
    assert!(!tv.is_asleep());
}

#[test]
fn a_dark_screen_stays_dark_for_a_timer() {
    let now = Instant::now();
    for (cause, order) in [
        (Cause::Timer, Order::Sleep),
        (Cause::Power, Order::Screen(true)),
    ] {
        let (mut tv, ticket) = eco(now);
        tv.listen(now);
        assert_eq!(tv.turn_off(cause, now), None);
        tv.desktop_unsaved(ticket);
        assert_eq!(tv.pass(now), Some(order));
        assert_eq!(tv.menu.is_some(), cause == Cause::Power);
    }
}

#[test]
fn a_desktop_that_says_nothing_counts_as_unsaved() {
    let now = Instant::now();
    let (mut tv, _) = eco(now);
    tv.turn_off(Cause::Power, now);
    assert!(tv.next().unwrap() <= now + LIMIT);
    assert_eq!(tv.pass(now + LIMIT - SECOND), None);
    assert!(tv.menu.is_none());
    let late = now + LIMIT;
    assert_eq!(tv.pass(late), None);
    assert!(tv.menu.as_ref().unwrap().asks_about_work());
    // It doesn't end either, and must not keep the TV on.
    tv.press(Key::Down, late);
    assert_eq!(tv.press(Key::Ok, late), None);
    assert!(tv.menu.is_none());
    assert_eq!(leave(&mut tv), Some(DesktopLeave::GiveUp));
    assert_eq!(tv.pass(late + LIMIT), Some(Order::Off));
}

#[test]
fn the_first_answer_leads_back_to_the_desktop() {
    let now = Instant::now();
    let (mut tv, ticket) = asked(Cause::Power, now);
    assert_eq!(tv.press(Key::Ok, now), None);
    assert_eq!(tv.pass(now), None);
    let wish = tv.desktop_wish().unwrap();
    assert_eq!(
        (wish.ticket, wish.is_visible, wish.leave),
        (ticket, true, None)
    );

    // The same from another input, where the desktop was paused.
    let (mut tv, ticket) = eco(now);
    tv.show_open(Input::ALL[0], now);
    assert_eq!(tv.press(Key::Power, now), None);
    tv.desktop_unsaved(ticket);
    tv.pass(now);
    assert!(tv.menu.is_some() && tv.input == Input::ALL[0]);
    tv.press(Key::Ok, now);
    assert_eq!(tv.input, Input::APP);
    assert_eq!(tv.pass(now), None);
    assert!(
        !tv.desktop_wish().unwrap().is_visible,
        "the Hub comes first"
    );
    show_hub(&mut tv, ROOT, now);
    tv.pass(now);
    let wish = tv.desktop_wish().unwrap();
    assert_eq!((wish.ticket, wish.is_visible), (ticket, true));
}

#[test]
fn whoever_goes_somewhere_else_keeps_the_tv_on() {
    let now = Instant::now();
    for key in [Key::Back, Key::Exit, Key::Home, Key::Input] {
        let (mut tv, _) = asked(Cause::Power, now);
        assert_eq!(tv.press(key, now), None);
        assert_eq!(tv.pass(now), None);
        assert_eq!(leave(&mut tv), None, "{key:?}");
        let late = now + 2 * UNANSWERED;
        assert_eq!(tv.pass(late), None);
        assert!(!tv.is_asleep(), "{key:?}");
    }
}

#[test]
fn a_key_stops_a_timer_and_power_is_stronger_than_one() {
    let now = Instant::now();
    let (mut tv, _) = eco(now);
    tv.turn_off(Cause::Timer, now);
    assert_eq!(leave(&mut tv), Some(DesktopLeave::Close(End::Timer)));
    assert_eq!(tv.press(Key::Up, now), None);
    assert_eq!((leave(&mut tv), notice(&tv)), (None, "The TV stays on."));

    let (mut tv, _) = asked(Cause::Timer, now);
    let later = now + UNANSWERED - SECOND;
    assert_eq!(tv.press(Key::Power, later), None);
    assert_eq!(tv.desktop_leaves_for(), Some(Cause::Power));
    assert_eq!(tv.turn_off(Cause::Timer, later), None);
    assert_eq!(tv.desktop_leaves_for(), Some(Cause::Power));
    assert_eq!(tv.pass(now + UNANSWERED), None);
    assert!(tv.menu.is_some(), "the time begins again");
}

#[test]
fn an_update_waits_until_somebody_has_closed_it() {
    let now = Instant::now();
    let order = |tv: &mut Tv, order: &str| {
        let (lines, order) = tv.answer(order, now);
        (lines.concat().contains("failed"), order)
    };
    let update = r#"{"order":"owner-update-v1","restart":"awake"}"#;
    let (mut tv, ticket) = eco(now);
    assert_eq!(order(&mut tv, update), (true, None));
    assert_eq!(notice(&tv), work::OPEN);
    tv.desktop_ended(ticket, None, now);
    assert_eq!(order(&mut tv, update), (false, Some(Order::Restart)));

    let restart = r#"{"order":"do","path":"system/reset_and_admin/service_reset"}"#;
    let (mut tv, ticket) = eco(now);
    assert_eq!(order(&mut tv, restart), (false, None));
    tv.desktop_ended(ticket, Some(Why::Crashed), now);
    assert_eq!(tv.pass(now), Some(Order::Restart));
}

#[test]
fn its_question_has_words_and_room_in_all_languages() {
    let now = Instant::now();
    for cause in [
        Cause::Power,
        Cause::Timer,
        Cause::Restart(Order::Original { once: true }),
    ] {
        let (mut tv, _) = asked(cause, now);
        for language in [Language::Spanish, Language::French] {
            speak(language, || {
                for text in [CLOSING, NO_RESTART] {
                    tell(text);
                }
                let menu = tv.menu.clone().unwrap();
                assert_eq!(menu.page(&tv).focus, Some(0));
                draw(&mut tv);
                tv.press(Key::Down, now);
                draw(&mut tv);
                tv.press(Key::Up, now);
            });
        }
    }
    assert_eq!(check::missing(), Vec::<String>::new());
}
