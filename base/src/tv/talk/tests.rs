// SPDX-License-Identifier: GPL-2.0-or-later
//! Checks of what other programs can do, all through the lines that they send.
use super::*;
use crate::clock::Local;
use crate::format::{Format, Heard};
use crate::look::Look;
use crate::settings::Settings;
use crate::signal::Signal;
use serde_json::{Value as Json, json};
use std::time::Duration;

fn hdmi(number: u8) -> Input {
    Input::hdmi(number).unwrap()
}

/// A TV with a picture on HDMI-1, and a program that speaks with it.
struct Program {
    tv: Tv,
    now: Instant,
    /// Everything that the main program had to do.
    orders: Vec<Order>,
}

impl Program {
    fn new(settings: &str) -> Self {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::read(settings), now);
        tv.picture(
            Some(Signal {
                width: 1920,
                height: 1080,
                interlaced: false,
                rate: 60,
                hdr: None,
            }),
            now,
        );
        Self {
            tv,
            now,
            orders: Vec::new(),
        }
    }

    /// Send an order. The answer is what came before its end, or why it has failed.
    fn ask(&mut self, order: Json) -> Result<Option<Json>, String> {
        let (mut answer, done) = self.tv.answer(&order.to_string(), self.now);
        self.orders.extend(done);
        let end: Json = serde_json::from_str(&answer.pop().unwrap()).unwrap();
        assert!(answer.len() < 2);
        if end.get("done").is_some() {
            assert_eq!(end["done"], order["order"]);
            return Ok(answer
                .pop()
                .map(|line| serde_json::from_str(&line).unwrap()));
        }
        assert_eq!(end["failed"], *order.get("order").unwrap_or(&json!("")));
        assert!(answer.is_empty());
        Err(end["why"].as_str().unwrap().into())
    }

    fn done(&mut self, order: Json) {
        assert_eq!(self.ask(order.clone()), Ok(None), "{order}");
    }

    fn set(&mut self, path: &str, value: impl Into<Json>) {
        self.done(json!({"order": "set", "path": path, "value": value.into()}));
    }

    fn state(&mut self) -> Json {
        let state = self.ask(json!({"order": "state"})).unwrap();
        state.unwrap()["state"].take()
    }

    /// The entry of a setting in the state.
    fn entry(&mut self, path: &str) -> Json {
        let state = self.state();
        let mut settings = state["settings"].as_array().unwrap().iter();
        let entry = settings.find(|entry| entry["path"] == path);
        entry.unwrap_or_else(|| panic!("no {path}")).clone()
    }

    fn value(&mut self, path: &str) -> Json {
        self.entry(path)["value"].take()
    }
}

#[test]
fn the_state_tells_which_sound_arrives_and_which_leaves() {
    let mut program = Program::new("");
    for (format, handed_on, leaves) in [
        (Format::Stereo, false, "Stereo"),
        (Format::DolbyDigital, false, "Stereo"),
        (Format::DolbyDigital, true, "Dolby Digital"),
    ] {
        program.tv.hears(Some(Heard { format, handed_on }));
        let expected = json!({"format": format.title(), "leaves": leaves});
        assert_eq!(program.state()["sound"], expected);
    }
    // What comes from another input is not known yet.
    let next = json!({"order": "set", "path": "devices/current_input", "value": "HDMI-2"});
    program.ask(next).unwrap();
    assert_eq!(program.state()["sound"], Json::Null);
}

