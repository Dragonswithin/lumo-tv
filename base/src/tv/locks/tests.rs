// SPDX-License-Identifier: GPL-2.0-or-later
//! Every way to a locked input, by somebody who does not know the PIN.
use super::*;
use crate::cec::Place;
use crate::input::Card;
use crate::keys::Key;
use crate::settings::general::POWER_MODE;

fn hdmi(number: u8) -> Input {
    Input::hdmi(number).unwrap()
}

/// A TV with the PIN 4711 for these inputs. It has shown `last` before.
fn settings(last: u8, locked: &[u8]) -> Settings {
    let mut settings = Settings::read(&format!("current_input = HDMI-{last}\n"));
    settings.keep_pin(Some(&Kept::new("4711").unwrap()));
    let locked = locked.iter().map(|number| hdmi(*number));
    locked.for_each(|input| settings.lock(input, true));
    settings
}

fn asks(tv: &Tv) -> bool {
    tv.keyboard().is_some_and(|keyboard| keyboard.is_pin())
}

fn tap(tv: &mut Tv, key: Key, now: Instant) -> Option<Order> {
    let order = tv.press(key, now);
    tv.release();
    order
}

/// Type a PIN on a phone, and end it with OK.
fn enter(tv: &mut Tv, pin: &str, now: Instant) -> Option<Order> {
    let order = format!("{{\"order\":\"type\",\"text\":\"{pin}\"}}");
    let (answer, _) = tv.answer(&order, now);
    assert_eq!(answer, ["{\"done\":\"type\"}"]);
    tap(tv, Key::Ok, now)
}

#[test]
fn no_way_leads_past_the_pin() {
    type Way = fn(&mut Tv, Instant) -> Option<Order>;
    let ways: [(&str, Way); 4] = [
        ("its own key", |tv, now| tap(tv, Key::Socket(hdmi(3)), now)),
        ("a phone", |tv, now| {
            let order = r#"{"order":"set","path":"devices/current_input","value":"HDMI-3"}"#;
            tv.answer(order, now).1
        }),
        ("a card", |tv, now| {
            tap(tv, Key::Input, now);
            while tv.choice().unwrap().focus != Card::Socket(hdmi(3)) {
                tap(tv, Key::Right, now);
            }
            tap(tv, Key::Ok, now)
        }),
        ("the device there", |tv, now| {
            tv.hear(&[0x40, 0x04], now);
            tv.hear(&[0x4f, 0x82, 0x30, 0], now)
        }),
    ];
    for (name, way) in ways {
        let mut now = Instant::now();
        let mut tv = Tv::new(settings(1, &[3]), now);
        tv.pass(now);
        assert_eq!(way(&mut tv, now), None, "{name}");
        assert!(asks(&tv), "{name}");
        assert_eq!(tap(&mut tv, Key::Back, now), None);
        assert!(tv.menu().is_none(), "Back leads to the picture, {name}");
        assert_eq!(tv.input(), hdmi(1));
        // The TV tells the devices that it has stayed. An answer to that is no wish.
        tv.pass(now);
        now += Duration::from_secs(60);
        way(&mut tv, now);
        assert_eq!(enter(&mut tv, "4712", now), None);
        assert_eq!((tv.input(), asks(&tv)), (hdmi(1), true), "{name}");
        assert_eq!(enter(&mut tv, "4711", now), Some(Order::Show(hdmi(3))));
        assert_eq!((tv.input(), tv.menu().is_none()), (hdmi(3), true));
        // It is open now, and the next input closes it.
        let again = way(&mut tv, now);
        // A person may try once more, because there is no picture. The device may not.
        let is_try = again == Some(Order::Show(hdmi(3))) && name != "the device there";
        assert!(again.is_none() || is_try, "{name}: {again:?}");
        assert!(!asks(&tv), "{name}");
        assert_eq!(
            tap(&mut tv, Key::Socket(hdmi(1)), now),
            Some(Order::Show(hdmi(1)))
        );
        // A device cannot take the TV back right after a person has left it.
        tv.pass(now);
        now += Duration::from_secs(60);
        assert_eq!(way(&mut tv, now), None);
        assert!(asks(&tv), "{name}");
    }
}

