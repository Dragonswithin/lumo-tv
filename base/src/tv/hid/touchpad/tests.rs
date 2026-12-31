// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::input::{Card, Input};
use crate::keys::Key;
use crate::settings::{Settings, general::BLUETOOTH};
use crate::view::Target;
use crate::{HEIGHT, WIDTH};

fn menu(now: Instant) -> Tv {
    let mut tv = Tv::new(Settings::default(), now);
    tv.press(Key::Menu, now);
    tv.release();
    tv
}

fn put(tv: &mut Tv, words: &str, now: Instant) -> Option<Order> {
    tv.touchpad(Batch::read(words).unwrap(), now).unwrap()
}

// Take the target from the same frame as a mouse would.
fn cards(now: Instant) -> (Tv, Input, String) {
    let mut tv = Tv::new(Settings::default(), now);
    tv.press(Key::Input, now);
    tv.release();
    super::super::tests::render(&mut tv, now);
    let input = Input::hdmi(2).unwrap();
    let (area, _) = tv
        .pointer
        .targets
        .iter()
        .find(|(_, t)| *t == Target::Input(Card::Socket(input)))
        .unwrap();
    let dx = area.x + area.width / 2 - tv.pointer.x;
    let dy = area.y + area.height / 2 - tv.pointer.y;
    (tv, input, format!("0 1 M {dx} {dy}"))
}

#[test]
fn four_frames_keep_signed_remainders_and_count_each_move_once() {
    let now = Instant::now();
    let mut tv = menu(now);
    let (x, y) = (tv.pointer.x, tv.pointer.y);
    put(&mut tv, "0 1 M 41 -23", now);
    assert_eq!(tv.pointer(), Some((x + 10, y - 5)));
    for step in 1..=3 {
        let at = now + PICTURE * step;
        assert_eq!(tv.touchpad.next(), Some(at));
        assert!(tv.next().is_some_and(|t| t <= at));
        tv.pass(at);
    }
    assert_eq!(tv.pointer(), Some((x + 41, y - 23)));
    assert_eq!(tv.touchpad_count(), 1);
    assert_eq!(tv.touchpad_travel(), 64);
    let next = now + PICTURE * 4;
    put(&mut tv, "0 4 M -31 14", next);
    put(&mut tv, "0 5 M -2 3", next + PICTURE / 2);
    put(&mut tv, "0 3 M -99 77", next + PICTURE / 2);
    assert_eq!(tv.touchpad.next(), Some(next + PICTURE));
    tv.pass(next + PICTURE * 5);
    assert_eq!(tv.pointer(), Some((x + 8, y - 6)));
    assert_eq!(tv.touchpad_count(), 3);
    assert_eq!(tv.touchpad_travel(), 114);
    tv.pass(next + SILENCE * 2);
    assert!(tv.touchpad.next().is_none());
    assert_eq!(tv.touchpad_profile(), (0, 0, false, 0, 0));
}

#[test]
fn only_new_visible_positions_count_after_exchange_and_gaps_restart_each_visit() {
    let now = Instant::now();
    let mut tv = menu(now);
    put(&mut tv, "7 1 M 80 4", now);
    tv.pass(now + PICTURE);
    assert_eq!(tv.touchpad_profile().0, 0);
    let first = now + Duration::from_secs(5);
    tv.touchpad.presented(tv.pointer(), || first);
    assert_eq!(tv.touchpad_profile(), (1, 0, false, 0, 0));
    assert_eq!(tv.touchpad_percentiles(), (0, 0));
    tv.touchpad.presented(tv.pointer(), || panic!());
    for (step, delay) in [(2, 18_020), (3, 34_021)] {
        tv.pass(now + PICTURE * step);
        tv.touchpad
            .presented(tv.pointer(), || first + Duration::from_micros(delay));
    }
    assert_eq!(tv.touchpad_profile(), (3, 18_020, false, 0, 0));
    assert_eq!(tv.touchpad_percentiles(), (17_010, 18_020));
    let later = now + PICTURE * 5;
    put(&mut tv, "7 2 M 40 0", later);
    put(&mut tv, "7 3 M -40 0", later);
    tv.pass(later + PICTURE * 3);
    tv.touchpad.presented(tv.pointer(), || panic!());
    tv.hid(Event::Motion { dx: 30, dy: 0 }, later + PICTURE * 4);
    tv.touchpad.presented(tv.pointer(), || panic!());
    assert_eq!(tv.touchpad_profile(), (3, 18_020, false, 0, 0));
    put(&mut tv, "8 1 M 40 0", later + PICTURE * 5);
    assert_eq!(tv.touchpad_profile(), (0, 0, false, 0, 0));
    assert_eq!(tv.touchpad_percentiles(), (0, 0));
    super::super::tests::render(&mut tv, later + PICTURE * 5);
    assert_eq!(tv.touchpad_profile(), (1, 0, false, 0, 0));
}

