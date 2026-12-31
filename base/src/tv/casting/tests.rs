// SPDX-License-Identifier: GPL-2.0-or-later
//! Checks of which input the TV shows while somebody casts and after that, and of when it turns on
//! and off for it.
use super::*;
use crate::cec::{EVERYBODY, Place, Say};
use crate::keys::Key;
use crate::settings::cast::GOOGLE_TERMS;
use crate::settings::general::{CURRENT_INPUT, HUB, POWER_MODE, VOLUME};
use crate::settings::picture::BACKLIGHT;
use crate::settings::{Setting, Settings};

mod slow;

/// A TV that shows HDMI-1, with Google's receiver and Lumo Hub. Nothing sends a picture here, and
/// it stays on all the same.
struct Evening {
    tv: Tv,
    now: Instant,
}

fn hdmi(number: u8) -> Input {
    Input::hdmi(number).unwrap()
}

const CAST: Option<Order> = Some(Order::Show(Input::CAST));
/// The same for a TV that was off.
const WAKES: Option<Order> = Some(Order::Wake(Input::CAST));
/// The five seconds that every cast has after its end, and then the minute with the warning.
const OFF_AFTER: f32 = 65.0;

impl Evening {
    fn new(settings: &str) -> Self {
        Self::with(settings, vec![&HUB, &GOOGLE_TERMS])
    }

    fn with(settings: &str, parts: Vec<&'static Setting>) -> Self {
        let now = Instant::now();
        let stays_on = "auto_power_off_timer = Off\n";
        let mut tv = Tv::new(Settings::read(&[stays_on, settings].concat()), now);
        tv.found(parts);
        tv.pass(now);
        Self { tv, now }
    }

    fn accepted() -> Self {
        Self::new("google_terms = On\n")
    }

    /// Somebody was at HDMI-3 and has turned the TV off some time ago. It can be on at once.
    fn asleep(more: &str) -> Self {
        let settings = ["google_terms = On\npower_mode = Quick Start\n", more];
        let mut night = Self::new(&settings.concat());
        night.press(Key::Socket(hdmi(3)));
        assert_eq!(night.press(Key::Power), Some(Order::Sleep));
        assert_eq!(night.wait(600.0), []);
        night
    }

    /// Somebody starts something on the receiver, with a phone.
    fn begins(&mut self) -> Option<Order> {
        self.tv.casts(true, true, self.now)
    }

    /// The last of it ends.
    fn ends(&mut self) {
        assert_eq!(self.tv.casts(false, false, self.now), None);
    }

    fn press(&mut self, key: Key) -> Option<Order> {
        let order = self.tv.press(key, self.now);
        self.tv.release();
        order
    }

    /// Let the time pass, and act whenever there is something to do, as the main loop does.
    fn wait(&mut self, seconds: f32) -> Vec<Order> {
        let end = self.now + Duration::from_secs_f32(seconds);
        let mut orders = Vec::new();
        let mut turns = 0;
        while let Some(next) = self.tv.next().filter(|next| *next <= end) {
            self.now = next.max(self.now);
            orders.extend(self.tv.pass(self.now));
            turns += 1;
            assert!(turns < 1000, "the main loop never rests");
        }
        self.now = end;
        orders.extend(self.tv.pass(end));
        orders
    }
}

#[test]
fn a_cast_comes_to_the_screen_at_once_and_goes_again() {
    let mut evening = Evening::accepted();
    assert_eq!(evening.begins(), CAST);
    assert_eq!(evening.tv.input(), Input::CAST);
    let words = "Somebody is casting to this TV.";
    // The picture needs up to five seconds, and the words have to be there with it.
    evening.wait(8.5);
    assert_eq!(evening.tv.notice(), Some(words));
    evening.wait(1.0);
    assert_eq!(evening.tv.notice(), None);
    // A film can pause for as long as it wants. Only its end counts.
    assert_eq!(evening.wait(7200.0), []);
    evening.ends();
    assert_eq!(evening.wait(4.9), []);
    assert_eq!(evening.wait(0.2), [Order::Show(hdmi(1))]);
    assert_eq!(evening.tv.notice(), Some("The cast is over."));
    assert_eq!(evening.wait(7200.0), []);
}

#[test]
fn the_devices_at_the_sockets_hear_at_once_what_the_tv_shows() {
    let mut evening = Evening::accepted();
    evening.tv.words_for_players();
    let route = |from, to| vec![(EVERYBODY, Say::Route(Place::on(from), Place::on(to)))];
    evening.begins();
    evening.tv.pass(evening.now);
    let there = route(hdmi(1), Input::CAST);
    assert_eq!(evening.tv.words_for_players(), there);
    evening.ends();
    evening.now += Duration::from_secs(5);
    // Nothing else may happen for a long time after this one turn.
    let order = evening.tv.pass(evening.now);
    assert_eq!(order, Some(Order::Show(hdmi(1))));
    let back = route(Input::CAST, hdmi(1));
    assert_eq!(evening.tv.words_for_players(), back);
}

#[test]
fn nothing_that_is_open_hides_a_cast() {
    for key in [Key::Menu, Key::Input, Key::Home, Key::PictureMode] {
        let mut evening = Evening::accepted();
        evening.press(key);
        assert!(evening.tv.is_open(), "{key:?}");
        assert_eq!(evening.begins(), CAST, "{key:?}");
        assert!(!evening.tv.is_open(), "{key:?}");
    }
    // The dark screen of somebody who only listens to HDMI-1 comes back, as with every input.
    let mut evening = Evening::accepted();
    evening.press(Key::Listen);
    assert_eq!(evening.begins(), Some(Order::Wake(Input::CAST)));
}

