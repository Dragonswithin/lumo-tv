// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::controller::Press;
use crate::hid::{Button as Mouse, Event};
use crate::settings::general::PHONE_CONTROL;

const ALIAS: &str = "0123456789abcdef0123456789abcdef";
const PHONE: &str = "Quiet <phone>";

fn install(tv: &mut Tv) {
    tv.found(vec![&HUB, &NETWORK, &PLAYER, &PHONE_CONTROL]);
}

fn settings(now: Instant) -> Tv {
    let mut tv = open(now);
    install(&mut tv);
    assert_eq!(tv.library_ticket(), None);
    answer(&mut tv, "settings", vec![leave()], now);
    assert!(!tv.ask_library(ALIAS, PHONE, now));
    press(&mut tv, Key::Down, now);
    tv.presented(&scene(&tv, false));
    assert_eq!(
        tv.hub.as_ref().unwrap().row().unwrap().title,
        "Library Access"
    );
    tv
}

fn shown(tv: &mut Tv) -> Instant {
    tv.presented(&scene(tv, false));
    tv.hub
        .as_ref()
        .unwrap()
        .player
        .as_ref()
        .unwrap()
        .library
        .as_ref()
        .unwrap()
        .ready
        .unwrap()
}

fn take(tv: &mut Tv) -> Ask {
    let mut asks = tv.asks();
    assert_eq!(asks.len(), 1);
    let ask = asks.pop().unwrap();
    assert_eq!(ask.part, &PHONE_CONTROL);
    assert!(tv.asks().is_empty());
    ask
}

fn ok(tv: &mut Tv, ask: Ask, lines: Vec<String>, now: Instant) {
    let lines = Some(ask.order.answer(Ok(lines)));
    tv.hear_guest(&Reply { ask, lines }, now);
}

