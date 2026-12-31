// SPDX-License-Identifier: GPL-2.0-or-later
//! What a person sees after each key, without any chip.
use super::*;
use crate::look::Look;
use crate::settings::picture::{BACKLIGHT, PICTURE_MODE};
use crate::settings::sound::SPEAKERS;
use crate::signal::Hdr;

const REAR_INPUT: Key = Key::Button(Button::Input);
const REAR_UP: Key = Key::Button(Button::Louder);
const REAR_DOWN: Key = Key::Button(Button::Quieter);

fn hdmi(number: u8) -> Input {
    Input::hdmi(number).unwrap()
}

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn tv() -> (Tv, Instant) {
    let now = Instant::now();
    (Tv::new(Settings::default(), now), now)
}

fn picture() -> Option<Signal> {
    Some(Signal {
        width: 1920,
        height: 1080,
        interlaced: false,
        rate: 60,
        hdr: None,
    })
}

/// Press and release keys.
fn tap(tv: &mut Tv, now: Instant, keys: &[Key]) -> Vec<Order> {
    let mut orders = Vec::new();
    for key in keys {
        orders.extend(tv.press(*key, now));
        tv.release();
    }
    orders
}

/// Let the time pass until `end`, and act whenever there is something to do.
fn wait(tv: &mut Tv, end: Instant) -> Vec<Order> {
    let mut orders = Vec::new();
    while let Some(next) = tv.next().filter(|next| *next <= end) {
        orders.extend(tv.pass(next));
    }
    orders.extend(tv.pass(end));
    orders
}

#[test]
fn a_sentence_at_the_start_waits_for_the_light() {
    let (mut tv, now) = tv();
    tv.say_first("Hello.", now);
    wait(&mut tv, now + ms(19_900));
    assert_eq!(tv.notice(), Some("Hello."));
    wait(&mut tv, now + ms(20_000));
    assert_eq!(tv.notice(), None);
    tv.say("Hello.", now + ms(20_000));
    wait(&mut tv, now + ms(24_000));
    assert_eq!(tv.notice(), None);
}

/// Sound that nobody plays.
const LOST: Option<Heard> = Some(Heard {
    format: Format::Dts,
    leaves: Format::Stereo,
});

/// What the TV says about DTS that nobody plays.
fn silence(tv: &mut Tv, now: Instant) -> Option<&str> {
    tv.pass(now);
    tv.notice().filter(|notice| notice.contains("DTS"))
}

#[test]
fn the_tv_says_once_why_it_is_silent() {
    let (mut tv, mut now) = tv();
    assert_eq!(silence(&mut tv, now), None);
    // Two films, one after the other, the second one with the speakers off.
    for speakers in [0, 2] {
        tv.change(&SPEAKERS, speakers, now);
        tv.hears(LOST);
        let words = "The TV cannot play DTS. Choose PCM or Dolby Digital on the device.";
        assert_eq!(silence(&mut tv, now), Some(words));
        now += NOTICE_STAYS;
        assert_eq!(silence(&mut tv, now), None);
        tv.hears(None);
        assert_eq!(silence(&mut tv, now), None);
    }
}

#[test]
fn a_cable_that_is_too_bad_turns_full_color_off_until_somebody_wants_it_again() {
    let (mut tv, now) = tv();
    let is_on = |tv: &Tv| tv.promise().full_color;
    assert_eq!(is_on(&tv), [true; 5]);
    assert_eq!(tv.give_up_full_color(hdmi(2), now), Some(Order::Cards));
    assert_eq!(is_on(&tv), [true, false, true, true, true]);
    assert!(
        tv.notice()
            .unwrap()
            .contains("HDMI-2 cannot do Full UHD Color")
    );
    // The TV remembers it.
    let text = tv.settings().text();
    assert!(text.contains("hdmi2.hdmi_color = Off\n"), "{text}");
    wait(&mut tv, now + ms(9_900));
    assert!(tv.notice().is_some());
    wait(&mut tv, now + ms(10_000));
    assert_eq!(tv.notice(), None);
    // Somebody has turned it off in the same moment.
    assert_eq!(tv.give_up_full_color(hdmi(2), now), None);
    assert_eq!(tv.notice(), None);
    let order = tv.change_of(&FULL_COLOR, hdmi(2), 1, now);
    assert_eq!((order, is_on(&tv)), (Some(Order::Cards), [true; 5]));
}

#[test]
fn full_color_stays_on_for_somebody_who_has_turned_it_on() {
    let (mut tv, now) = tv();
    assert_eq!(tv.promise().by_hand, [false; 5]);
    // On an input that has it already, this is news as well, and the TV remembers it.
    let on = |tv: &mut Tv| tv.change_of(&FULL_COLOR, hdmi(2), 1, now);
    assert_eq!((on(&mut tv), on(&mut tv)), (Some(Order::Cards), None));
    assert_eq!(tv.promise().by_hand, [false, true, false, false, false]);
    let text = tv.settings().text();
    assert!(text.contains("hdmi2.hdmi_color = On\n"), "{text}");
    assert!(Settings::read(&text).has_full_color_by_hand(hdmi(2)));
    // The verdict about the time before comes too late.
    assert_eq!(tv.give_up_full_color(hdmi(2), now), None);
    assert_eq!((tv.promise().full_color, tv.notice()), ([true; 5], None));
    tv.doubt_full_color(hdmi(2), now);
    let words =
        "No picture from HDMI-2. If the cable cannot do Full UHD Color, turn it off in the menu.";
    assert_eq!(tv.notice(), Some(words));
    assert_eq!(tv.promise().full_color, [true; 5]);
    // Off is a choice, too, and has nothing to do with this.
    let order = tv.change_of(&FULL_COLOR, hdmi(2), 0, now);
    assert_eq!(
        (order, tv.promise().by_hand),
        (Some(Order::Cards), [false; 5])
    );
}