#[test]
fn ten_second_drag_reports_only_aggregate_gaps_and_bounds_longer_visits() {
    let mut now = Instant::now();
    let mut tv = menu(now);
    put(&mut tv, "1 1", now);
    let frame = |tv: &mut Tv, at| {
        let pad = &mut tv.touchpad;
        pad.changed = true;
        pad.presented(Some(((pad.frames.count % 2) as i32, 0)), || at);
    };
    frame(&mut tv, now);
    // 600 gaps in 10 seconds, with the slowest first. Reading the
    // percentiles must not change which samples eventually age out.
    for i in 0..600 {
        let us = match i {
            0 => 87_000,
            1..=30 => 18_000,
            31..=299 => 17_000,
            _ => 16_000,
        };
        now += Duration::from_micros(us);
        frame(&mut tv, now);
        if i == 0 {
            assert_eq!(tv.touchpad_percentiles(), (87_000, 87_000));
        }
    }
    let (lines, order) = tv.answer(r#"{"order":"pointer-counts"}"#, now);
    assert!(order.is_none());
    let reply: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
    let counts = &reply["pointer-counts"];
    assert_eq!(counts["frames"], 601);
    assert_eq!(counts["median_us"], 16_500);
    assert_eq!(counts["p95_us"], 18_000);
    assert_eq!(counts["gap_us"], 87_000);
    for _ in 0..GAPS {
        now += Duration::from_micros(16_681);
        frame(&mut tv, now);
    }
    assert_eq!(tv.touchpad.frames.gaps.len(), GAPS);
    assert_eq!(tv.touchpad_percentiles(), (16_681, 16_681));
    assert_eq!(tv.touchpad_profile().1, 87_000);
}

#[test]
fn silence_is_measured_from_the_last_fresh_batch_and_only_for_a_held_left_button() {
    let now = Instant::now();
    let mut tv = menu(now);
    put(&mut tv, "1 1 M 80 4 D 1", now);
    assert!(!tv.touchpad_profile().2);
    tv.pass(now + PICTURE * 3);
    assert!(tv.touchpad_profile().2);
    let last = now + SILENCE / 2;
    put(&mut tv, "1 2", last);
    put(&mut tv, "1 2", now + SILENCE);
    let late = last + Duration::from_millis(1037);
    put(&mut tv, "1 3", late);
    assert_eq!(tv.touchpad_profile(), (0, 0, false, 1, 1037));
    tv.pass(late + SILENCE);
    put(&mut tv, "2 1 D 1 X", late + SILENCE);
    tv.pass(late + SILENCE * 2);
    assert_eq!(tv.touchpad_profile(), (0, 0, false, 1, 1037));
}

#[test]
fn move_click_and_cancel_reach_the_same_card_in_order() {
    let now = Instant::now();
    let (mut tv, input, motion) = cards(now);
    assert_eq!(put(&mut tv, &format!("{motion} D 1 U 1 X"), now), None);
    assert_ne!(tv.input(), input);
    let end = now + PICTURE * 3;
    assert_eq!(tv.pass(end), Some(Order::Show(input)));
    assert_eq!(tv.input(), input);
    assert!(!tv.pointer_available());
    assert_eq!(put(&mut tv, "0 2 X", end), None);
    assert_eq!(tv.touchpad.next(), None);
}

#[test]
fn cancel_silence_and_changed_visit_never_act_as_up() {
    let now = Instant::now();
    let (mut tv, input, motion) = cards(now);
    put(&mut tv, &motion, now);
    let start = now + PICTURE * 4;
    tv.pass(start);
    put(&mut tv, "0 2 D 1 X", start);
    assert_eq!(put(&mut tv, "0 3 U 1", start), None);
    put(&mut tv, "0 4 D 1", start);
    assert!(tv.pointer.down.is_some());
    put(&mut tv, "0 4 D 1", start + SILENCE / 2);
    tv.pass(start + SILENCE);
    assert!(tv.pointer.down.is_none());
    assert_eq!(tv.touchpad_profile(), (0, 0, false, 1, 1000));
    let later = start + SILENCE;
    assert_eq!(put(&mut tv, "0 5 U 1", later), None);
    put(&mut tv, "0 6 D 1", later);
    put(&mut tv, "2 7", later);
    assert_eq!(put(&mut tv, "0 8 U 1", later), None);
    assert!(tv.pointer.down.is_none());
    assert_ne!(tv.input(), input);
    put(&mut tv, "2 9 D 1", later);
    put(&mut tv, "0 10 X", later);
    put(&mut tv, "2 11", later + SILENCE / 2);
    tv.pass(later + SILENCE);
    assert!(tv.pointer.down.is_some());
    assert_eq!(
        put(&mut tv, "2 12 U 1", later + SILENCE),
        Some(Order::Show(input))
    );
}

#[test]
fn only_the_owner_can_finish_or_cancel_a_button_press() {
    let now = Instant::now();
    for phone in [true, false] {
        let (mut tv, input, motion) = cards(now);
        put(&mut tv, &motion, now);
        let at = now + PICTURE * 4;
        tv.pass(at);
        let left = |p| Event::Button(Button::Left, p);
        let order = if phone {
            put(&mut tv, "0 2 D 1", at);
            tv.hid(Event::Cancel, at);
            assert_eq!(tv.hid(left(Press::Up), at), None);
            put(&mut tv, "0 3 U 1", at)
        } else {
            tv.hid(left(Press::Down), at);
            assert!(!tv.touchpad_profile().2);
            put(&mut tv, "0 2 X", at);
            assert!(tv.touchpad(Batch::read("3 1 U 1").unwrap(), at).is_err());
            tv.hid(left(Press::Up), at)
        };
        assert_eq!(order, Some(Order::Show(input)));
    }
}

#[test]
fn a_hardware_key_stops_the_glide_and_a_right_click_is_back_once() {
    let now = Instant::now();
    let mut tv = menu(now);
    put(&mut tv, "7 1 M 80 0 D 2 U 2", now);
    let moved = tv.touchpad_travel();
    tv.press(Key::Down, now);
    tv.release();
    tv.pass(now + PICTURE * 5);
    assert_eq!(tv.touchpad_travel(), moved);
    assert!(tv.menu().is_some());
    let next = now + PICTURE * 6;
    put(&mut tv, "7 2 D 2 U 2", next);
    assert!(tv.menu().is_none());
    assert!(!tv.touchpad_profile().2);
    tv.press(Key::Menu, next);
    put(&mut tv, "7 2 D 2 U 2", next);
    assert!(tv.menu().is_some());
}

#[test]
fn extremes_count_only_panel_travel_and_wheels_use_the_mouse_path() {
    let now = Instant::now();
    let mut tv = menu(now);
    put(&mut tv, "1 1 M -2147483648 2147483647", now);
    tv.pass(now + PICTURE * 3);
    assert_eq!(tv.pointer(), Some((0, HEIGHT as i32 - 1)));
    let travel = (WIDTH / 2 + HEIGHT / 2 - 1) as u64;
    assert_eq!(tv.touchpad_travel(), travel);
    let mut mouse = tv.clone();
    let later = now + PICTURE * 4;
    put(&mut tv, "1 2 W 2147483647 -2147483648", later);
    mouse.hid(
        Event::Wheel {
            x: i32::MAX,
            y: i32::MIN,
        },
        later,
    );
    let focus = |t: &Tv| t.menu().unwrap().page(t).focus;
    assert_eq!(focus(&tv), focus(&mouse));
    tv.hid(Event::Motion { dx: 50, dy: -20 }, later);
    assert_eq!(tv.touchpad_travel(), travel);
    assert_eq!(tv.touchpad_count(), 1);
}

#[test]
fn overrun_discards_the_entire_gesture_and_keeps_the_next_visit_safe() {
    let now = Instant::now();
    let mut tv = menu(now);
    put(&mut tv, "1 1 M 160 0 D 1", now);
    for seq in 2..=5 {
        let batch = Batch::read(&format!("1 {seq}{}", " W 1 0".repeat(32))).unwrap();
        let result = tv.touchpad(batch, now);
        if seq < 5 {
            assert_eq!(result, Ok(None));
        } else {
            assert_eq!(result, Err("busy"));
        }
    }
    assert!(tv.touchpad.next().is_none());
    assert!(tv.pointer.down.is_none());
    tv.press(Key::Off, now);
    assert!(!tv.pointer_available());
    for _ in 0..=RETIRED {
        assert_eq!(
            tv.touchpad(Batch::read("2 1 D 1").unwrap(), now),
            Err("unavailable")
        );
    }
    assert_eq!(tv.touchpad.retired.len(), 1);
    tv.press(Key::On, now);
    tv.press(Key::Menu, now);
    put(&mut tv, "1 10 M 40 3", now);
    assert_eq!(tv.touchpad_count(), 1);
}

#[test]
fn pairing_pin_and_editor_screens_reject_pointer_actions() {
    let now = Instant::now();
    let mut tv = menu(now);
    tv.answer(r#"{"order":"pin","pin":"1234"}"#, now);
    assert!(!tv.pointer_available());
    put(&mut tv, "0 1 X", now);
    assert!(tv.touchpad(Batch::read("0 2 D 2").unwrap(), now).is_err());
    assert!(tv.pin().is_some());
    tv.answer(r#"{"order":"pin"}"#, now);
    tv.menu = Some(crate::menu::Menu::pin(
        crate::tv::locks::Goal::Locks,
        &tv,
        now,
    ));
    assert!(tv.keyboard().is_some() && !tv.pointer_available());

    let mut tv = menu(now);
    tv.found(vec![&BLUETOOTH]);
    for row in ["System", "Keyboards & Controllers"] {
        let page = tv.menu().unwrap().page(&tv);
        let index = page.rows.iter().position(|item| item.title == row).unwrap();
        for _ in 0..index {
            tv.press(Key::Down, now);
        }
        tv.press(Key::Ok, now);
    }
    assert!(tv.menu().unwrap().radio_open());
    assert!(!tv.pointer_available());
}