#[test]
fn a_tv_that_shows_chromecast_leaves_the_menu_alone() {
    let mut evening = Evening::accepted();
    evening.press(Key::Socket(Input::CAST));
    evening.press(Key::Menu);
    assert_eq!(evening.begins(), None);
    assert!(evening.tv.menu().is_some());
    assert_eq!(evening.tv.notice(), None);
    // Nobody wants to leave an input that they have chosen.
    evening.press(Key::Exit);
    evening.ends();
    assert_eq!(evening.wait(300.0), []);
}

#[test]
fn chromecast_from_a_new_start_ends_in_the_hub() {
    // The TV starts with Chromecast, so nobody knows an input from before.
    let mut evening = Evening::new("google_terms = On\ncurrent_input = Chromecast\n");
    assert_eq!(evening.tv.input(), Input::CAST);
    evening.tv.change(&GOOGLE_TERMS, 0, evening.now);
    assert_eq!(evening.tv.input(), Input::APP);
    assert!(evening.tv.hub_selected());
}

#[test]
fn hub_comes_back_too() {
    // The Hub can be selected from a socket or Chromecast.
    for below in [hdmi(1), Input::CAST] {
        let mut evening = Evening::accepted();
        evening.press(Key::Socket(below));
        evening.press(Key::Home);
        assert!(evening.tv.hub.is_some());
        let order = Some(Order::Show(Input::CAST));
        assert_eq!(evening.begins(), order);
        assert_eq!(evening.tv.value(&CURRENT_INPUT), 5);
        assert_eq!(
            Tv::new(Settings::read(&evening.tv.settings().text()), evening.now).input(),
            Input::APP
        );
        assert!(evening.tv.hub.is_none());
        evening.ends();
        assert_eq!(evening.wait(5.0), [Order::Show(Input::APP)]);
        assert!(evening.tv.hub.is_some());
        assert_eq!(evening.tv.input(), Input::APP);
    }
}

#[test]
fn the_owner_decides_whether_a_cast_shows_itself() {
    let both = || vec![&HUB, &GOOGLE_TERMS];
    for (settings, parts) in [
        ("", both()),
        ("google_terms = On\nshow_casts = Off\n", both()),
        ("google_terms = On\n", vec![&HUB]),
    ] {
        let mut evening = Evening::with(settings, parts);
        assert_eq!(evening.begins(), None, "{settings}");
        evening.ends();
        assert_eq!(evening.wait(60.0), []);
        // No page with terms either, and no word.
        assert!(!evening.tv.is_open() && evening.tv.notice().is_none());
    }
    // Who turns it off during a cast still gets the input before back.
    let mut evening = Evening::accepted();
    evening.begins();
    let now = evening.now;
    evening.tv.change(&SHOW_CASTS, 0, now);
    evening.ends();
    assert_eq!(evening.wait(5.0), [Order::Show(hdmi(1))]);
    assert_eq!(evening.begins(), None);
}

#[test]
fn whoever_chooses_something_has_peace_from_this_cast() {
    // Keys, a phone, a device at a socket, Hub and Chromecast itself.
    let choices: [fn(&mut Evening) -> Option<Order>; 6] = [
        |evening| evening.press(Key::Socket(hdmi(2))),
        |evening| evening.press(Key::Last),
        |evening| evening.tv.change(&CURRENT_INPUT, 2, evening.now),
        |evening| {
            evening.tv.hear(&[0x40, 0x04], evening.now);
            evening.tv.hear(&[0x4f, 0x82, 0x20, 0x00], evening.now)
        },
        |evening| evening.press(Key::Home),
        |evening| evening.press(Key::Socket(Input::CAST)),
    ];
    for (number, choose) in choices.into_iter().enumerate() {
        let mut evening = Evening::accepted();
        evening.begins();
        evening.wait(1200.0);
        let order = choose(&mut evening);
        let input = evening.tv.input();
        assert_eq!(order.is_some(), number < 5, "choice {number}");
        assert_eq!(input != Input::CAST, number < 5, "choice {number}");
        assert_eq!(evening.tv.hub.is_some(), number == 4);
        // The app fails and begins again, and the phone tries it once more.
        for _ in 0..20 {
            evening.wait(1.0);
            evening.ends();
            evening.wait(1.0);
            assert_eq!(evening.begins(), None, "choice {number}");
        }
        evening.ends();
        assert_eq!(evening.wait(300.0), [], "choice {number}");
        assert_eq!(evening.tv.input(), input, "choice {number}");
        // The next cast is a new one.
        assert_eq!(evening.begins(), CAST.filter(|_| number < 5));
    }
}

#[test]
fn a_choice_without_a_cast_changes_nothing_for_the_next_one() {
    let mut evening = Evening::accepted();
    evening.press(Key::Socket(hdmi(2)));
    assert_eq!(evening.begins(), CAST);
    evening.ends();
    assert_eq!(evening.wait(5.0), [Order::Show(hdmi(2))]);
    // Also right after the TV has gone back.
    evening.press(Key::Socket(hdmi(5)));
    assert_eq!(evening.begins(), CAST);
}