#[test]
fn nobody_reads_why_it_is_silent_without_expecting_sound() {
    for key in [Key::Mute, Key::Listen] {
        let (mut tv, now) = tv();
        tap(&mut tv, now, &[key]);
        tv.hears(LOST);
        assert_eq!(silence(&mut tv, now), None, "{key:?}");
        tap(&mut tv, now, &[key]);
        assert!(silence(&mut tv, now).is_some(), "{key:?}");
    }
    // It is over before the sound is wanted again.
    let (mut tv, now) = tv();
    tap(&mut tv, now, &[Key::Mute]);
    tv.hears(LOST);
    tv.hears(None);
    tap(&mut tv, now, &[Key::Mute]);
    assert_eq!(silence(&mut tv, now), None);
}

#[test]
fn a_socket_s_own_key_shows_it_at_once() {
    let (mut tv, now) = tv();
    let key = Key::Socket(hdmi(5));
    assert_eq!(tap(&mut tv, now, &[key]), [Order::Show(hdmi(5))]);
    assert!(tv.shows_label());
    // Without a picture, the same key asks for another try. With one, it changes nothing.
    assert_eq!(tap(&mut tv, now, &[key]), [Order::Show(hdmi(5))]);
    tv.picture(picture(), now);
    assert_eq!(tap(&mut tv, now, &[key]), []);
}

#[test]
fn the_input_and_the_volume_come_back_after_a_new_start() {
    for number in 1..=5 {
        let (mut tv, now) = tv();
        // From another one, so that each of them is a real choice.
        let other = hdmi(number % 5 + 1);
        let keys = [Key::Socket(other), Key::Socket(hdmi(number))];
        tap(&mut tv, now, &keys);
        tap(&mut tv, now, &[Key::Louder, Key::Louder]);
        let tv = Tv::new(Settings::read(&tv.settings().text()), now);
        assert_eq!((tv.input(), tv.volume()), (hdmi(number), 22));
    }
}

#[test]
fn a_saved_hub_starts_inside_even_before_the_service_is_ready() {
    use crate::settings::general::HUB;
    let (mut tv, now) = tv();
    tv.found(vec![&HUB]);
    assert_eq!(tap(&mut tv, now, &[Key::Home]), [Order::Show(Input::APP)]);
    let restart = || Tv::new(Settings::read(&tv.settings().text()), now);
    let mut ready = restart();
    assert_eq!(ready.input(), Input::APP);
    ready.hub_running(false, now);
    ready.found(vec![&HUB]);
    assert!(ready.choice().is_some() && ready.hub_unavailable());
    ready.hub_running(true, now);
    assert!(ready.hub_opening() && ready.choice().is_none());
    assert_eq!(ready.input(), Input::APP);
    let mut missing = restart();
    missing.found(vec![]);
    assert!(missing.choice().is_some());
    assert_eq!(tap(&mut missing, now, &[Key::Back, Key::Exit]), []);
    assert!(missing.choice().is_some());
    assert_eq!(tap(&mut missing, now, &[Key::Ok]), [Order::Show(hdmi(1))]);
    missing.found(vec![&HUB]);
    assert_eq!(missing.input(), hdmi(1));
    assert!(!missing.hub_selected());
    tv.set_pin(Some("4711")).unwrap();
    tv.lock_hub(true);
    let mut locked = Tv::new(Settings::read(&tv.settings().text()), now);
    locked.found(vec![&HUB]);
    assert!(locked.hub_unavailable() && locked.choice().is_some());
    tap(&mut locked, now, &[Key::Home]);
    assert!(locked.keyboard().is_some_and(|k| k.is_pin()));
    assert!(!locked.hub_selected());
    tap(&mut locked, now, &[Key::Back]);
    locked.pass(now);
    assert!(locked.hub_unavailable() && locked.choice().is_some());
    tap(&mut tv, now, &[Key::Off]);
    assert_eq!(
        tap(&mut tv, now, &[Key::Socket(hdmi(5))]),
        [Order::Wake(hdmi(5))]
    );
    assert!(!tv.hub_selected());
}

#[test]
fn input_again_and_again_goes_on_and_waiting_chooses() {
    let (mut tv, now) = tv();
    let focus = |tv: &Tv| match tv.choice().unwrap().focus {
        Card::Socket(input) => Some(input.number()),
        Card::Menu => None,
        Card::Hub => panic!("Hub is absent"),
    };
    let presses = |tv: &mut Tv| {
        let press = |_| (tap(tv, now, &[Key::Input]), focus(tv)).1;
        (0..7).map(press).collect::<Vec<_>>()
    };
    // The first press only shows the inputs. As long as nobody knows about the devices, each
    // of them can have one. The menu is behind the last one.
    let all = [Some(1), Some(2), Some(3), Some(4), Some(5), None, Some(1)];
    assert_eq!(presses(&mut tv), all);
    tap(&mut tv, now, &[Key::Exit]);
    // Now it passes those without a device.
    tv.plugged([true, false, false, false, true], now);
    let used = [1, 5, 0, 1, 5, 0, 1].map(|number| (number > 0).then_some(number));
    assert_eq!(presses(&mut tv), used);
    tap(&mut tv, now, &[Key::Input]);
    assert_eq!(wait(&mut tv, now + ms(1900)), []);
    assert_eq!(focus(&tv), Some(5));
    assert_eq!(wait(&mut tv, now + ms(2000)), [Order::Show(hdmi(5))]);
    assert_eq!(tv.choice(), None);
    // With no other device there is nothing to pass.
    tv.plugged([false, false, false, false, true], now);
    let all = [Some(5), None, Some(1), Some(2), Some(3), Some(4), Some(5)];
    assert_eq!(presses(&mut tv), all);
}