#[test]
fn the_state_has_every_setting_once() {
    let mut program = Program::new("");
    program.tv.found(vec![&crate::settings::cast::GOOGLE_TERMS]);
    program
        .tv
        .plugged([true, false, true, false, false], program.now);
    let state = program.state();
    assert_eq!(
        (&state["name"], &state["screen"]),
        (&json!("Lumo TV"), &json!(true))
    );
    let mut picture = json!({"width": 1920, "height": 1080, "interlaced": false, "rate": 60});
    picture["hdr"] = Json::Null;
    assert_eq!(state["picture"], picture);
    assert_eq!(state["sound"], Json::Null);
    assert_eq!(
        state["inputs"][2],
        json!({"id": "hdmi3", "connected": true})
    );
    assert_eq!(
        state["inputs"][5],
        json!({"id": "chromecast", "connected": true})
    );
    let settings = state["settings"].as_array().unwrap();
    let mut paths: Vec<_> = settings
        .iter()
        .map(|e| e["path"].as_str().unwrap())
        .collect();
    for setting in all() {
        let inputs = Input::ALL
            .into_iter()
            .filter(|input| setting.is_for(*input));
        let inputs = if setting.path.contains('*') {
            inputs.count()
        } else {
            1
        };
        let own = Input::ALL.map(|input| path_for(setting.path, input));
        let found = paths
            .iter()
            .filter(|path| own.iter().any(|own| own == *path));
        // Without a star the path is the same for each input.
        assert_eq!(found.count(), inputs, "{setting:?}");
    }
    let count = paths.len();
    paths.sort_unstable();
    paths.dedup();
    assert_eq!(paths.len(), count);
    assert!(!paths.iter().any(|path| path.contains('*')));
}

#[test]
fn every_value_of_the_state_can_be_set() {
    let mut program = Program::new("hdmi1.Standard.backlight = 71\nhdmi2.name_input = Player\n");
    let before = program.state();
    for entry in before["settings"].as_array().unwrap() {
        program.set(entry["path"].as_str().unwrap(), entry["value"].clone());
    }
    assert_eq!(program.state(), before);
}

#[test]
fn the_state_has_the_time_only_if_the_tv_knows_it() {
    let mut program = Program::new("");
    let time = Some(Duration::from_secs(1_798_125_931));
    let zone = "system/local_time_settings/timezone";
    program.set(zone, "Eastern Time");
    assert_eq!(program.state()["time"], Json::Null);
    program.tv.tell_time(time, program.now);
    let there = "Thu, 24 Dec 2026 10:25:31 -0500";
    assert_eq!(program.state()["time"], there);
    program.set(zone, "Not Set");
    assert_eq!(program.state()["time"], Json::Null);
}

#[test]
fn the_network_can_set_the_clock_unless_a_person_does() {
    let mut program = Program::new("power_mode = Quick Start\n");
    let time = |ms: Json| json!({"order": "time", "ms": ms});
    let ms = 1_798_125_931_250_u64;
    let clock = Order::Clock(Duration::from_millis(ms));
    program.done(json!({"order": "time"}));
    assert_eq!(program.orders, []);
    program.done(time(ms.into()));
    // It also counts while the TV looks switched off.
    program.tv.press(Key::Power, program.now);
    program.done(time(ms.into()));
    assert_eq!(program.orders, [clock, clock]);
    // The beginning, a time before it, one after 2038, and one that is none.
    for wrong in [
        json!(0),
        json!(-ms.cast_signed()),
        json!(2 * ms),
        json!("now"),
    ] {
        assert_eq!(program.ask(time(wrong)), Err(NO_VALUE.into()));
    }
    program.set("system/local_time_settings/automatic_time", "Disabled");
    for order in [json!({"order": "time"}), time(ms.into())] {
        let why = "a person sets the clock";
        assert_eq!(program.ask(order), Err(why.into()));
    }
    assert_eq!(program.orders, [clock, clock]);
}