#[test]
fn another_cast_during_the_first_one_is_new() {
    let mut evening = Evening::accepted();
    evening.begins();
    evening.wait(60.0);
    // The TV shows it already, and still knows where it was.
    assert_eq!(evening.begins(), None);
    evening.ends();
    assert_eq!(evening.wait(5.0), [Order::Show(hdmi(1))]);
    // The first one still runs, but somebody does something else. Then somebody casts more.
    evening.begins();
    evening.wait(60.0);
    evening.press(Key::Socket(hdmi(2)));
    evening.wait(60.0);
    assert_eq!(evening.begins(), CAST);
    evening.ends();
    let orders = evening.wait(60.0);
    assert_eq!(orders, [Order::Show(hdmi(2))]);
}

#[test]
fn a_cast_that_ends_and_begins_all_the_time_does_not_move_the_tv() {
    // How often the TV changes its input in ten minutes, with this many seconds of a cast and of
    // nothing after it.
    let changes = |cast: f32, nothing: f32| {
        let mut evening = Evening::accepted();
        let mut orders = Vec::new();
        for _ in 0..(600.0 / (cast + nothing)) as usize {
            orders.extend(evening.begins());
            orders.extend(evening.wait(cast));
            evening.ends();
            orders.extend(evening.wait(nothing));
        }
        orders.len()
    };
    assert_eq!(changes(0.5, 0.5), 1);
    assert_eq!(changes(10.0, 4.9), 1);
    // The TV has gone back once before the next one came, and waits longer from then on.
    assert_eq!(changes(1.0, 6.0), 3);
    assert_eq!(changes(1.0, 15.0), 5);
    assert_eq!(changes(1.0, 45.0), 9);
    // This is how people do it. Each cast shows itself, and the TV goes back after each.
    assert_eq!(changes(120.0, 80.0), 6);
}

#[test]
fn a_choice_by_hand_ends_the_longer_waits() {
    let mut evening = Evening::accepted();
    for wait in [5.0, 10.0, 20.0, 40.0, 60.0, 60.0] {
        assert_eq!(evening.begins(), CAST);
        evening.ends();
        assert_eq!(evening.wait(wait - 0.1), []);
        assert_eq!(evening.wait(0.2), [Order::Show(hdmi(1))]);
    }
    evening.begins();
    evening.press(Key::Socket(hdmi(2)));
    evening.ends();
    evening.wait(10.0);
    assert_eq!(evening.begins(), CAST);
    evening.ends();
    assert_eq!(evening.wait(5.0), [Order::Show(hdmi(2))]);
}

#[test]
fn the_tv_does_not_go_back_under_the_hands_of_a_person() {
    for key in [Key::Menu, Key::Input, Key::PictureMode] {
        let mut evening = Evening::accepted();
        evening.begins();
        evening.ends();
        evening.wait(4.0);
        evening.press(key);
        assert_eq!(evening.wait(3.0), [], "{key:?}");
        assert!(evening.tv.is_open(), "{key:?}");
        evening.press(Key::Exit);
        assert_eq!(evening.wait(0.0), [Order::Show(hdmi(1))], "{key:?}");
    }
    // Somebody listens to music in the dark. The end of it must not light up the room.
    let mut evening = Evening::accepted();
    evening.begins();
    evening.press(Key::Listen);
    evening.ends();
    assert_eq!(evening.wait(3600.0), []);
    assert_eq!(evening.press(Key::Info), Some(Order::Screen(true)));
    assert_eq!(evening.wait(0.0), [Order::Show(hdmi(1))]);
}

#[test]
fn a_tv_that_is_off_shows_no_cast_and_begins_where_a_person_was() {
    for (mode, off) in [("Eco Mode", Order::Off), ("Quick Start", Order::Sleep)] {
        let settings = format!("google_terms = On\npower_mode = {mode}\n");
        let mut evening = Evening::new(&settings);
        evening.press(Key::Socket(hdmi(3)));
        evening.begins();
        assert_eq!(evening.press(Key::Power), Some(off));
        // That is what the next start reads.
        let now = evening.now;
        let next = Tv::new(Settings::read(&evening.tv.settings().text()), now);
        assert_eq!(next.input(), hdmi(3));
        assert_eq!(evening.begins(), None);
        assert_eq!(evening.tv.notice(), None);
        evening.ends();
        assert_eq!(evening.wait(60.0), []);
        assert_eq!(evening.press(Key::Power), Some(Order::Wake(hdmi(3))));
        assert_eq!(evening.begins(), CAST);
    }
    // Chromecast stays if a person has chosen it.
    let mut evening = Evening::accepted();
    evening.press(Key::Socket(Input::CAST));
    evening.begins();
    evening.press(Key::Power);
    assert_eq!(evening.tv.input(), Input::CAST);
}

#[test]
fn a_cast_turns_the_tv_on_and_nobody_has_to_turn_it_off() {
    let mut night = Evening::asleep("");
    for _ in 0..3 {
        assert_eq!(night.begins(), WAKES);
        // It begins with Chromecast and says why it is on.
        assert_eq!(night.tv.input(), Input::CAST);
        assert_eq!(night.tv.notice(), Some("Somebody is casting to this TV."));
        assert_eq!(night.wait(7200.0), []);
        night.ends();
        assert_eq!(night.wait(4.9), []);
        assert_eq!(night.tv.notice(), None);
        assert_eq!(night.wait(0.2), []);
        assert!(night.tv.notice().unwrap().contains("turns off"));
        assert_eq!(night.wait(OFF_AFTER - 5.2), []);
        assert_eq!(night.wait(0.2), [Order::Sleep]);
        assert!(night.tv.is_asleep());
        assert_eq!(night.wait(3600.0), []);
    }
    // A person gets their own input, and the TV stays on for them.
    assert_eq!(night.press(Key::Power), Some(Order::Wake(hdmi(3))));
    assert_eq!(night.wait(7200.0), []);
}