#[test]
fn the_buttons_of_the_tv_reach_every_card_beside_chromecast() {
    let (mut tv, now) = tv();
    tv.found(vec![&crate::settings::cast::GOOGLE_TERMS]);
    tap(&mut tv, now, &[Key::Input]);
    // There are only two buttons to move with, so they cannot change between the rows.
    let mut seen = Vec::new();
    for _ in 0..7 {
        seen.push(tv.choice().unwrap().focus);
        tap(&mut tv, now, &[Key::Button(Button::Quieter)]);
    }
    let sockets = Input::ALL.map(Card::Socket);
    let all = [&sockets[..], &[Card::Socket(Input::CAST), Card::Menu]].concat();
    assert_eq!(seen, all);
}

#[test]
fn waiting_chooses_only_after_a_key_without_an_ok_beside_it() {
    // What is on the screen after the keys and three seconds, and whether the cards are.
    let after = |keys: &[Key]| {
        let (mut tv, now) = tv();
        let mut orders = tap(&mut tv, now, &[&[Key::Input], keys].concat());
        orders.extend(wait(&mut tv, now + ms(3000)));
        (orders, tv.choice().is_some(), tv.menu().is_some())
    };
    let shows = |number| (vec![Order::Show(hdmi(number))], false, false);
    assert_eq!(after(&[Key::Input]), shows(2));
    assert_eq!(after(&[Key::ChannelUp, Key::ChannelUp]), shows(3));
    assert_eq!(after(&[Key::ChannelDown]), (vec![], false, true));
    let open = (vec![], true, false);
    for keys in [
        &[][..],
        &[Key::Right],
        &[Key::ChannelUp, Key::Left],
        &[REAR_UP],
    ] {
        assert_eq!(after(keys), open, "{keys:?}");
    }
    // The key in the middle does not wait, and Exit takes everything back.
    assert_eq!(after(&[Key::Input, Key::PlayPause]), shows(2));
    assert_eq!(after(&[Key::Input, Key::Exit]), (vec![], false, false));
}

#[test]
fn the_buttons_on_the_tv_are_enough_to_choose_every_input() {
    for wanted in 2..=5 {
        let (mut tv, now) = tv();
        let mut keys = vec![REAR_INPUT];
        keys.extend(vec![REAR_DOWN; usize::from(wanted) - 1]);
        keys.push(REAR_INPUT);
        assert_eq!(tap(&mut tv, now, &keys), [Order::Show(hdmi(wanted))]);
        assert_eq!(tv.volume(), 20);
    }
    let (mut tv, now) = tv();
    let around = [REAR_INPUT, REAR_UP, REAR_UP, REAR_INPUT];
    assert_eq!(tap(&mut tv, now, &around), [Order::Show(hdmi(5))]);
}

#[test]
fn home_leads_to_the_cards_from_everywhere_and_back() {
    let name = [Key::Menu, Key::Up, Key::Ok];
    for open in [&[][..], &[Key::Menu], &name, &[Key::Size], &[Key::Louder]] {
        let (mut tv, now) = tv();
        tap(&mut tv, now, open);
        assert_eq!(tap(&mut tv, now, &[Key::Home]), [], "{open:?}");
        assert_eq!(tv.choice().unwrap().focus, Card::Socket(hdmi(1)));
        assert!(tv.menu().is_none());
        // It waits for a decision, and going back is one.
        assert_eq!(tv.pass(now + CHOICE_WAITS), None);
        assert!(tv.choice().is_some());
        assert_eq!(tap(&mut tv, now, &[Key::Home]), []);
        assert!(tv.choice().is_none() && tv.menu().is_none());
    }
    let (mut tv, now) = tv();
    let keys = [Key::Home, Key::Right, Key::Ok];
    assert_eq!(tap(&mut tv, now, &keys), [Order::Show(hdmi(2))]);
    tap(&mut tv, now, &[Key::Home, Key::Menu]);
    assert!(tv.menu().is_some());
}

#[test]
fn the_volume_keys_of_a_remote_control_always_change_the_volume() {
    let (mut tv, now) = tv();
    tap(&mut tv, now, &[Key::Input, Key::Louder]);
    assert_eq!(tv.choice().unwrap().focus, Card::Socket(hdmi(1)));
    tap(&mut tv, now, &[Key::Menu, Key::Louder]);
    assert!(tv.menu().is_some());
    assert_eq!(tv.volume(), 22);
    // The buttons on the TV do so only while nothing is open.
    tap(&mut tv, now, &[REAR_UP]);
    assert_eq!(tv.volume(), 22);
    tap(&mut tv, now, &[Key::Exit, REAR_UP]);
    assert_eq!(tv.volume(), 23);
}

#[test]
fn the_channel_keys_go_to_the_next_input_with_a_device() {
    let (mut tv, now) = tv();
    let shown = |tv: &mut Tv, key| match tap(tv, now, &[key]).as_slice() {
        [] => None,
        [Order::Show(input)] => Some(input.number()),
        other => panic!("{other:?}"),
    };
    // As long as nobody knows about the devices, each input can have one.
    assert_eq!(shown(&mut tv, Key::ChannelUp), Some(2));
    assert_eq!(shown(&mut tv, Key::ChannelDown), Some(1));
    assert_eq!(shown(&mut tv, Key::ChannelDown), Some(5));
    tv.plugged([true, false, true, false, false], now);
    assert_eq!(
        shown(&mut tv, Key::ChannelDown),
        Some(3),
        "from an empty one"
    );
    assert_eq!(shown(&mut tv, Key::ChannelDown), Some(1));
    assert_eq!(shown(&mut tv, Key::ChannelDown), Some(3));
    tv.plugged([false, false, true, false, false], now);
    assert_eq!(shown(&mut tv, Key::ChannelUp), None);
    assert_eq!(tv.notice(), Some("No other input has a device."));
}