fn hidden(tv: &mut Tv, now: Instant) {
    for order in ["screen", "state", "focus", "library"] {
        let (lines, _) = tv.answer(&format!(r#"{{"order":"{order}"}}"#), now);
        let text = lines.join("");
        assert!(!text.contains(ALIAS) && !text.contains(PHONE));
    }
}

#[test]
fn a_fresh_rear_button_press_requires_the_presented_allow_row() {
    let now = Instant::now();
    let mut tv = settings(now);
    let before = tv.hub_frame().unwrap();
    let ticket = tv.library_ticket().unwrap();
    let ask =
        |n| format!(r#"{{"order":"library","ticket":"{n}","ask":"{ALIAS}","name":"{PHONE}"}}"#);
    tv.answer(&ask(ticket + 1), now);
    assert!(!tv.library_open());
    tv.answer(&ask(ticket), now);
    let prompt = scene(&tv, false);
    let panel = prompt.hub.as_ref().unwrap();
    assert_eq!(panel.focus, Some(0));
    assert_eq!(panel.page.rows[0].title, "Not Now");
    assert_eq!(panel.page.summary, "Let Quiet <phone> browse your library?");
    assert_eq!(panel.page.rows[0].help, "Use the arrow keys and OK.");
    assert!(!tv.ask_library(ALIAS, "Second", now));
    tv.physical_press(Key::Down, now);
    let ready = shown(&mut tv);
    assert!(ready >= now + Duration::from_millis(700));
    let early = ready - Duration::from_nanos(1);
    tv.physical_press(Key::Down, early);
    tv.physical_press(Key::Ok, early);
    tv.hid(Event::Key(Key::Down, Press::Down), early);
    tv.hid(Event::Key(Key::Down, Press::Held), ready);
    hidden(&mut tv, ready);
    assert_eq!(tv.hub_frame().unwrap().focus, Some(0));
    assert!(tv.asks().is_empty());
    tv.physical_press(Key::Button(Button::Quieter), ready);
    assert_eq!(tv.hub_frame().unwrap().focus, Some(1));
    // A delayed display acknowledgment must match the new selection.
    tv.presented(&prompt);
    tv.physical_press(Key::Ok, ready);
    assert!(tv.asks().is_empty());
    shown(&mut tv);
    for order in ["press", "hold"] {
        for key in ["ok", "play_pause", "down", "back"] {
            tv.answer(&format!(r#"{{"order":"{order}","key":"{key}"}}"#), ready);
        }
    }
    assert!(!tv.pointer_available());
    tv.answer(r#"{"order":"pointer","batch":"1 1 D 1 U 1"}"#, ready);
    tv.hid(Event::Button(Mouse::Left, Press::Down), ready);
    tv.hid(Event::Button(Mouse::Left, Press::Up), ready);
    assert!(tv.asks().is_empty());
    assert_eq!(tv.hub_frame().unwrap().focus, Some(1));
    tv.physical_press(Key::Button(Button::Input), ready);
    let change = take(&mut tv);
    assert!(
        matches!(&change.order, Request::Choose {page,row,choice:Choice::Switch(true)} if page=="library" && row==ALIAS)
    );
    ok(&mut tv, change, vec![], ready);
    let restored = tv.hub_frame().unwrap();
    assert_eq!(restored.page, before.page);
    assert_eq!(restored.focus, before.focus);
}

#[test]
fn explicit_not_now_replies_once_but_timeout_and_covers_do_not_reply() {
    let now = Instant::now();
    let mut tv = settings(now);
    assert!(tv.ask_library(ALIAS, PHONE, now));
    let ready = shown(&mut tv);
    tv.physical_press(Key::PlayPause, ready);
    let refusal = take(&mut tv);
    assert!(
        matches!(&refusal.order, Request::Choose {page,row,choice:Choice::Action} if page=="library-refuse" && row==ALIAS)
    );
    ok(&mut tv, refusal, vec![], ready);
    tv.presented(&scene(&tv, false));
    assert!(tv.ask_library(ALIAS, PHONE, ready));
    shown(&mut tv);
    let end = ready + Duration::from_secs(30);
    assert_eq!(tv.library_deadline(), Some(end));
    assert!(tv.next().is_some_and(|due| due <= end));
    tv.physical_press(Key::Ok, end);
    tv.pass(end);
    assert!(!tv.library_open() && tv.asks().is_empty());
    tv.presented(&scene(&tv, false));
    assert!(tv.ask_library(ALIAS, PHONE, end));
    shown(&mut tv);
    tv.answer(r#"{"order":"pin","pin":"1234"}"#, end);
    tv.physical_press(Key::Ok, end);
    tv.pass(end);
    assert!(!tv.library_open() && tv.asks().is_empty());
    assert!(!tv.ask_library(ALIAS, PHONE, end));
}

fn devices(allowed: bool) -> Vec<String> {
    Page {
        rows: vec![Row::new(ALIAS, PHONE, Value::Switch(allowed))],
        ..Page::default()
    }
    .lines("library")
}

#[test]
fn settings_lists_devices_and_a_keyboard_down_can_confirm_a_change() {
    let now = Instant::now();
    for allowed in [true, false] {
        let mut tv = settings(now);
        tv.press(Key::Ok, now);
        assert!(tv.asks().is_empty());
        tv.hid(Event::Key(Key::Ok, Press::Down), now);
        let list = take(&mut tv);
        assert!(matches!(&list.order, Request::Page(id) if id=="library"));
        ok(&mut tv, list, devices(allowed), now);
        let at = shown(&mut tv);
        let frame = tv.hub_frame().unwrap();
        assert_eq!(frame.page.rows[0].title, PHONE);
        assert!(!frame.page.rows[0].id.contains(ALIAS));
        hidden(&mut tv, at);
        tv.hid(Event::Key(Key::Ok, Press::Down), at);
        let ready = shown(&mut tv);
        let question = tv.hub_frame().unwrap();
        assert_eq!(question.focus, Some(0));
        assert_eq!(question.page.rows[0].title, "Not Now");
        let verb = if allowed { "Stop letting" } else { "Let" };
        assert_eq!(
            question.page.summary,
            format!("{verb} {PHONE} browse your library?")
        );
        hidden(&mut tv, ready);
        tv.hid(Event::Key(Key::Down, Press::Down), ready);
        shown(&mut tv);
        tv.hid(Event::Key(Key::Ok, Press::Held), ready);
        assert!(tv.asks().is_empty());
        tv.hid(Event::Key(Key::Ok, Press::Down), ready);
        let change = take(&mut tv);
        assert!(
            matches!(&change.order, Request::Choose {page,row,choice:Choice::Switch(value)}
            if page=="library" && row==ALIAS && *value != allowed)
        );
        ok(&mut tv, change, vec![page::go("library")], ready);
        let list = take(&mut tv);
        ok(&mut tv, list, devices(!allowed), ready);
        let back = shown(&mut tv);
        tv.physical_press(Key::Back, back);
        assert!(!tv.library_open());
    }
}

fn stamped(tv: &mut Tv, key: &str, at: u64, now: Instant) {
    let line = format!(r#"{{"order":"press","key":"{key}","controller_at":"{at}"}}"#);
    let (reply, order) = tv.answer(&line, now);
    assert!(order.is_none());
    assert_eq!(reply, [r#"{"done":"press"}"#]);
}

fn tap(tv: &mut Tv, key: &str, now: Instant) {
    stamped(tv, key, lumo_line::controller_time().unwrap(), now);
}

#[test]
fn a_controller_can_use_settings_and_back_but_an_assistant_cannot_enter() {
    let start = Instant::now();
    let mut tv = settings(start);
    let now = start + Duration::from_secs(2);
    for key in ["ok", "play_pause"] {
        for order in ["press", "hold"] {
            tv.answer(&format!(r#"{{"order":"{order}","key":"{key}"}}"#), now);
        }
    }
    assert!(tv.asks().is_empty() && !tv.library_open());
    tap(&mut tv, "ok", now);
    let list = take(&mut tv);
    ok(&mut tv, list, devices(false), now);
    shown(&mut tv);
    tap(&mut tv, "ok", now);
    shown(&mut tv);
    tap(&mut tv, "back", now);
    let list = take(&mut tv);
    assert!(matches!(&list.order, Request::Page(id) if id=="library"));
    ok(&mut tv, list, devices(false), now);
    shown(&mut tv);
    tap(&mut tv, "ok", now);
    shown(&mut tv);
    tap(&mut tv, "down", now);
    shown(&mut tv);
    tap(&mut tv, "ok", now);
    let grant = take(&mut tv);
    assert!(
        matches!(&grant.order, Request::Choose {page,row,choice:Choice::Switch(true)} if page=="library" && row==ALIAS)
    );
    ok(&mut tv, grant, vec![], now);
    let list = take(&mut tv);
    ok(&mut tv, list, devices(true), now);
    shown(&mut tv);
    tap(&mut tv, "back", now);
    assert!(!tv.library_open() && tv.asks().is_empty());
    assert_eq!(tv.hub_frame().unwrap().name, "player.settings");
}

#[test]
fn marked_taps_must_arrive_after_the_guard_and_the_visible_focus() {
    let start = Instant::now();
    let mut tv = settings(start);
    assert!(tv.ask_library(ALIAS, PHONE, start));
    let ready = shown(&mut tv);
    let late = ready + Duration::from_millis(100);
    let early = lumo_line::controller_time().unwrap() - 300_000_000;
    stamped(&mut tv, "down", early, late);
    assert_eq!(tv.hub_frame().unwrap().focus, Some(0));
    assert!(tv.asks().is_empty());

    // Advance just the guard, without a wall-clock sleep. The time of
    // the new focus is still the real layer acknowledgment below.
    let p = tv.hub.as_mut().unwrap().player.as_mut().unwrap();
    p.library.as_mut().unwrap().ready = Some(start - Duration::from_secs(1));
    let batch = lumo_line::controller_time().unwrap();
    stamped(&mut tv, "down", batch, late);
    assert_eq!(tv.hub_frame().unwrap().focus, Some(1));
    shown(&mut tv);
    stamped(&mut tv, "ok", batch, Instant::now());
    assert!(tv.asks().is_empty());
    for bad in [
        r#"null"#,
        r#"123"#,
        r#""+123""#,
        r#""18446744073709551615""#,
        r#""18446744073709551616""#,
    ] {
        let line = format!(r#"{{"order":"press","key":"ok","controller_at":{bad}}}"#);
        assert!(tv.answer(&line, late).0[0].contains("failed"));
    }
    let stamp = lumo_line::controller_time().unwrap();
    tv.answer(
        &format!(r#"{{"order":"hold","key":"ok","controller_at":"{stamp}"}}"#),
        late,
    );
    tv.answer(
        &format!(r#"{{"order":"press","key":"ok","controller_at":"{stamp}","more":true}}"#),
        late,
    );
    assert!(tv.asks().is_empty());
    tap(&mut tv, "ok", late);
    let grant = take(&mut tv);
    assert!(
        matches!(&grant.order, Request::Choose {page,row,choice:Choice::Switch(true)} if page=="library" && row==ALIAS)
    );
}

#[test]
fn a_key_from_behind_a_menu_keyboard_or_pin_cannot_open_library_settings() {
    use crate::menu::Menu;
    let start = Instant::now();
    for cover in 0..3 {
        let mut tv = settings(start);
        match cover {
            0 => tv.menu = Some(Menu::open(start)),
            1 => tv.menu = Some(Menu::pin(crate::tv::locks::Goal::Locks, &tv, start)),
            _ => {
                tv.answer(r#"{"order":"pin","pin":"1234"}"#, start);
            }
        }
        tv.pass(start);
        let during = lumo_line::controller_time().unwrap();
        assert!(!tv.ask_library(ALIAS, PHONE, start));
        tv.menu = None;
        tv.pin = None;
        tv.presented(&scene(&tv, false));
        stamped(&mut tv, "ok", during, Instant::now());
        assert!(!tv.library_open() && tv.asks().is_empty());
        tap(&mut tv, "ok", start + Duration::from_secs(2));
        assert!(matches!(take(&mut tv).order, Request::Page(id) if id=="library"));
    }
}

#[test]
fn menu_guests_cannot_send_library_orders_and_old_replies_do_not_reopen_it() {
    let now = Instant::now();
    let mut tv = settings(now);
    for id in ["library", "library-refuse"] {
        let guest = tv.guests.number(&PHONE_CONTROL, id, now);
        tv.guests.want(&[guest], now);
        tv.guests.choose(guest, ALIAS.into(), Choice::Switch(true));
        tv.guests.choose(guest, ALIAS.into(), Choice::Action);
    }
    assert!(tv.asks().is_empty());
    tv.physical_press(Key::Ok, now);
    let list = take(&mut tv);
    tv.close_player();
    tv.web_offers(None);
    press(&mut tv, Key::Ok, now);
    let ticket = tv.player_visit().unwrap();
    tv.player_ready(ticket, now);
    answer(&mut tv, ROOT, links(), now);
    tv.presented(&scene(&tv, false));
    assert!(!tv.ask_library(ALIAS, PHONE, now));
    ok(&mut tv, list, devices(true), now);
    assert!(!tv.library_open() && tv.asks().is_empty());
    assert!(tv.ask_library(ALIAS, PHONE, now));
}

#[test]
fn a_private_list_expires_and_a_power_press_after_the_guard_can_end_the_visit() {
    let now = Instant::now();
    let mut tv = settings(now);
    tv.physical_press(Key::Ok, now);
    let list = take(&mut tv);
    ok(&mut tv, list, devices(true), now);
    let ready = shown(&mut tv);
    let mut sleeping = tv.clone();
    assert!(matches!(
        sleeping.physical_press(Key::Power, ready),
        Some(crate::tv::Order::Sleep | crate::tv::Order::Off)
    ));
    assert_eq!(sleeping.library_ticket(), None);
    tv.pass(now + Duration::from_secs(30));
    assert!(!tv.library_open() && tv.asks().is_empty());
}

#[test]
fn player_locks_and_entries_block_consent_and_playback_gets_a_generic_notice() {
    let now = Instant::now();
    let mut tv = settings(now);
    tv.set_pin(Some("4711")).unwrap();
    for lock in ["hub", "player"] {
        tv.settings.lock_app(lock, true);
        assert_eq!(tv.library_ticket(), None);
        assert!(!tv.ask_library(ALIAS, PHONE, now));
        tv.settings.lock_app(lock, false);
    }
    tv.physical_press(Key::Menu, now);
    assert!(!tv.ask_library(ALIAS, PHONE, now));
    let mut tv = checking_quick_connect(now);
    install(&mut tv);
    assert!(!tv.ask_library(ALIAS, PHONE, now));
    let (mut tv, _) = playing(now);
    install(&mut tv);
    tv.presented(&scene(&tv, false));
    assert!(tv.ask_library(ALIAS, PHONE, now));
    assert!(!tv.library_open());
    assert!(tv.notice().is_some_and(|s| s.contains("Library Access")));
    hidden(&mut tv, now);
    assert!(tv.player_order().is_none());
}

#[test]
fn volume_does_not_end_or_block_a_question() {
    let start = Instant::now();
    let mut tv = settings(start);
    assert!(tv.ask_library(ALIAS, PHONE, start));
    let ready = shown(&mut tv);
    let level = tv.volume();
    let stamp = lumo_line::controller_time().unwrap();
    for (extra, key) in [
        (format!(r#","controller_at":"{stamp}""#), "louder"),
        (String::new(), "quieter"),
    ] {
        let before = tv.volume();
        tv.answer(
            &format!(r#"{{"order":"press","key":"{key}"{extra}}}"#),
            start,
        );
        assert_ne!(tv.volume(), before);
        for expected in [true, false] {
            tv.answer(
                &format!(r#"{{"order":"press","key":"mute"{extra}}}"#),
                start,
            );
            assert_eq!(tv.muted(), expected);
            assert!(tv.library_open() && tv.asks().is_empty());
        }
    }
    assert_eq!(tv.volume(), level);
    tv.answer(r#"{"order":"hold","key":"louder"}"#, start);
    tv.pass(start + Duration::from_millis(401));
    tv.answer(r#"{"order":"release","key":"louder"}"#, ready);
    assert_eq!(tv.volume(), level + 2);
    assert!(tv.library_open() && tv.shows_volume());
    tv.physical_press(Key::Down, ready);
    shown(&mut tv);
    tv.physical_press(Key::Ok, ready);
    assert!(matches!(
        take(&mut tv).order,
        Request::Choose {
            choice: Choice::Switch(true),
            ..
        }
    ));
}

#[test]
fn ordinary_escape_keys_never_need_the_questions_guard_or_record_a_decision() {
    use crate::tv::Order;
    let now = Instant::now();
    for key in [
        Key::Off,
        Key::Power,
        Key::Menu,
        Key::Input,
        Key::Exit,
        Key::Home,
        Key::Socket(crate::input::Input::ALL[4]),
    ] {
        let mut tv = settings(now);
        assert!(tv.ask_library(ALIAS, PHONE, now));
        let result = if key == Key::Off {
            tv.answer(r#"{"order":"press","key":"off"}"#, now).1
        } else {
            tv.physical_press(key, now)
        };
        assert!(!tv.library_open());
        assert!(tv.asks().iter().all(|a| a.part != &PHONE_CONTROL));
        match key {
            Key::Power | Key::Off => assert!(matches!(result, Some(Order::Off | Order::Sleep))),
            Key::Menu => assert!(tv.menu.is_some()),
            Key::Input => assert!(tv.choice.is_some()),
            _ => {}
        }
    }
}

#[test]
fn focus_runs_ahead_of_the_picture_but_ok_waits() {
    let start = Instant::now();
    let mut tv = open(start);
    install(&mut tv);
    let row = |id| Row::new(id, id, Value::Action);
    answer(
        &mut tv,
        "settings",
        vec![leave(), row("logout"), row("extra")],
        start,
    );
    tv.presented(&scene(&tv, false));
    for i in 1..=3 {
        tap(&mut tv, "down", start);
        assert_eq!(tv.hub.as_ref().unwrap().focus, Some(i));
    }
    tv.presented(&scene(&tv, false));
    assert!(tv.ask_library(ALIAS, PHONE, start));
    let ready = shown(&mut tv);
    let then = ready + Duration::from_secs(1);
    for key in ["down", "down", "ok"] {
        tap(&mut tv, key, then);
    }
    assert_eq!(tv.hub_frame().unwrap().focus, Some(1));
    assert!(tv.asks().is_empty());
    tap(&mut tv, "up", then);
    assert_eq!(tv.hub_frame().unwrap().focus, Some(0));
    tap(&mut tv, "back", then);
    assert!(!tv.library_open());
}