#[test]
fn a_tv_that_somebody_has_used_stays_on_after_the_cast() {
    // During the cast, right after it, and in the minute with the warning.
    for (during, after) in [(true, 0.0), (false, 2.0), (false, 40.0)] {
        for key in [Key::Louder, Key::Down, Key::Info] {
            let mut night = Evening::asleep("");
            night.begins();
            night.wait(1200.0);
            if during {
                night.press(key);
                night.wait(1200.0);
            }
            night.ends();
            night.wait(after);
            if !during {
                night.press(key);
                let stays = night.tv.notice() == Some("The TV stays on.");
                assert_eq!(stays, after > 5.0, "{key:?}");
            }
            night.press(Key::Exit);
            // The input before comes back, as after every cast.
            assert_eq!(night.wait(4.9), [], "{key:?} after {after} s");
            assert_eq!(night.wait(0.2), [Order::Show(hdmi(3))], "{key:?}");
            assert_eq!(night.wait(7200.0), [], "{key:?}");
        }
    }
}

#[test]
fn an_input_of_a_phone_counts_as_use_and_other_settings_do_not() {
    // Home automation sets such things as soon as a TV turns on.
    let mut night = Evening::asleep("");
    night.begins();
    let now = night.now;
    for (setting, value) in [(&VOLUME, 12), (&BACKLIGHT, 30)] {
        night.tv.change(setting, value, now);
    }
    night.ends();
    assert_eq!(night.wait(OFF_AFTER), [Order::Sleep]);
    // Chromecast itself is a choice, too.
    for input in [hdmi(2), Input::CAST] {
        let mut night = Evening::asleep("");
        night.begins();
        let place = i16::from(input.number()) - 1;
        let now = night.now;
        night.tv.change(&CURRENT_INPUT, place, now);
        night.ends();
        assert_eq!(night.wait(7200.0), [], "{input}");
        assert_eq!(night.tv.input(), input);
    }
}

#[test]
fn another_cast_in_the_last_minute_keeps_the_tv_on_until_its_own_end() {
    let mut night = Evening::asleep("");
    night.begins();
    night.ends();
    night.wait(OFF_AFTER - 1.0);
    assert_eq!(night.begins(), None);
    assert_eq!(night.wait(0.0), []);
    assert_eq!(night.tv.notice(), None);
    assert_eq!(night.wait(7200.0), []);
    night.ends();
    assert_eq!(night.wait(OFF_AFTER), [Order::Sleep]);
}

#[test]
fn only_a_sender_turns_the_tv_on_and_only_if_the_owner_wants_that() {
    let mut night = Evening::asleep("");
    assert_eq!(night.tv.casts(true, false, night.now), None);
    night.ends();
    night.wait(60.0);
    assert_eq!(night.begins(), WAKES);
    let mut night = Evening::asleep("wake_for_casts = Off\n");
    assert_eq!(night.begins(), None);
    // Each of the two switches is for itself.
    let mut night = Evening::asleep("show_casts = Off\n");
    assert_eq!(night.begins(), WAKES);
    let mut night = Evening::asleep("");
    night.tv.change(&GOOGLE_TERMS, 0, night.now);
    assert_eq!(night.begins(), None);
    // The processor is about to lose its power.
    let mut night = Evening::accepted();
    assert_eq!(night.press(Key::Power), Some(Order::Off));
    night.wait(6.0);
    assert_eq!(night.begins(), None);
    // The switch says why it does nothing then, and keeps its value.
    let tv = &mut night.tv;
    assert!(
        tv.obstacle(&WAKE_FOR_CASTS)
            .unwrap()
            .contains("Quick Start")
    );
    assert_eq!(tv.value(&WAKE_FOR_CASTS), 1);
    tv.change(&POWER_MODE, 1, night.now);
    assert_eq!(tv.obstacle(&WAKE_FOR_CASTS), None);
}

#[test]
fn whoever_turns_the_tv_off_during_a_cast_has_peace_from_it() {
    // It was on before, or the cast has turned it on.
    let on = "google_terms = On\npower_mode = Quick Start\n";
    for mut evening in [Evening::new(on), Evening::asleep("")] {
        assert!(evening.begins().is_some());
        evening.wait(60.0);
        assert_eq!(evening.press(Key::Power), Some(Order::Sleep));
        for _ in 0..20 {
            evening.wait(1.0);
            evening.ends();
            evening.wait(1.0);
            assert_eq!(evening.begins(), None);
        }
        evening.ends();
        assert_eq!(evening.wait(5.0), []);
        assert_eq!(evening.begins(), WAKES);
    }
}

#[test]
fn the_sleep_timer_also_ends_an_evening_with_casts() {
    let mut night = Evening::asleep("");
    night.begins();
    let now = night.now;
    night
        .tv
        .change(&crate::settings::general::SLEEP_TIMER, 1, now);
    assert_eq!(night.wait(1799.0), []);
    assert_eq!(night.wait(2.0), [Order::Sleep]);
    // The cast still runs, and its end wakes nobody.
    night.ends();
    assert_eq!(night.wait(3600.0), []);
    assert_eq!(night.press(Key::Power), Some(Order::Wake(hdmi(3))));
}