#[test]
fn a_held_channel_key_goes_on_only_in_a_list() {
    let (mut tv, start) = tv();
    let hold = |tv: &mut Tv, now| {
        let first = tv.press(Key::ChannelUp, now);
        let more = wait(tv, now + ms(3000));
        tv.release();
        [first.into_iter().collect(), more].concat()
    };
    assert_eq!(hold(&mut tv, start), [Order::Show(hdmi(2))]);
    tap(&mut tv, start + ms(3000), &[Key::Menu, Key::Down]);
    hold(&mut tv, start + ms(3000));
    let page = tv.menu().unwrap().page(&tv);
    assert_eq!(page.focus, Some(0));
}

#[test]
fn first_pairing_offers_both_links_and_keeps_the_input_underneath() {
    use crate::settings::general::NETWORK;
    let (mut set, now) = tv();
    for parts in [vec![], vec![&NETWORK], vec![&PHONE_CONTROL]] {
        set.found(parts);
        set.offer_phone_setup(now);
        assert!(set.menu().is_none());
    }
    set.found(vec![&NETWORK, &PHONE_CONTROL]);
    tap(&mut set, now, &[Key::Socket(hdmi(5))]);
    let before = set.settings().text();
    set.offer_phone_setup(now);
    let page = set.menu().unwrap().page(&set);
    assert_eq!(page.depth, 0);
    assert_eq!(page.focus, Some(0));
    assert_eq!(page.title, "Add a Phone");
    assert_eq!(page.rows[0].value, crate::view::Value::Page("Wi-Fi".into()));
    assert_eq!(page.rows[1].title, "Bluetooth");
    assert!(!page.rows[1].works);
    tap(&mut set, now, &[REAR_UP, REAR_INPUT]);
    assert!(set.menu().is_none());
    assert_eq!(set.settings().text(), before);
    assert_eq!(set.input(), hdmi(5));
    set.offer_phone_setup(now);
    assert!(tap(&mut set, now, &[Key::Back]).is_empty());
    assert!(set.menu().is_none());
    set.offer_phone_setup(now);
    let now = now + Duration::from_secs(301);
    wait(&mut set, now);
    assert!(set.menu().is_none());
    assert_eq!(set.input(), hdmi(5));
    for key in [Key::Listen, Key::Off] {
        let mut dark = set.clone();
        tap(&mut dark, now, &[key]);
        dark.offer_phone_setup(now);
        assert!(!dark.screen_on() && dark.menu().is_none());
    }
}

#[test]
fn rear_input_dismisses_a_pairing_prompt_without_selecting_under_it() {
    let (mut tv, now) = tv();
    let prompt = r#"{"order":"pin","pin":"1234","request":134567}"#;
    tv.answer(prompt, now);
    assert_eq!(tv.pin(), Some("1234"));
    assert!(tap(&mut tv, now, &[REAR_INPUT]).is_empty());
    assert!(tv.pin().is_none() && tv.choice().is_none());
    tap(&mut tv, now, &[REAR_INPUT, REAR_UP]);
    let before = tv.choice().unwrap();
    tv.answer(prompt, now);
    tap(&mut tv, now, &[REAR_INPUT]);
    assert_eq!(tv.choice(), Some(before));
    tap(&mut tv, now, &[REAR_INPUT]);
    let before = tv.menu().unwrap().page(&tv);
    tv.answer(prompt, now);
    tap(&mut tv, now, &[REAR_INPUT]);
    assert!(tv.pin().is_none());
    assert_eq!(tv.menu().unwrap().page(&tv), before);
    assert_eq!(tv.input(), hdmi(1));
    assert_eq!(tv.volume(), 20);
}