#[test]
fn the_tv_says_when_it_wants_the_time_of_the_network() {
    let mut program = Program::new("timezone = Pacific Time\n");
    let question = || json!({"order": "time"});
    let time = json!({"order": "time", "ms": 1_798_125_931_250_u64});
    let right = Err("the clock is right".into());
    // It still wants the time if whoever asked did not find it out.
    program.done(question());
    program.done(question());
    program.done(time.clone());
    assert_eq!(program.ask(question()), right);
    program.now += Duration::from_secs(6 * 3600 - 1);
    assert_eq!(program.ask(question()), right);
    program.now += Duration::from_secs(1);
    program.done(question());
    program.done(time);
    // A person sets a wrong time and gives the clock back to the network at once.
    let automatic = "system/local_time_settings/automatic_time";
    program.set(automatic, "Disabled");
    program.set(automatic, "Enabled");
    assert_eq!(program.ask(question()), right);
    program.set(automatic, "Disabled");
    assert!(program.tv.set_clock(&Local::at(1_798_000_000)).is_some());
    program.set(automatic, "Enabled");
    program.done(question());
}

#[test]
fn a_change_is_in_the_next_state() {
    let mut program = Program::new("");
    for (path, value, order) in [
        ("audio/volume", json!(33), Some(Order::Volume)),
        ("audio/mute", json!("On"), Some(Order::Volume)),
        (
            "picture/auto_brightness_control",
            json!("Off"),
            Some(Order::Look),
        ),
        ("picture/tint", json!(-7), Some(Order::Look)),
        (
            "picture/more_picture/gamma",
            json!("2.4"),
            Some(Order::Look),
        ),
        ("timers/sleep_timer", json!("60 minutes"), None),
        ("devices/hdmi4/hide_input", json!("Hidden"), None),
        // Only the input in use has its picture on the screen.
        (
            "devices/hdmi1/picture_size/horizontal",
            json!(-3),
            Some(Order::Look),
        ),
        ("devices/hdmi4/picture_size/horizontal", json!(9), None),
        ("system/aspect_ratio", json!("Zoom"), Some(Order::Look)),
        ("devices/hdmi4/name_input", json!("Console"), None),
        ("system/cast_name", json!("Living Room"), None),
    ] {
        program.orders.clear();
        program.set(path, value.clone());
        assert_eq!(program.value(path), value, "{path}");
        assert_eq!(program.orders, Vec::from_iter(order), "{path}");
    }
    assert_eq!(program.value("picture/picture_mode"), "Standard*");
    assert_eq!(program.state()["name"], "Living Room");
    assert_eq!(program.tv.inputs().len(), 4);
}

#[test]
fn a_program_can_choose_the_input() {
    let mut program = Program::new("hdmi3.Vivid.backlight = 40\nhdmi3.picture_mode = Vivid\n");
    program.set("devices/current_input", "HDMI-3");
    assert_eq!(program.orders, [Order::Show(hdmi(3))]);
    assert_eq!(program.value("picture/backlight"), 40);
    assert_eq!(program.state()["picture"], Json::Null);
    program.done(json!({"order": "press", "key": "hdmi5"}));
    assert_eq!(program.value("devices/current_input"), "HDMI-5");
}

#[test]
fn a_picture_mode_goes_by_its_name_with_and_without_the_star() {
    let mut program = Program::new("");
    program.set("picture/picture_mode", "Computer");
    program.set("picture/contrast", 40);
    let entry = program.entry("picture/picture_mode");
    assert_eq!(entry["value"], "Computer*");
    let choices = [
        "Standard",
        "Calibrated",
        "Calibrated Dark",
        "Vivid",
        "Game",
        "Computer*",
    ];
    assert_eq!(entry["choices"], json!(choices));
    program.set("picture/picture_mode", "Game*");
    program.set("picture/picture_mode", "Computer");
    assert_eq!(program.value("picture/contrast"), 40);

    program.done(json!({"order": "do", "path": SAVE_MODE, "value": "Work"}));
    assert_eq!(program.value("picture/picture_mode"), "Work");
    for (name, why) in [("work", "name is taken"), (" ", "no name")] {
        let order = json!({"order": "do", "path": SAVE_MODE, "value": name});
        assert_eq!(program.ask(order), Err(why.into()));
    }
    // The old one still has its own values, until somebody takes them away.
    program.set("picture/picture_mode", "Computer");
    program.done(json!({"order": "do", "path": RESET_MODE}));
    assert_eq!(program.value("picture/picture_mode"), "Computer");
    program.set("picture/picture_mode", "Work");
    assert_eq!(program.value("picture/contrast"), 40);
    program.done(json!({"order": "do", "path": DELETE_MODE}));
    let entry = program.entry("picture/picture_mode");
    assert_eq!(
        (&entry["value"], entry["choices"].as_array().unwrap().len()),
        (&json!("Computer"), 6)
    );
    assert!(program.orders.iter().all(|order| *order == Order::Look));
}