#[test]
fn the_tv_never_begins_with_a_locked_input() {
    let now = Instant::now();
    let tv = Tv::new(settings(3, &[1, 3]), now);
    assert_eq!((tv.input(), tv.value(&CURRENT_INPUT)), (hdmi(2), 1));
    // A hidden one only comes if there is no other.
    let mut hidden = settings(3, &[1, 3]);
    hidden.set(&HIDE_INPUT, hdmi(2), 1);
    assert_eq!(Tv::new(hidden.clone(), now).input(), hdmi(4));
    hidden.lock(hdmi(4), true);
    hidden.lock(hdmi(5), true);
    assert_eq!(Tv::new(hidden, now).input(), hdmi(2));
    // Off and on again, in both ways to be off.
    for mode in [0, 1] {
        let mut settings = settings(1, &[3]);
        settings.set(&POWER_MODE, hdmi(1), mode);
        let mut tv = Tv::new(settings, now);
        tap(&mut tv, Key::Socket(hdmi(3)), now);
        enter(&mut tv, "4711", now);
        assert_eq!(tv.input(), hdmi(3));
        tap(&mut tv, Key::Power, now);
        assert!(tv.is_asleep());
        assert_eq!(
            tap(&mut tv, Key::Power, now),
            Some(Order::Wake(hdmi(1))),
            "{mode}"
        );
        assert!(!asks(&tv));
    }
}

#[test]
fn what_wakes_the_tv_for_a_locked_input_gets_the_question() {
    let now = Instant::now();
    type Way = fn(&mut Tv, Instant) -> Option<Order>;
    let ways: [Way; 2] = [
        |tv, now| tap(tv, Key::Socket(hdmi(3)), now),
        |tv, now| tv.wake_for(Place::on(hdmi(3)), now),
    ];
    for way in ways {
        let mut tv = Tv::asleep(settings(1, &[3]), now);
        assert_eq!(way(&mut tv, now), Some(Order::Wake(hdmi(1))));
        assert!(asks(&tv) && !tv.is_asleep());
        assert_eq!(enter(&mut tv, "4711", now), Some(Order::Show(hdmi(3))));
    }
    // Only the sound is on. The question has to be seen.
    let mut tv = Tv::new(settings(1, &[3]), now);
    assert_eq!(tap(&mut tv, Key::Listen, now), Some(Order::Screen(false)));
    let order = tv.change(&CURRENT_INPUT, 2, now);
    assert_eq!((order, asks(&tv)), (Some(Order::Screen(true)), true));
}

#[test]
fn the_channel_keys_pass_a_locked_input() {
    let now = Instant::now();
    let mut tv = Tv::new(settings(1, &[2, 3]), now);
    assert_eq!(
        tap(&mut tv, Key::ChannelUp, now),
        Some(Order::Show(hdmi(4)))
    );
    assert_eq!(
        tap(&mut tv, Key::ChannelDown, now),
        Some(Order::Show(hdmi(1)))
    );
}

#[test]
fn wrong_pins_cost_time_that_a_restart_does_not_give_back() {
    let now = Instant::now();
    let mut tv = Tv::new(settings(1, &[3]), now);
    tap(&mut tv, Key::Socket(hdmi(3)), now);
    for _ in 0..3 {
        assert!(asks(&tv));
        enter(&mut tv, "0000", now);
    }
    assert!(!asks(&tv) && tv.takes_no_pin());
    assert!(tv.notice().unwrap().contains("a minute"));
    // The page says why, and OK does not bring the keyboard.
    tap(&mut tv, Key::Ok, now);
    assert!(!asks(&tv) && tv.menu().is_some());
    // Neither does the right one count now, nor does off and on help.
    let soon = now + Duration::from_secs(29);
    assert_eq!(
        tv.try_pin("4711", soon),
        Tried::Pause(Duration::from_secs(1))
    );
    tap(&mut tv, Key::Power, soon);
    tap(&mut tv, Key::Power, soon);
    assert!(tv.takes_no_pin());
    // After a restart all of it begins again.
    let later = now + Duration::from_secs(100);
    let mut again = Tv::new(Settings::read(&tv.settings().text()), later);
    assert!(again.takes_no_pin());
    assert_eq!(
        again.next(),
        Some(later + Duration::from_secs(30)).min(again.next())
    );
    again.pass(later + Duration::from_secs(30));
    assert!(!again.takes_no_pin());
    let later = later + Duration::from_secs(30);
    assert_eq!(
        again.try_pin("1", later),
        Tried::Pause(Duration::from_secs(60))
    );
    let later = later + Duration::from_secs(60);
    assert_eq!(again.try_pin("4711", later), Tried::Right);
    assert_eq!(again.settings().wrong_pins(), 0);
}