#[test]
fn chromecast_goes_with_googles_terms_and_the_tv_does_not_move_again() {
    let mut evening = Evening::accepted();
    evening.press(Key::Socket(hdmi(4)));
    evening.begins();
    let now = evening.now;
    let order = evening.tv.change(&GOOGLE_TERMS, 0, now);
    assert_eq!(order, Some(Order::Show(hdmi(4))));
    evening.ends();
    assert_eq!(evening.wait(60.0), []);
}

#[test]
fn a_cast_opens_no_lock() {
    let mut evening = Evening::accepted();
    evening.tv.set_pin(Some("4711")).unwrap();
    evening.tv.lock(Input::CAST, true);
    assert_eq!(evening.begins(), None);
    let words = "Chromecast is locked. Choose it to enter the PIN.";
    assert_eq!(evening.tv.notice(), Some(words));
    assert!(evening.tv.input() == hdmi(1) && !evening.tv.is_open());
    // An app that begins again and again gets no more than that.
    for _ in 0..10 {
        evening.wait(1.0);
        assert_eq!(evening.begins(), None);
    }
    assert_eq!(evening.tv.notice(), None);
    // The TV is on Chromecast with the PIN, and stays there because a person wanted it.
    evening.press(Key::Socket(Input::CAST));
    let now = evening.now;
    let (_, typed) = evening.tv.answer(r#"{"order":"type","text":"4711"}"#, now);
    assert_eq!(typed, None);
    assert_eq!(evening.press(Key::Ok), CAST);
    evening.ends();
    assert_eq!(evening.wait(60.0), []);
    assert_eq!(evening.begins(), None);
    // Nobody has to be there while the TV is off. Turning it off has locked Chromecast again.
    let mut night = Evening::asleep("");
    night.tv.set_pin(Some("4711")).unwrap();
    night.tv.lock(Input::CAST, true);
    for _ in 0..3 {
        assert_eq!(night.begins(), None);
        assert!(night.tv.is_asleep());
        night.ends();
        night.wait(60.0);
    }
    night.tv.lock(Input::CAST, false);
    assert_eq!(night.begins(), WAKES);
}

#[test]
fn the_tv_does_not_go_back_to_a_locked_input() {
    for in_hub in [false, true] {
        let mut evening = Evening::accepted();
        evening.press(Key::Socket(hdmi(3)));
        evening.tv.set_pin(Some("4711")).unwrap();
        evening.tv.lock(hdmi(3), true);
        if in_hub {
            evening.press(Key::Home);
        }
        assert_eq!(evening.begins(), CAST);
        // Nor does the next start begin there.
        let mut off = evening.tv.clone();
        off.press(Key::Power, evening.now);
        let next = Tv::new(Settings::read(&off.settings().text()), evening.now);
        let start = if in_hub { Input::APP } else { hdmi(1) };
        assert_eq!((off.input(), next.input()), (start, start));
        evening.ends();
        let back: &[_] = if in_hub {
            &[Order::Show(Input::APP)]
        } else {
            &[]
        };
        assert_eq!(evening.wait(5.0), back);
        assert_eq!(evening.tv.notice(), Some("The cast is over."));
        assert_eq!(
            evening.tv.input(),
            if in_hub { Input::APP } else { Input::CAST }
        );
        assert_eq!(evening.tv.hub.is_some(), in_hub);
        assert!(evening.tv.menu().is_none());
        assert_eq!(evening.wait(60.0), []);
    }
}

#[test]
fn cast_recovery_with_network_off_never_opens_the_empty_input() {
    use crate::settings::general::NETWORK;
    let mut e = Evening::accepted();
    e.press(Key::Socket(hdmi(5)));
    assert_eq!(e.press(Key::Socket(Input::CAST)), CAST);
    let _ = e.tv.meet_receiver("11111111111111111111111111111111");
    assert_eq!(e.tv.change(&NETWORK, 0, e.now), Some(Order::Show(hdmi(5))));
    assert_eq!(e.tv.notice(), Some(OFFLINE));
    assert_eq!(e.tv.connected(Input::CAST), Some(false));
    assert_eq!(e.begins(), None);
    assert_eq!(e.press(Key::Socket(Input::CAST)), None);
    assert_eq!(e.tv.input(), hdmi(5));
    assert!(e.tv.receiver.number.is_none());
    assert!(e.tv.menu().is_none());
    e.tv.change(&NETWORK, 1, e.now);
    assert_eq!(e.press(Key::Socket(Input::CAST)), CAST);
}

#[test]
fn losing_both_hub_and_cast_leaves_the_input_chooser_in_control() {
    use crate::settings::general::NETWORK;
    let mut e = Evening::accepted();
    e.press(Key::Home);
    assert_eq!(e.begins(), CAST);
    e.tv.hub_running(false, e.now);
    assert_eq!(
        e.tv.change(&NETWORK, 0, e.now),
        Some(Order::Show(Input::APP))
    );
    assert!(e.tv.hub_unavailable() && e.tv.choice().is_some());
    e.press(Key::Input);
    e.press(Key::Back);
    assert!(e.wait(15.0).is_empty());
    assert!(e.tv.hub_unavailable() && e.tv.choice().is_some());
}

#[test]
fn cast_recovery_covers_startup_crash_and_repeated_failure_without_bypassing_locks() {
    let mut e = Evening::accepted();
    e.tv.monitor_receiver(e.now);
    e.press(Key::Socket(hdmi(3)));
    e.tv.set_pin(Some("4711")).unwrap();
    e.tv.lock(hdmi(3), true);
    assert_eq!(e.press(Key::Socket(Input::CAST)), CAST);
    assert!(e.wait(29.0).is_empty());
    assert_eq!(e.wait(1.0), [Order::Show(hdmi(1))]);
    assert_eq!(e.tv.notice(), Some(RECEIVER));
    assert!(e.tv.pin.is_none());
    e.wait(6.0);
    assert_eq!(e.begins(), CAST);
    e.tv.receiver_ended(e.now);
    e.wait(3.0);
    e.tv.receiver_ended(e.now);
    assert_eq!(e.wait(2.0), [Order::Show(hdmi(1))]);
    assert_eq!(e.tv.notice(), Some(RECEIVER));
}

#[test]
fn cast_recovery_respects_a_new_title_the_menu_and_a_new_input() {
    let mut e = Evening::accepted();
    e.press(Key::Socket(hdmi(2)));
    assert_eq!(e.begins(), CAST);
    e.tv.cast_movie(CastMovie::Failed, e.now);
    e.wait(7.0);
    e.tv.cast_movie(CastMovie::Runs, e.now);
    assert_eq!(e.wait(5.0), []);
    assert_eq!(e.tv.input(), Input::CAST);
    e.tv.cast_movie(CastMovie::Failed, e.now);
    e.press(Key::Menu);
    assert_eq!(e.wait(11.0), []);
    assert_eq!(e.tv.input(), Input::CAST);
    e.press(Key::Back);
    assert_eq!(e.wait(0.1), []);
    assert_eq!(e.tv.input(), Input::CAST);
    assert_eq!(e.press(Key::Back), Some(Order::Show(hdmi(2))));
    e.press(Key::Socket(Input::CAST));
    e.tv.cast_movie(CastMovie::Failed, e.now);
    e.press(Key::Socket(hdmi(5)));
    assert_eq!(e.wait(15.0), []);
    assert_eq!(e.tv.input(), hdmi(5));
}

#[test]
fn offline_wake_cannot_choose_chromecast_and_a_new_receiver_can_recover() {
    use crate::settings::general::NETWORK;
    let mut e = Evening::asleep("");
    e.tv.change(&NETWORK, 0, e.now);
    assert_eq!(
        e.press(Key::Socket(Input::CAST)),
        Some(Order::Wake(hdmi(3)))
    );
    assert_eq!(e.tv.notice(), Some(OFFLINE));
    e.tv.change(&NETWORK, 1, e.now);
    e.tv.monitor_receiver(e.now);
    assert_eq!(e.press(Key::Socket(Input::CAST)), CAST);
    e.tv.receiver_ended(e.now);
    assert_eq!(e.wait(2.0), []);
    introduce(&mut e);
    assert!(!e.tv.casting.ready);
    e.ends();
    assert_eq!(e.wait(31.0), []);
    assert_eq!(e.tv.input(), Input::CAST);
}

#[test]
fn a_failed_receiver_after_wake_sleeps_once_and_remembers_the_previous_socket() {
    let mut night = Evening::asleep("");
    assert_eq!(night.begins(), WAKES);
    night.tv.receiver_ended(night.now);
    night.tv.cast_movie(CastMovie::Failed, night.now);
    assert_eq!(night.wait(10.0), [Order::Sleep]);
    assert!(night.tv.is_asleep());
    assert_eq!(night.wait(120.0), []);
    assert_eq!(night.press(Key::Power), Some(Order::Wake(hdmi(3))));
}

#[test]
fn a_new_app_has_time_to_load_even_after_a_terminal_movie_error() {
    let mut e = Evening::accepted();
    assert_eq!(e.begins(), CAST);
    e.tv.cast_movie(CastMovie::Failed, e.now);
    e.wait(9.0);
    assert_eq!(e.begins(), None);
    assert_eq!(e.wait(35.0), []);
    assert_eq!(e.tv.input(), Input::CAST);
    e.ends();
    assert_eq!(e.wait(5.0), [Order::Show(hdmi(1))]);
}

#[test]
fn a_new_stream_cannot_overrule_back_after_a_failed_film() {
    let mut e = Evening::accepted();
    assert_eq!(e.tv.cast_movie(CastMovie::Runs, e.now), None);
    e.press(Key::Socket(hdmi(3)));
    assert_eq!(e.begins(), CAST);
    e.tv.cast_movie(CastMovie::Failed, e.now);
    assert_eq!(e.press(Key::Back), Some(Order::Show(hdmi(3))));
    let previous = e.tv.clone();
    assert_eq!(e.tv.cast_movie(CastMovie::Runs, e.now), None);
    assert_eq!(e.wait(11.0), []);
    e.ends();
    assert_eq!(e.wait(10.0), []);
    assert_eq!(e.tv.cast_movie(CastMovie::Runs, e.now), None);

    for action in 0..6 {
        let mut tv = previous.clone();
        match action {
            0 => {
                tv.press(Key::Socket(hdmi(5)), e.now);
            }
            1 => {
                tv.press(Key::Home, e.now);
            }
            2 => {
                tv.casts(false, false, e.now);
            }
            3 => tv.receiver_ended(e.now),
            4 => {
                tv.change(&SHOW_CASTS, 0, e.now);
            }
            _ => {
                tv.set_pin(Some("4711")).unwrap();
                tv.lock(Input::CAST, true);
            }
        }
        assert_eq!(
            tv.cast_movie(CastMovie::Runs, e.now),
            None,
            "action {action}"
        );
        assert_ne!(tv.input(), Input::CAST);
        assert!(tv.pin.is_none());
    }
}

#[test]
fn automatic_returns_from_crashes_have_the_same_backoff_as_normal_ends() {
    for media in [false, true] {
        let mut e = Evening::accepted();
        let mut switches = 0;
        for _ in 0..8 {
            switches += usize::from(e.begins().is_some());
            e.wait(1.0);
            if media {
                e.tv.cast_movie(CastMovie::Failed, e.now);
                e.ends();
            } else {
                e.tv.receiver_ended(e.now);
            }
            switches += e.wait(14.0).len();
        }
        assert_eq!(switches, 5, "media failure {media}");
        assert_eq!(e.wait(7.0), [Order::Show(hdmi(1))]);
    }
}

#[test]
fn a_failed_visit_returns_to_hub_without_unlocking_the_previous_input() {
    let mut e = Evening::accepted();
    e.press(Key::Socket(hdmi(3)));
    e.press(Key::Home);
    e.tv.set_pin(Some("4711")).unwrap();
    e.tv.lock(hdmi(3), true);
    assert_eq!(e.begins(), CAST);
    e.tv.cast_movie(CastMovie::Failed, e.now);
    let mut via_back = e.tv.clone();
    assert_eq!(
        via_back.press(Key::Back, e.now),
        Some(Order::Show(Input::APP))
    );
    assert!(via_back.hub.is_some() && via_back.pin.is_none());
    assert_eq!(e.wait(10.0), []);
    e.ends();
    assert_eq!(e.wait(5.0), [Order::Show(Input::APP)]);
    assert!(e.tv.hub.is_some() && e.tv.pin.is_none());
    assert_ne!(e.tv.notice(), Some(BACK));
}

#[test]
fn hub_lock_also_applies_to_a_cast_return() {
    let mut e = Evening::accepted();
    e.press(Key::Home);
    e.tv.set_pin(Some("4711")).unwrap();
    e.tv.lock_hub(true);
    assert_eq!(e.begins(), CAST);
    e.ends();
    assert_eq!(e.wait(5.0), [Order::Show(Input::APP)]);
    assert!(e.tv.hub.is_none());
    assert!(e.tv.keyboard().is_some_and(|k| k.is_pin()));
}

fn introduce(e: &mut Evening) {
    assert!(e.tv.meet_receiver("11111111111111111111111111111111"));
}

#[test]
fn a_saved_number_does_not_rescue_a_blocked_receiver_or_a_crash_loop() {
    for exits in [false, true] {
        let mut e = Evening::accepted();
        e.tv.monitor_receiver(e.now);
        assert_eq!(e.press(Key::Socket(Input::CAST)), CAST);
        introduce(&mut e);
        assert!(!e.tv.casting.ready);
        if exits {
            e.tv.receiver_ended(e.now);
            for _ in 0..4 {
                assert_eq!(e.wait(1.), []);
                introduce(&mut e);
                e.tv.receiver_ended(e.now);
            }
        } else {
            assert_eq!(e.wait(29.), []);
        }
        assert_eq!(e.wait(1.), [Order::Show(hdmi(1))]);
        assert_eq!(e.tv.notice(), Some(RECEIVER));
    }
}

#[test]
fn a_queued_movie_start_cannot_rescue_a_receiver_that_has_exited() {
    for restarted in [false, true] {
        let mut e = Evening::accepted();
        e.tv.monitor_receiver(e.now);
        assert_eq!(e.press(Key::Socket(Input::CAST)), CAST);
        assert_eq!(e.begins(), None);
        e.tv.receiver_ended(e.now);
        let deadline = e.tv.casting.failure;
        assert!(deadline.is_some());
        assert_eq!(e.wait(4.), []);
        e.tv.cast_movie(CastMovie::Runs, e.now);
        assert!(!e.tv.casting.ready);
        assert_eq!(e.tv.casting.failure, deadline);
        if restarted {
            e.ends(); // The receiver itself opened its idle page.
            assert!(e.tv.receiver_available());
            assert_eq!(e.wait(2.), []);
            assert_eq!(e.tv.input(), Input::CAST);
        } else {
            assert_eq!(e.wait(1.), [Order::Show(hdmi(1))]);
            assert_eq!(e.tv.notice(), Some(RECEIVER));
        }
    }
}

#[test]
fn a_receiver_restart_has_time_for_its_own_first_app() {
    let mut e = Evening::accepted();
    e.tv.monitor_receiver(e.now);
    assert_eq!(e.press(Key::Socket(Input::CAST)), CAST);
    introduce(&mut e);
    // Opening its own idle page is the receiver's first app event.
    e.ends();
    assert!(e.tv.casting.ready);
    e.tv.receiver_ended(e.now);
    introduce(&mut e);
    assert!(!e.tv.casting.ready);
    assert_eq!(e.wait(10.), []);
    e.ends();
    assert!(e.tv.casting.ready);
    assert_eq!(e.wait(31.), []);
    assert_eq!(e.tv.input(), Input::CAST);
}

#[test]
fn a_failed_movie_preserves_manual_cast_and_the_notice_clears_on_retry() {
    let mut e = Evening::accepted();
    assert_eq!(e.press(Key::Socket(Input::CAST)), CAST);
    assert_eq!(e.begins(), None);
    assert_eq!(e.tv.cast_movie(CastMovie::Failed, e.now), None);
    assert_eq!(e.tv.notice(), Some(MEDIA));
    assert_eq!(e.press(Key::Back), None);
    assert_eq!(e.tv.input(), Input::CAST);
    assert!(e.tv.casting.ready);
    assert_eq!(e.tv.cast_movie(CastMovie::Runs, e.now), None);
    assert_ne!(e.tv.notice(), Some(MEDIA));
    e.tv.cast_movie(CastMovie::Failed, e.now);
    assert_eq!(e.wait(65.), []);
    assert_eq!(e.tv.input(), Input::CAST);
    e.ends();
    assert_eq!(e.wait(65.), []);
    e.tv.receiver_ended(e.now);
    assert_eq!(e.wait(15.), [Order::Show(hdmi(1))]);
    assert_eq!(e.tv.notice(), Some(RECEIVER));
}

#[test]
fn a_failed_wake_movie_can_retry_until_the_same_app_closes() {
    let mut e = Evening::asleep("");
    assert_eq!(e.begins(), WAKES);
    e.tv.cast_movie(CastMovie::Failed, e.now);
    assert_eq!(e.tv.notice(), Some(MEDIA));
    assert_eq!(e.wait(75.), []);
    assert_eq!(e.tv.input(), Input::CAST);
    assert_eq!(e.tv.cast_movie(CastMovie::Runs, e.now), None);
    assert_eq!(e.wait(20.), []);
    e.ends();
    assert_eq!(e.wait(OFF_AFTER), [Order::Sleep]);
    assert_eq!(e.press(Key::Power), Some(Order::Wake(hdmi(3))));
}

#[test]
fn repeated_failures_wait_for_app_close_or_a_choice() {
    let mut e = Evening::accepted();
    assert_eq!(e.begins(), CAST);
    for _ in 0..3 {
        e.tv.cast_movie(CastMovie::Failed, e.now);
        assert_eq!(e.tv.notice(), Some(BACK));
        assert_eq!(e.wait(21.), []);
    }
    e.ends();
    assert_eq!(e.wait(4.9), []);
    assert_eq!(e.wait(0.1), [Order::Show(hdmi(1))]);
    assert_eq!(e.tv.cast_movie(CastMovie::Runs, e.now), None);
    assert_eq!(e.tv.input(), hdmi(1));
}

#[test]
fn a_slow_retry_in_the_same_app_never_visits_hdmi_between_titles() {
    let mut e = Evening::accepted();
    e.press(Key::Socket(hdmi(3)));
    assert_eq!(e.begins(), CAST);
    e.tv.cast_movie(CastMovie::Failed, e.now);
    // A second LOAD arrives after 8.5 s. Until Start, nothing on
    // the media link distinguishes this from an idle app.
    assert_eq!(e.wait(8.5), []);
    assert_eq!(e.wait(3.), []);
    assert_eq!(e.tv.input(), Input::CAST);
    assert_eq!(e.tv.cast_movie(CastMovie::Runs, e.now), None);
    assert_eq!(e.press(Key::Back), None);
    assert_eq!(e.wait(60.), []);
    e.ends();
    assert_eq!(e.wait(5.), [Order::Show(hdmi(3))]);
}

#[test]
fn a_failed_automatic_cast_offers_back_immediately_and_after_the_notice() {
    for wait in [0., 15., 300.] {
        let mut e = Evening::accepted();
        e.press(Key::Socket(hdmi(3)));
        assert_eq!(e.begins(), CAST);
        assert_eq!(e.tv.cast_movie(CastMovie::Failed, e.now), None);
        assert!(e.tv.notice().unwrap().contains("Back"));
        assert_eq!(e.wait(wait), []);
        assert_eq!(e.press(Key::Back), Some(Order::Show(hdmi(3))));
        assert!(e.tv.notice().is_none());
        assert_eq!(e.tv.cast_movie(CastMovie::Runs, e.now), None);
        assert_eq!(e.tv.cast_movie(CastMovie::Failed, e.now), None);
        assert_eq!(e.wait(21.), []);
        assert_eq!(e.tv.input(), hdmi(3));
    }
}

#[test]
fn a_new_stream_or_a_manual_choice_clears_the_offer_but_crashes_still_return() {
    let mut e = Evening::accepted();
    assert_eq!(e.begins(), CAST);
    e.tv.cast_movie(CastMovie::Failed, e.now);
    assert_eq!(e.tv.notice(), Some(BACK));
    let mut retry = e.tv.clone();
    retry.cast_movie(CastMovie::Runs, e.now);
    assert!(retry.notice().is_none());
    assert_eq!(retry.press(Key::Back, e.now), None);
    let mut manual = e.tv.clone();
    manual.press(Key::Socket(Input::CAST), e.now);
    assert!(manual.notice().is_none());
    assert_eq!(manual.press(Key::Back, e.now), None);
    e.tv.receiver_ended(e.now);
    assert_eq!(e.wait(5.), [Order::Show(hdmi(1))]);
    assert_eq!(e.tv.notice(), Some(RECEIVER));
}