#[test]
fn a_program_can_tune_the_colors_and_reset_them() {
    const RED: &str = "picture/color_calibration/color_tuner/color_tuner_table/hue/red";
    let mut program = Program::new("");
    program.set(RED, -50);
    let table = "picture/color_calibration/color_tuner";
    program.set(&format!("{table}/color_tuner_table/header/blue"), "Off");
    program.set(&format!("{table}/11_point_balance/100_ire/green"), 50);
    let tuner = program.tv.looks().usual.tuner;
    assert_eq!((tuner.hue[0], tuner.points[10][1]), (-50, 50));
    assert_eq!(tuner.shown, [true, true, false]);
    assert_eq!(program.value(RED), json!(-50));
    assert_eq!(program.value("picture/picture_mode"), json!("Standard*"));
    let reset = "picture/color_calibration/reset_color_tuner";
    program.done(json!({"order": "do", "path": reset}));
    assert_eq!(program.orders, [Order::Look; 4]);
    assert_eq!(program.tv.looks().usual, Look::STANDARD);
}

#[test]
fn a_setting_without_effect_says_why() {
    let mut program = Program::new("");
    let path = "picture/more_picture/reduce_judder";
    assert_eq!(program.entry(path).get("obstacle"), None);
    program.set("picture/more_picture/game_low_latency", "On");
    assert!(program.entry(path)["obstacle"].is_string());
    // A new value is kept all the same and works as soon as nothing is in its way.
    program.set(path, 3);
    assert_eq!(program.value(path), 3);
}

#[test]
fn keys_do_what_they_do_on_the_remote_control() {
    let mut program = Program::new("");
    for key in ["menu", "down", "ok"] {
        program.done(json!({"order": "press", "key": key}));
    }
    assert!(program.tv.menu().is_some());
    program.done(json!({"order": "press", "key": "exit"}));
    assert!(program.tv.menu().is_none());

    let hold = json!({"order": "hold", "key": "louder"});
    program.done(hold.clone());
    for _ in 0..20 {
        program.now += Duration::from_millis(100);
        program.done(hold.clone());
        program.tv.pass(program.now);
    }
    let volume = program.tv.volume();
    assert!((30..=40).contains(&volume), "{volume}");
    program.done(json!({"order": "release"}));
    program.tv.pass(program.now + Duration::from_secs(1));
    assert_eq!(program.tv.volume(), volume);

    program.orders.clear();
    program.done(json!({"order": "press", "key": "on"}));
    assert_eq!(program.orders, []);
    program.done(json!({"order": "press", "key": "off"}));
    assert_eq!(program.orders, [Order::Off]);
}

#[test]
fn the_screen_goes_off_and_any_key_turns_it_on() {
    let mut program = Program::new("");
    for _ in 0..2 {
        program.done(json!({"order": "do", "path": SCREEN_OFF}));
        assert_eq!(program.state()["screen"], false);
    }
    program.done(json!({"order": "press", "key": "on"}));
    assert_eq!(program.state()["screen"], true);
    assert_eq!(program.orders, [Order::Screen(false), Order::Screen(true)]);
}