#[test]
fn a_reset_needs_the_pin() {
    let now = Instant::now();
    let order = r#"{"order":"do","path":"system/reset_and_admin/factory_reset"}"#;
    let mut tv = Tv::new(settings(1, &[]), now);
    assert_eq!(tv.answer(order, now).1, None);
    assert!(asks(&tv));
    assert_eq!(enter(&mut tv, "4711", now), Some(Order::Reset));
    let mut tv = Tv::asleep(settings(1, &[]), now);
    let (answer, order) = tv.answer(order, now);
    assert!(answer[0].contains("failed") && order.is_none());
}

#[test]
fn no_phone_reads_or_changes_the_locks() {
    let now = Instant::now();
    let mut tv = Tv::new(settings(1, &[3]), now);
    for order in ["state", "settings", "screen"] {
        let (answer, _) = tv.answer(&format!("{{\"order\":\"{order}\"}}"), now);
        let answer = answer.concat().to_lowercase();
        assert!(
            !answer.contains("lock.") && !answer.contains("4711"),
            "{order}"
        );
    }
    for path in [
        "lock.pin",
        "lock.app.hub",
        "hdmi3.lock",
        "devices/hdmi3/lock",
    ] {
        let order = format!("{{\"order\":\"set\",\"path\":\"{path}\",\"value\":\"x\"}}");
        assert!(tv.answer(&order, now).0[0].contains("failed"));
    }
    // While somebody types it, a phone only hears that a text is wanted.
    tap(&mut tv, Key::Socket(hdmi(3)), now);
    tap(&mut tv, Key::Digit(4), now);
    tap(&mut tv, Key::Digit(7), now);
    let (answer, _) = tv.answer(r#"{"order":"screen"}"#, now);
    let answer = answer.concat();
    assert!(
        answer.contains(r#""secret":true"#) && !answer.contains("47"),
        "{answer}"
    );
}

#[test]
fn hub_lock_covers_home_phone_and_the_input_card() {
    use crate::settings::general::HUB;
    let now = Instant::now();
    for way in 0..3 {
        let mut tv = Tv::new(settings(1, &[]), now);
        tv.found(vec![&HUB]);
        tv.pass(now);
        tv.lock_hub(true);
        let open = |tv: &mut Tv| match way {
            0 => tap(tv, Key::Home, now),
            1 => {
                tv.answer(
                    r#"{"order":"set","path":"devices/current_input","value":"Lumo Hub"}"#,
                    now,
                )
                .1
            }
            _ => {
                tap(tv, Key::Input, now);
                for _ in 0..8 {
                    if tv.choice().unwrap().focus == Card::Hub {
                        break;
                    }
                    tap(tv, Key::Right, now);
                }
                assert_eq!(tv.choice().unwrap().focus, Card::Hub);
                tap(tv, Key::Ok, now)
            }
        };
        assert_eq!(open(&mut tv), None);
        assert!(asks(&tv) && tv.hub.is_none());
        tap(&mut tv, Key::Back, now);
        assert!(!asks(&tv) && tv.hub.is_none());
        open(&mut tv);
        enter(&mut tv, "9000", now);
        assert!(asks(&tv) && tv.hub.is_none());
        enter(&mut tv, "4711", now);
        assert!(!asks(&tv) && tv.hub.is_some());
        tap(&mut tv, Key::Power, now);
        assert!(tv.hub.is_none());
        tap(&mut tv, Key::Power, now);
        open(&mut tv);
        assert!(asks(&tv) && tv.hub.is_none());
        tv.hub_running(false, now);
        enter(&mut tv, "4711", now);
        assert!(tv.hub.is_none());
    }
}