#[test]
fn the_last_key_goes_back_to_the_input_before() {
    let (mut tv, now) = tv();
    // Nobody has changed it since the start, so there is only a choice.
    assert_eq!(tap(&mut tv, now, &[Key::Last]), []);
    assert_eq!(tv.choice().unwrap().focus, Card::Socket(hdmi(1)));
    assert_eq!(tap(&mut tv, now, &[Key::Last]), []);
    assert_eq!(tv.choice(), None, "it also leaves what is open");
    tap(&mut tv, now, &[Key::Socket(hdmi(5))]);
    assert_eq!(tap(&mut tv, now, &[Key::Last]), [Order::Show(hdmi(1))]);
    assert_eq!(tap(&mut tv, now, &[Key::Last]), [Order::Show(hdmi(5))]);
    // The number for a new phone goes away first.
    tv.answer(r#"{"order":"pin","pin":"1234"}"#, now);
    assert_eq!(tap(&mut tv, now, &[Key::Last]), []);
    assert_eq!(tv.pin(), None);
    assert_eq!(tap(&mut tv, now, &[Key::Last]), [Order::Show(hdmi(1))]);
}

#[test]
fn the_small_remote_control_chooses_an_input() {
    let (mut tv, now) = tv();
    let keys = [Key::Input, Key::ChannelUp, Key::ChannelUp, Key::PlayPause];
    assert_eq!(tap(&mut tv, now, &keys), [Order::Show(hdmi(3))]);
    let (up, down) = (Key::ChannelUp, Key::ChannelDown);
    let keys = [Key::Input, up, up, up, down, up, Key::PlayPause];
    assert_eq!(tap(&mut tv, now, &keys), []);
    assert!(tv.menu().is_some(), "it is behind HDMI-5");
}

#[test]
fn the_menu_is_behind_the_last_input() {
    for (key, input) in [
        (REAR_UP, REAR_INPUT),
        (Key::Left, Key::Ok),
        (Key::Up, Key::PlayPause),
    ] {
        let (mut tv, now) = tv();
        assert_eq!(tap(&mut tv, now, &[Key::Input, key, input]), []);
        assert!(tv.menu().is_some() && tv.choice().is_none());
        assert_eq!(tv.volume(), 20);
    }
}

#[test]
fn back_leaves_everything_as_it_was() {
    let (mut tv, now) = tv();
    assert_eq!(tap(&mut tv, now, &[Key::Input, Key::Down, Key::Back]), []);
    assert_eq!((tv.input(), tv.choice()), (hdmi(1), None));
}

#[test]
fn the_volume_stays_within_its_limits_and_mute_ends_when_it_gets_louder() {
    let (mut tv, now) = tv();
    tap(&mut tv, now, &[Key::Quieter; 30]);
    assert_eq!(tv.volume(), 0);
    tap(&mut tv, now, &[Key::Mute]);
    assert!(tv.muted());
    tap(&mut tv, now, &[Key::Quieter]);
    assert!(tv.muted());
    tap(&mut tv, now, &[Key::Louder; 200]);
    assert_eq!((tv.volume(), tv.muted()), (100, false));
}

#[test]
fn a_held_key_repeats_until_it_comes_up() {
    let (mut tv, start) = tv();
    assert_eq!(tv.press(Key::Louder, start), Some(Order::Volume));
    assert_eq!(tv.volume(), 21);
    assert_eq!(tv.pass(start + ms(399)), None);
    let mut now = start;
    for volume in 22..=30 {
        now = tv.next().unwrap();
        assert_eq!(tv.pass(now), Some(Order::Volume));
        assert_eq!(tv.volume(), volume);
    }
    assert_eq!(now - start, FIRST_REPEAT + 8 * NEXT_REPEAT);
    tv.release();
    assert_eq!(tv.pass(now + ms(1000)), None);
    assert_eq!(tv.volume(), 30);
}

#[test]
fn a_lost_release_does_not_make_it_louder_forever() {
    let (mut tv, start) = tv();
    tv.press(Key::Louder, start);
    // The controller confirms the key for a second and then says nothing more.
    for at in (200..=1000).step_by(200) {
        wait(&mut tv, start + ms(at));
        tv.hold(start + ms(at));
    }
    wait(&mut tv, start + ms(20_000));
    let repeats = (1000 + 700 - 400) / 90 + 1;
    assert_eq!(tv.value(&VOLUME), 21 + repeats);
}

#[test]
fn a_key_that_is_never_released_stops_by_itself() {
    let (mut tv, start) = tv();
    tv.press(Key::Down, start);
    tap(&mut tv, start, &[Key::Input]);
    tv.press(Key::Down, start);
    wait(&mut tv, start + LONGEST_HOLD + CHOICE_STAYS + ms(100));
    assert_eq!(tv.choice(), None);
}

#[test]
fn everything_leaves_the_screen_by_itself() {
    let (mut tv, now) = tv();
    tv.picture(picture(), now);
    tap(&mut tv, now, &[Key::Louder, Key::Sleep, Key::Input]);
    assert!(tv.shows_volume() && tv.choice().is_some() && tv.notice().is_some());
    assert!(!tv.shows_label(), "the choice already names the input");
    wait(&mut tv, now + ms(60_000));
    assert!(!tv.shows_volume() && !tv.shows_label() && tv.choice().is_none());
    tap(&mut tv, now + ms(60_000), &[Key::Menu]);
    assert!(tv.menu().is_some());
    wait(&mut tv, now + ms(120_000));
    assert!(tv.menu().is_none() && tv.notice().is_none());
}

#[test]
fn a_missing_picture_is_trouble_only_after_the_change() {
    let (mut tv, start) = tv();
    tv.picture(picture(), start + ms(2000));
    assert!(!tv.trouble());
    tap(&mut tv, start + ms(5000), &[Key::Socket(hdmi(2))]);
    tv.picture(None, start + ms(5100));
    tv.pass(start + ms(9900));
    assert!(!tv.trouble());
    tv.pass(start + ms(10_000));
    assert!(tv.trouble());
    assert!(tv.next().is_none_or(|next| next > start + ms(10_000)));
    tv.picture(picture(), start + ms(20_000));
    assert!(!tv.trouble());
}

/// Otherwise the screen would be empty until the TV says what is wrong.
#[test]
fn the_label_stays_until_the_picture_or_a_word_about_it_comes() {
    let (mut tv, start) = tv();
    let last = CHANGE_TAKES - ms(1);
    tv.pass(start + last);
    assert!(tv.shows_label() && !tv.trouble());
    tv.pass(start + CHANGE_TAKES);
    assert!(!tv.shows_label() && tv.trouble());

    let now = start + ms(20_000);
    tap(&mut tv, now, &[Key::Socket(hdmi(2))]);
    tv.pass(now + last);
    assert!(tv.shows_label() && !tv.trouble());
    tv.picture(picture(), now + last);
    tv.pass(now + last + LABEL_STAYS - ms(1));
    assert!(tv.shows_label());
    tv.pass(now + last + LABEL_STAYS);
    assert!(!tv.shows_label());

    // A device that only changes its resolution brings no label back at once, but the screen is
    // not empty for long.
    let now = start + ms(60_000);
    tv.picture(None, now);
    assert!(!tv.shows_label());
    tv.pass(now + ms(1000));
    assert!(tv.shows_label() && !tv.trouble());
}

#[test]
fn a_movie_from_the_net_has_its_own_name_and_a_label_only_for_another_light() {
    let (mut tv, now) = tv();
    let terms = &crate::settings::cast::GOOGLE_TERMS;
    tv.found(vec![terms]);
    tv.change(terms, 1, now);
    tap(&mut tv, now, &[Key::Socket(Input::CAST)]);
    tv.picture(picture(), now);
    tv.pass(now + LABEL_STAYS);
    assert_eq!(tv.about_input(false), "Chromecast \u{b7} 1080p 60");
    let now = now + LABEL_STAYS;
    let mut shows = |width, height, hdr| {
        let rate = 24;
        let movie = picture().map(|page| Signal {
            width,
            height,
            rate,
            hdr,
            ..page
        });
        tv.picture(movie, now);
        (tv.about_picture().unwrap(), tv.shows_label())
    };
    // The network gets faster, and then a film in Dolby Vision begins.
    assert_eq!(shows(1280, 536, None), ("720p 24".into(), false));
    assert_eq!(shows(3840, 1606, None), ("4K 24".into(), false));
    let light = Some(Hdr::DolbyVision);
    assert_eq!(
        shows(3840, 1606, light),
        ("4K 24 Dolby Vision".into(), true)
    );
}

/// The chips need about 6 seconds for the change from a device with 1080p to one with 4K, and
/// some signals need a new start.
#[test]
fn a_picture_that_can_still_come_is_no_trouble() {
    let (mut tv, start) = tv();
    tap(&mut tv, start, &[Key::Socket(hdmi(2))]);
    tv.coming(true, start + CHANGE_TAKES - ms(1));
    let late = start + 2 * CHANGE_TAKES;
    tv.pass(late);
    assert!(tv.shows_label() && !tv.trouble());
    // There is nothing to do until the worker knows more.
    assert!(tv.next().is_none_or(|next| next > late));
    // The TV cannot show it.
    tv.coming(false, late);
    tv.pass(late);
    assert!(!tv.shows_label() && tv.trouble());
    // The device tries it again, and the name of the input is there instead of the words.
    let again = start + ms(60_000);
    tv.coming(true, again);
    assert!(tv.shows_label() && !tv.trouble());
    tv.picture(picture(), again + ms(2500));
    tv.coming(false, again + ms(2500));
    tv.pass(again + ms(30_000));
    assert!(!tv.shows_label() && !tv.trouble());
    // Late news about the input before changes nothing.
    tap(&mut tv, again + ms(30_000), &[Key::Socket(hdmi(3))]);
    tv.coming(true, again + ms(30_001));
    tv.coming(false, again + ms(30_100));
    tv.pass(again + ms(30_000) + CHANGE_TAKES);
    assert!(tv.trouble());
}

/// Otherwise the TV would begin with the words about a missing picture.
#[test]
fn the_first_picture_has_its_whole_time_after_the_start_of_the_chips() {
    let (mut tv, start) = tv();
    let ready = start + CHANGE_TAKES + ms(600);
    tv.expect_picture(ready);
    tv.pass(ready + CHANGE_TAKES - ms(1));
    assert!(tv.shows_label() && !tv.trouble());
}

#[test]
fn an_empty_socket_is_trouble_until_a_device_comes() {
    let (mut tv, start) = tv();
    tv.plugged([false; 5], start);
    tv.pass(start + EMPTY_TAKES);
    assert!(tv.trouble());
    tv.plugged([true, false, false, false, false], start + ms(9000));
    assert!(tv.shows_label() && !tv.trouble());
    tv.pass(start + ms(9000) + CHANGE_TAKES);
    assert!(!tv.shows_label() && tv.trouble());
    // What happens on the other sockets does not matter.
    tv.plugged([true, true, false, false, false], start + ms(20_000));
    assert!(tv.trouble());
}

#[test]
fn power_works_whatever_is_open() {
    for open in [None, Some(Key::Input), Some(Key::Menu), Some(Key::Listen)] {
        let (mut tv, now) = tv();
        tap(&mut tv, now, open.as_slice());
        assert_eq!(tap(&mut tv, now, &[Key::Power]), [Order::Off]);
    }
}

#[test]
fn listening_ends_with_any_key_except_for_the_sound() {
    let (mut tv, now) = tv();
    assert_eq!(tap(&mut tv, now, &[Key::Listen]), [Order::Screen(false)]);
    let sound = [Key::Louder, Key::Mute, REAR_DOWN];
    assert_eq!(tap(&mut tv, now, &sound), [Order::Volume; 3]);
    let keys = [Key::Socket(hdmi(3)), Key::Socket(hdmi(3))];
    let orders = [Order::Screen(true), Order::Show(hdmi(3))];
    assert_eq!(tap(&mut tv, now, &keys), orders);
    // "On" does nothing else, so a phone can send it without knowing whether it is dark.
    let keys = [Key::Listen, Key::On, Key::On];
    let orders = [Order::Screen(false), Order::Screen(true)];
    assert_eq!(tap(&mut tv, now, &keys), orders);
}

#[test]
fn a_dark_screen_comes_back_with_another_input() {
    // A phone does this without a key.
    let (mut tv, now) = tv();
    tap(&mut tv, now, &[Key::Listen]);
    assert_eq!(
        tv.change(&CURRENT_INPUT, 0, now),
        None,
        "it is there already"
    );
    let order = tv.change(&CURRENT_INPUT, 2, now);
    assert_eq!(order, Some(Order::Wake(hdmi(3))));
    let order = tv.change(&CURRENT_INPUT, 0, now);
    assert_eq!(order, Some(Order::Show(hdmi(1))));
}

#[test]
fn the_tv_warns_before_it_turns_off_and_any_key_keeps_it_on() {
    let (mut tv, now) = tv();
    tv.picture(picture(), now);
    tv.change(&SLEEP_TIMER, 1, now);
    assert_eq!(wait(&mut tv, now + ms(29 * 60_000 - 1)), []);
    assert_eq!(tv.notice(), None);
    let late = now + ms(29 * 60_000);
    assert_eq!(wait(&mut tv, late), []);
    assert!(tv.notice().unwrap().contains("turns off"));
    // The key only keeps the TV on and does nothing else.
    assert_eq!(tap(&mut tv, late, &[Key::Socket(hdmi(2))]), []);
    assert_eq!(tv.notice(), Some("The TV stays on."));
    assert_eq!(tv.value(&SLEEP_TIMER), 0);
    assert_eq!(wait(&mut tv, late + ms(500 * 60_000)), []);
    tv.change(&SLEEP_TIMER, 5, late);
    let orders = wait(&mut tv, late + ms(180 * 60_000));
    assert_eq!(orders.first(), Some(&Order::Off));
}

#[test]
fn nothing_that_somebody_leaves_open_keeps_a_tv_without_a_picture_on() {
    let name = [
        &[Key::Menu, Key::Up, Key::Ok][..],
        &[Key::Up, Key::Ok, Key::Ok],
    ]
    .concat();
    for open in [&[Key::Menu][..], &[Key::Input], &[Key::Size], &name] {
        let (mut tv, now) = tv();
        tap(&mut tv, now, open);
        assert_eq!(tv.keyboard().is_some(), open == name);
        assert_eq!(wait(&mut tv, now + ms(10 * 60_000 - 1)), [], "{open:?}");
        assert!(tv.notice().is_some() && tv.menu().is_none() && tv.choice().is_none());
        assert_eq!(wait(&mut tv, now + ms(10 * 60_000)), [Order::Off]);
    }
}

#[test]
fn a_device_that_takes_the_screen_has_time_for_its_picture() {
    // Its call is no key, and the picture comes some seconds later.
    let (mut tv, now) = tv();
    let late = now + ms(10 * 60_000 - 1);
    assert_eq!(wait(&mut tv, late), []);
    tv.change(&CURRENT_INPUT, 2, late);
    assert_eq!(wait(&mut tv, late + ms(5000)), []);
    assert_eq!(tv.notice(), None);
}

#[test]
fn a_key_in_the_dark_does_not_cancel_the_sleep_timer() {
    let (mut tv, now) = tv();
    tv.picture(picture(), now);
    tv.change(&SLEEP_TIMER, 1, now);
    tap(&mut tv, now, &[Key::Listen]);
    let late = now + ms(29 * 60_000 + 1);
    wait(&mut tv, late);
    assert_eq!(tap(&mut tv, late, &[Key::Quieter]), [Order::Volume]);
    assert_eq!(tv.value(&SLEEP_TIMER), 1);
    // The light brings the warning, and only then a key is an answer to it.
    assert_eq!(tap(&mut tv, late, &[Key::Ok]), [Order::Screen(true)]);
    assert!(tv.notice().unwrap().contains("turns off"));
    let mut other = tv.clone();
    assert_eq!(tap(&mut tv, late, &[Key::Ok]), []);
    assert_eq!(tv.value(&SLEEP_TIMER), 0);
    assert_eq!(wait(&mut other, now + ms(30 * 60_000)), [Order::Off]);
}

#[test]
fn the_sleep_key_goes_through_all_times() {
    let (mut tv, now) = tv();
    tap(&mut tv, now, &[Key::Sleep, Key::Sleep]);
    assert_eq!(tv.notice(), Some("The TV turns off in 60 minutes."));
    tap(&mut tv, now, &[Key::Sleep; 4]);
    assert_eq!(tv.notice(), Some("The sleep timer is off."));
}

#[test]
fn each_input_has_its_own_look() {
    let (mut tv, now) = tv();
    tv.change(&PICTURE_MODE, 3, now);
    assert_eq!(tv.looks().usual, Look::VIVID);
    assert_eq!(tv.change(&BACKLIGHT, 12, now), Some(Order::Look));
    tap(&mut tv, now, &[Key::Socket(hdmi(4))]);
    assert_eq!(tv.looks().usual, Look::STANDARD);
    tap(&mut tv, now, &[Key::Socket(hdmi(1))]);
    assert_eq!(tv.looks().usual.backlight, 12);
}

#[test]
fn the_kind_of_the_picture_decides_which_values_a_person_changes() {
    let (mut tv, now) = tv();
    let hdr = picture().map(|signal| Signal {
        hdr: Some(Hdr::Hlg),
        ..signal
    });
    let light = |tv: &Tv| tv.value(&BACKLIGHT);
    tv.change(&PICTURE_MODE, 5, now);
    tv.picture(picture(), now);
    assert_eq!(light(&tv), 40);
    tv.picture(hdr, now);
    assert_eq!(light(&tv), 50);
    // Devices take their picture away for a moment, and then it is still about that one.
    tv.picture(None, now);
    assert_eq!(tv.change(&BACKLIGHT, 90, now), Some(Order::Look));
    let lights = [tv.looks().usual.backlight, tv.looks().hdr.backlight];
    assert_eq!(lights, [40, 90]);
    tv.picture(picture(), now);
    assert_eq!(light(&tv), 40);
    // Nobody knows yet what the next input will show.
    tv.picture(hdr, now);
    tap(&mut tv, now, &[Key::Socket(hdmi(2))]);
    assert!(!tv.settings().are_for_hdr());
}

#[test]
fn a_hidden_input_is_not_among_the_choices() {
    let settings = "hdmi2.hide_input = Hidden\nhdmi4.hide_input = Hidden\n";
    let now = Instant::now();
    let mut tv = Tv::new(Settings::read(settings), now);
    assert_eq!(tv.inputs(), [hdmi(1), hdmi(3), hdmi(5)]);
    let keys = [Key::Input, Key::Right, Key::Right, Key::Ok];
    assert_eq!(tap(&mut tv, now, &keys), [Order::Show(hdmi(5))]);
    // Its own key and a phone reach it, and then it is there until another one is chosen.
    tap(&mut tv, now, &[Key::Socket(hdmi(2))]);
    assert_eq!(tv.inputs(), [hdmi(1), hdmi(2), hdmi(3), hdmi(5)]);
    let keys = [Key::Input, Key::Input, Key::Input, Key::Ok];
    assert_eq!(tap(&mut tv, now, &keys), [Order::Show(hdmi(5))]);
    assert_eq!(tv.inputs(), [hdmi(1), hdmi(3), hdmi(5)]);
    // Nobody can go back to it, so there is only a choice.
    assert_eq!(tap(&mut tv, now, &[Key::Last]), []);
    assert_eq!(tv.choice().unwrap().focus, Card::Socket(hdmi(5)));
}

#[test]
fn everybody_changes_a_setting_the_same_way() {
    let (mut tv, now) = tv();
    let mut change = |setting, value| {
        let order = tv.change(setting, value, now);
        (order, tv.value(setting))
    };
    let show = Some(Order::Show(hdmi(4)));
    assert_eq!(change(&CURRENT_INPUT, 3), (show, 3));
    // There is no picture, so this is another try.
    assert_eq!(change(&CURRENT_INPUT, 3), (show, 3));
    assert_eq!(change(&VOLUME, 101), (Some(Order::Volume), 100));
    assert_eq!(change(&MUTE, 1), (Some(Order::Volume), 1));
    assert_eq!(change(&SLEEP_TIMER, 2), (None, 2));
    assert_eq!(change(&BACKLIGHT, -1), (Some(Order::Look), 0));
    assert_eq!(change(&VOLUME_CONTROL_DISPLAY, 0), (None, 0));
}

#[test]
fn the_volume_can_stay_off_the_screen() {
    let (mut tv, now) = tv();
    tap(&mut tv, now, &[Key::Louder]);
    assert!(tv.shows_volume());
    tv.change(&VOLUME_CONTROL_DISPLAY, 0, now);
    tap(&mut tv, now, &[Key::Louder]);
    assert_eq!((tv.shows_volume(), tv.volume()), (false, 22));
}

#[test]
fn with_quick_start_the_tv_only_looks_switched_off() {
    let now = Instant::now();
    let mut tv = Tv::new(Settings::read("power_mode = Quick Start\n"), now);
    tv.picture(picture(), now);
    tv.plugged([true, false, true, false, false], now);
    for key in [Key::Louder, Key::Mute, Key::Sleep, Key::Menu] {
        tv.press(key, now);
    }
    assert_eq!(tv.press(Key::Power, now), Some(Order::Sleep));
    assert!(tv.is_asleep() && tv.menu().is_none() && tv.notice().is_none());
    // Nothing happens by itself, and only few keys wake it.
    assert_eq!((tv.next(), tv.pass(now + ms(86_400_000))), (None, None));
    for key in [Key::Off, Key::Ok, Key::Menu, Key::Input, Key::Louder] {
        assert_eq!(tv.press(key, now), None, "{key:?}");
    }
    let later = now + ms(3_600_000);
    assert_eq!(tv.press(Key::Power, later), Some(Order::Wake(hdmi(1))));
    // It has forgotten what an evening forgets, and nothing else.
    assert!(!tv.is_asleep() && !tv.muted() && tv.volume() == 21);
    assert_eq!(tv.value(&SLEEP_TIMER), 0);
    assert_eq!((tv.signal(), tv.trouble()), (None, false));
    assert_eq!(tv.connected(hdmi(1)), Some(true));
    assert!(tv.next().is_some());

    tv.press(Key::Off, later);
    assert_eq!(tv.press(Key::On, later), Some(Order::Wake(hdmi(1))));
    assert_eq!(tv.press(Key::On, later), None);
    tv.press(Key::Off, later);
    let wake = tv.press(Key::Socket(hdmi(3)), later);
    assert_eq!((wake, tv.input()), (Some(Order::Wake(hdmi(3))), hdmi(3)));
}

#[test]
fn the_timers_also_only_put_it_to_sleep() {
    let now = Instant::now();
    let mut tv = Tv::new(Settings::read("power_mode = Quick Start\n"), now);
    let mut order = None;
    while let Some(next) = tv.next().filter(|_| order.is_none()) {
        order = tv.pass(next);
    }
    assert_eq!(order, Some(Order::Sleep));
}

#[test]
fn the_light_on_the_front_belongs_to_the_controller_while_the_tv_is_off() {
    let now = Instant::now();
    let settings = || Settings::read("power_mode = Quick Start\npower_indicator = On\n");
    let mut tv = Tv::asleep(settings(), now);
    assert_eq!((tv.is_asleep(), tv.light()), (true, None));
    assert_eq!(tv.press(Key::Power, now), Some(Order::Wake(hdmi(1))));
    assert_eq!(tv.light(), Some(true));
    assert_eq!(Tv::new(Settings::default(), now).light(), Some(false));
}