#[test]
fn a_program_can_wake_the_tv_and_prepare_it_before() {
    let mut program = Program::new("power_mode = Quick Start\n");
    program.done(json!({"order": "press", "key": "off"}));
    let state = program.state();
    assert_eq!(
        (&state["on"], &state["picture"]),
        (&json!(false), &Json::Null)
    );
    // It counts later.
    program.set("devices/current_input", "HDMI-2");
    program.set("audio/volume", 12);
    program.set("picture/backlight", 30);
    for order in [
        json!({"order": "say", "text": "x"}),
        json!({"order": "pin", "pin": "12"}),
    ] {
        assert_eq!(program.ask(order), Err("the TV is off".into()));
    }
    assert_eq!(program.orders, [Order::Sleep]);
    program.done(json!({"order": "press", "key": "on"}));
    assert_eq!(program.state()["on"], true);
    assert_eq!(program.orders[1..], [Order::Wake(hdmi(2))]);
    assert_eq!(
        (program.tv.volume(), program.tv.looks().usual.backlight),
        (12, 30)
    );
}

#[test]
fn the_tv_can_be_as_new_even_while_it_is_off() {
    let mut program = Program::new("power_mode = Quick Start\n");
    let reset = json!({"order": "do", "path": RESET_TV});
    program.done(reset.clone());
    program.done(json!({"order": "press", "key": "off"}));
    program.done(reset);
    assert_eq!(program.orders, [Order::Reset, Order::Sleep, Order::Reset]);
}

#[test]
fn a_tv_without_a_picture_stays_on_while_somebody_uses_a_phone() {
    let stays = |order: &Json| {
        let minutes = |minutes: u64| Duration::from_secs(60 * minutes);
        let mut program = Program::new("");
        let start = program.now;
        program.tv.picture(None, start);
        program.tv.pass(start + minutes(9));
        assert!(program.tv.notice().unwrap().contains("turns off"));
        program.now = start + minutes(9);
        let _ = program.ask(order.clone());
        program.tv.pass(start + minutes(10)).is_none()
    };
    for order in [
        json!({"order": "set", "path": "audio/balance", "value": 3}),
        json!({"order": "set", "path": "system/cast_name", "value": "Den"}),
        json!({"order": "do", "path": RESET_MODE}),
        json!({"order": "pin", "pin": "1234"}),
    ] {
        assert!(stays(&order), "{order}");
    }
    // A phone asks for the state even if nobody looks at it.
    for order in [
        json!({"order": "state"}),
        json!({"order": "say", "text": "Hello"}),
        json!({"order": "set", "path": "audio/balance", "value": 99}),
    ] {
        assert!(!stays(&order), "{order}");
    }
}

#[test]
fn a_restart_does_not_switch_the_tv_on() {
    let mut program = Program::new("power_mode = Quick Start\n");
    let restart = json!({"order": "do", "path": RESTART_TV});
    program.done(restart.clone());
    program.done(json!({"order": "press", "key": "off"}));
    assert_eq!(program.ask(restart), Err("the TV is off".into()));
    assert_eq!(program.orders, [Order::Restart, Order::Sleep]);
}

#[test]
fn a_socket_starts_again_only_when_its_card_changes() {
    let mut program = Program::new("hdmi5.hdmi_color = On\n");
    assert_eq!(
        program.tv.promise().full_color,
        [false, false, false, false, true]
    );
    // Also for an input that is not on the screen.
    for (path, value) in [
        ("devices/hdmi1/hdmi_color", "On"),
        ("devices/hdmi1/hdmi_color", "On"),
        ("devices/hdmi5/hdmi_color", "Off"),
    ] {
        program.set(path, value);
    }
    assert_eq!(program.orders, [Order::Cards, Order::Cards]);
    assert_eq!(
        program.tv.promise().full_color,
        [true, false, false, false, false]
    );
    let other = json!({"order": "set", "path": "devices/hdmi2/hdmi_color", "value": "On"});
    assert_eq!(program.ask(other), Err("no such setting".into()));
}

#[test]
fn a_pin_stays_until_somebody_takes_it_away() {
    let mut program = Program::new("");
    let show = json!({"order": "pin", "pin": "1234"});
    for wrong in ["", "12a4", "123456789", "-123"] {
        let order = json!({"order": "pin", "pin": wrong});
        assert_eq!(program.ask(order), Err(NO_VALUE.into()));
    }
    program.done(show.clone());
    assert_eq!(program.tv.pin(), Some("1234"));
    program.done(json!({"order": "press", "key": "louder"}));
    assert_eq!(program.tv.pin(), Some("1234"));
    program.done(json!({"order": "pin"}));
    assert_eq!(program.tv.pin(), None);
    program.done(show.clone());
    program.done(json!({"order": "press", "key": "back"}));
    assert_eq!(program.tv.pin(), None);
    // The other program has ended without a word.
    program.done(show);
    program.tv.pass(program.now + PIN_STAYS);
    assert_eq!(program.tv.pin(), None);
}

#[test]
fn a_sentence_has_no_other_effect() {
    let mut program = Program::new("");
    let text = format!("Hello\n\u{7}{}", "x".repeat(200));
    program.done(json!({"order": "say", "text": text}));
    let notice = program.tv.notice().unwrap();
    assert!(notice.starts_with("Hellox") && notice.len() == LONGEST_TEXT);
}

#[test]
fn wrong_orders_change_nothing() {
    let mut program = Program::new("");
    let before = program.state();
    for (order, why) in [
        (json!({}), NO_ORDER),
        (json!({"order": "dance"}), NO_ORDER),
        (json!({"order": "set"}), NO_SETTING),
        (json!({"order": "set", "path": "picture"}), NO_VALUE),
        (
            json!({"order": "set", "path": "picture", "value": 1}),
            NO_SETTING,
        ),
        (
            json!({"order": "set", "path": "devices/*/hide_input", "value": "Hidden"}),
            NO_SETTING,
        ),
        (
            json!({"order": "set", "path": "devices/hdmi6/hide_input", "value": "Hidden"}),
            NO_SETTING,
        ),
        (
            json!({"order": "set", "path": "picture/backlight"}),
            NO_VALUE,
        ),
        (
            json!({"order": "set", "path": "picture/backlight", "value": "71"}),
            NO_VALUE,
        ),
        (
            json!({"order": "set", "path": "picture/backlight", "value": 101}),
            NO_VALUE,
        ),
        (
            json!({"order": "set", "path": "picture/backlight", "value": 65_607}),
            NO_VALUE,
        ),
        (
            json!({"order": "set", "path": "picture/tint", "value": -51}),
            NO_VALUE,
        ),
        (
            json!({"order": "set", "path": "audio/mute", "value": 1}),
            NO_VALUE,
        ),
        (
            json!({"order": "set", "path": "audio/mute", "value": "on"}),
            NO_VALUE,
        ),
        (
            json!({"order": "set", "path": "picture/picture_mode", "value": "Movie"}),
            NO_VALUE,
        ),
        (
            json!({"order": "set", "path": "system/cast_name", "value": 7}),
            NO_VALUE,
        ),
        (
            json!({"order": "do", "path": "reset_picture_mode"}),
            NO_SETTING,
        ),
        (json!({"order": "press", "key": "any"}), "no such key"),
        (json!({"order": "hold"}), "no such key"),
        (
            json!({"order": "type", "text": "x"}),
            "nothing asks for text",
        ),
    ] {
        assert_eq!(program.ask(order.clone()), Err(why.into()), "{order}");
    }
    let (answer, order) = program.tv.answer("{\"order\":", program.now);
    assert_eq!((answer.len(), order), (1, None));
    assert!(program.orders.is_empty());
    assert_eq!(program.state(), before);
}
