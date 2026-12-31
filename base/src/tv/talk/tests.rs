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
fn only_orders_that_change_nothing_leave_the_screen_alone() {
    let asks = |order: &str| only_asks(&json!({"order": order}).to_string());
    for order in [
        "state",
        "settings",
        "screen",
        "web",
        "graphics",
        "focus",
        "quick-connect",
        "volume-target",
        "pointer",
        "keyboard",
        "pointer-counts",
        "owner-trial-v1",
        "input",
    ] {
        assert!(asks(order), "{order}");
        let mut program = Program::new("");
        program.ask(json!({"order": order})).unwrap();
        assert!(program.orders.is_empty());
    }
    for order in [
        "set", "do", "press", "hold", "release", "type", "pin", "say", "time", "", "other",
    ] {
        assert!(!asks(order), "{order}");
    }
    assert!(!only_asks("{\"order\":") && !only_asks(""));
}

#[test]
fn owner_trial_counts_only_visible_time_across_blank_sleep_and_wake() {
    let line = r#"{"order":"owner-trial-v1"}"#;
    let check = |p: &mut Program, visible: bool, ms: u64| {
        let (reply, effect) = p.tv.answer(line, p.now);
        assert!(effect.is_none());
        assert_eq!(
            reply,
            [
                format!(
                    r#"{{"visible":{visible},"picture_ms":{ms},"faults":0,"base":{}}}"#,
                    std::process::id()
                ),
                r#"{"done":"owner-trial-v1"}"#.to_owned()
            ]
        );
    };
    let mut p = Program::new("power_mode = Quick Start\n");
    p.tv = Tv::asleep(Settings::read("power_mode = Quick Start\n"), p.now);
    p.now += Duration::from_secs(86_400);
    check(&mut p, false, 0);
    p.done(json!({"order":"press","key":"on"}));
    p.now += Duration::from_micros(123_800);
    check(&mut p, true, 123);
    p.done(json!({"order":"do","path":SCREEN_OFF}));
    p.now += Duration::from_secs(90);
    check(&mut p, false, 123);
    p.done(json!({"order":"press","key":"listen"}));
    p.now += Duration::from_micros(200);
    check(&mut p, true, 124);
    p.done(json!({"order":"press","key":"off"}));
    p.now += Duration::from_secs(86_400);
    check(&mut p, false, 124);
    p.done(json!({"order":"press","key":"on"}));
    p.now += Duration::from_secs(15);
    check(&mut p, true, 15_124);
    let invalid = json!({"order":"owner-trial-v1","restart":"awake"});
    assert!(!only_asks(&invalid.to_string()));
    assert!(p.ask(invalid).is_err());
    check(&mut p, true, 15_124);
}

#[test]
fn owner_trial_queries_never_prevent_or_end_standby() {
    let mut p = Program::new("power_mode = Quick Start\n");
    p.tv.picture(None, p.now);
    let start = p.now;
    for seconds in (0..=720).step_by(5) {
        p.now = start + Duration::from_secs(seconds);
        p.tv.pass(p.now);
        let reply = p.ask(json!({"order":"owner-trial-v1"})).unwrap().unwrap();
        assert_eq!(reply["visible"], seconds < 600);
        assert_eq!(reply["picture_ms"], seconds.min(600) * 1000);
        assert_eq!(p.tv.is_asleep(), seconds >= 600);
    }
    assert!(p.orders.is_empty());
}

#[test]
fn pointer_read_is_quiet_and_bad_batches_have_no_effect() {
    let mut p = Program::new("");
    let get = json!({"order":"pointer"});
    assert_eq!(p.ask(get.clone()), Ok(Some(json!({"pointer":false}))));
    p.done(json!({"order":"press","key":"menu"}));
    assert_eq!(p.ask(get), Ok(Some(json!({"pointer":true}))));
    for bad in [
        json!({"order":"pointer","batch":42}),
        json!({"order":"pointer","batch":"1 1 M 20 1 D 3"}),
        json!({"order":"pointer","batch":"1 1","other":true}),
    ] {
        assert!(!only_asks(&bad.to_string()));
        assert!(p.ask(bad).is_err());
    }
    let put = json!({"order":"pointer","batch":"1 1 M 20 1"});
    assert!(!only_asks(&put.to_string()));
    for _ in 0..2 {
        assert_eq!(p.ask(put.clone()), Ok(Some(json!({"pointer":true}))));
        p.now += Duration::from_millis(80);
        p.tv.pass(p.now);
    }
    assert_eq!(
        p.ask(json!({"order":"pointer-counts"})),
        Ok(Some(
            json!({"pointer-counts":{"moves":1,"travel":21,"frames":0,"gap_us":0,"held":false,"timeouts":0,"release_ms":0,"median_us":0,"p95_us":0}})
        ))
    );
}

#[test]
fn a_keyboard_without_a_desktop_is_not_there_and_no_refusal_repeats_a_text() {
    let mut p = Program::new("");
    let get = json!({"order":"keyboard"});
    assert_eq!(p.ask(get), Ok(Some(json!({"keyboard":false}))));
    for bad in [
        json!({"order":"keyboard","batch":"1 1 S 6 secret"}),
        json!({"order":"keyboard","batch":"1 1 S 5 secret"}),
        json!({"order":"keyboard","batch":7}),
        json!({"order":"keyboard","batch":"1 1 S 6 secret","other":true}),
    ] {
        assert!(!only_asks(&bad.to_string()));
        let (lines, order) = p.tv.answer(&bad.to_string(), p.now);
        assert!(order.is_none() && lines.len() == 1);
        assert!(lines[0].contains("failed") && !lines[0].contains("secret"));
    }
}

#[test]
fn pointer_polls_neither_keep_the_tv_awake_nor_turn_it_on() {
    for seconds in [2, 3] {
        let mut p = Program::new("power_mode = Quick Start\n");
        p.tv.picture(None, p.now);
        let start = p.now;
        for elapsed in (0..=720).step_by(seconds) {
            p.now = start + Duration::from_secs(elapsed);
            p.tv.pass(p.now);
            assert_eq!(
                p.ask(json!({"order":"pointer"})),
                Ok(Some(json!({"pointer":false})))
            );
            assert_eq!(p.tv.is_asleep(), elapsed >= 600);
        }
        assert!(p.orders.is_empty());
    }
}

#[test]
fn volume_target_distinguishes_screen_off_from_standby_and_a_key_that_cancels_sleep() {
    let mut program = Program::new("");
    let check = |p: &mut Program, target: &str| {
        let reply = p.ask(json!({"order":"volume-target"})).unwrap();
        assert_eq!(reply, Some(json!({"volume-target":target})));
    };
    program.set("timers/sleep_timer", "30 minutes");
    program.now += Duration::from_secs(29 * 60);
    program.tv.pass(program.now);
    check(&mut program, "NONE");
    program.done(json!({"order":"press","key":"louder"}));
    assert_eq!(program.tv.volume(), 20);
    check(&mut program, "TV");
    program.done(json!({"order":"press","key":"listen"}));
    check(&mut program, "TV");
    program.done(json!({"order":"press","key":"off"}));
    check(&mut program, "NONE");
}

#[test]
fn the_state_tells_which_sound_arrives_and_which_leaves() {
    let mut program = Program::new("");
    for (format, leaves) in [
        (Format::Stereo, Format::Stereo),
        (Format::DolbyDigital, Format::Stereo),
        (Format::DolbyDigital, Format::DolbyDigital),
        (Format::DolbyDigitalPlus, Format::DolbyDigital),
    ] {
        program.tv.hears(Some(Heard { format, leaves }));
        let expected = json!({"format": format.title(), "leaves": leaves.title()});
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
    program
        .tv
        .found(vec![&HUB, &PLAYER, &crate::settings::cast::GOOGLE_TERMS]);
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
fn every_value_of_the_state_can_be_set_except_panel_only_switches() {
    let mut program = Program::new("hdmi1.Standard.backlight = 71\nhdmi2.name_input = Player\n");
    let before = program.state();
    for entry in before["settings"].as_array().unwrap() {
        let path = entry["path"].as_str().unwrap();
        let is_for_the_panel = matches!(
            path,
            "lumo/bluetooth"
                | "lumo/control_without_wifi"
                | "lumo/desktop_internet"
                | "lumo/desktop_home_network"
        );
        if is_for_the_panel {
            assert_eq!(
                program.ask(json!({"order":"set","path":path,"value":entry["value"]})),
                Err(NO_SETTING.into())
            );
        } else {
            program.set(path, entry["value"].clone());
        }
    }
    assert_eq!(program.state(), before);
}

#[test]
fn the_state_has_the_time_only_if_the_tv_knows_it() {
    let mut program = Program::new("");
    // The Cast receiver takes this from the same answer, and nobody has set up a processor here.
    assert_eq!(program.state()["dolby_vision"], false);
    let time = Some(Duration::from_secs(1_798_125_931));
    let zone = "system/local_time_settings/timezone";
    program.set(zone, "Eastern Time");
    assert_eq!(program.state()["time"], Json::Null);
    program.tv.tell_time(time, program.now);
    let there = "Thu, 24 Dec 2026 10:25:31 -0500";
    assert_eq!(program.state()["time"], there);
    // Nobody has to tell it again before each question.
    program.now += Duration::from_secs(5);
    let later = "Thu, 24 Dec 2026 10:25:36 -0500";
    assert_eq!(program.state()["time"], later);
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
fn local_focus_never_includes_editable_text_or_a_pairing_number() {
    let mut tv = Program::new("hdmi1.name_input = Personal\n");
    let read = |p: &mut Program| {
        let mut reply = p.ask(json!({"order":"focus"})).unwrap().unwrap();
        assert_eq!(reply.as_object().unwrap().len(), 1);
        reply["focus"].take()
    };
    let press = |p: &mut Program, key| p.done(json!({"order":"press","key":key}));
    assert_eq!(
        read(&mut tv),
        json!({
            "page":"none","row":null,"opens":null,"volume":false,"notice":false
        })
    );
    for (n, key) in ["menu", "down", "down"].into_iter().enumerate() {
        press(&mut tv, key);
        let report = read(&mut tv);
        assert_eq!(report["page"], "settings");
        assert_eq!(report["row"], n);
        assert_eq!(
            report["opens"],
            if n == 2 { json!("picture") } else { Json::Null }
        );
    }
    press(&mut tv, "ok");
    assert_eq!(read(&mut tv)["page"], "picture");
    press(&mut tv, "exit");
    press(&mut tv, "input");
    assert_eq!(read(&mut tv)["page"], "chooser");
    press(&mut tv, "exit");
    tv.done(json!({"order":"say", "text":"Private notice"}));
    let status = read(&mut tv);
    assert_eq!(status["notice"], true);
    assert!(!status.to_string().contains("Private"));
    tv.done(json!({"order":"pin", "pin": "7531"}));
    assert_eq!(
        read(&mut tv),
        json!({
            "page":"other","row":null,"opens":null,"volume":false,
            "notice":tv.tv.notice().is_some()
        })
    );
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
fn mute_and_the_sleep_timer_can_be_set_before_the_tv_wakes() {
    let mut program = Program::new("power_mode = Quick Start\nauto_power_off_timer = Off\n");
    let values = |program: &mut Program| {
        ["audio/mute", "timers/sleep_timer"].map(|path| program.value(path))
    };
    // Both count for one evening, so switching off ends them.
    program.set("audio/mute", "On");
    program.set("timers/sleep_timer", "60 minutes");
    program.done(json!({"order": "press", "key": "off"}));
    assert_eq!(values(&mut program), ["Off", "Off"]);
    program.set("audio/mute", "On");
    program.set("timers/sleep_timer", "30 minutes");
    program.now += Duration::from_secs(3600);
    program.done(json!({"order": "press", "key": "on"}));
    assert_eq!(values(&mut program), ["On", "30 minutes"]);
    assert!(program.tv.muted());
    // The timer begins when the TV does.
    let woken = program.now;
    assert_eq!(program.tv.pass(woken + Duration::from_secs(1799)), None);
    let end = woken + Duration::from_secs(1800);
    assert_eq!(program.tv.pass(end), Some(Order::Sleep));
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
fn owner_restart_requires_the_unchanged_power_state() {
    let mut program = Program::new("power_mode = Quick Start\n");
    let check = json!({"order": UPDATE});
    let restart = |mode| json!({"order": UPDATE, "restart": mode});
    assert!(only_asks(&check.to_string()));
    assert!(!only_asks(&restart(STANDBY).to_string()));
    assert_eq!(
        program.ask(check.clone()),
        Ok(Some(json!({"power":"awake"})))
    );
    assert!(program.ask(restart(STANDBY)).is_err());
    program.done(json!({"order": "do", "path": SCREEN_OFF}));
    assert!(program.ask(check.clone()).is_err());
    assert!(program.ask(restart(AWAKE)).is_err());
    program.done(json!({"order":"press","key":"off"}));
    assert_eq!(program.ask(check), Ok(Some(json!({"power":"standby"}))));
    assert!(program.ask(restart(AWAKE)).is_err());
    program.done(restart(STANDBY));
    assert!(program.tv.is_asleep());
    assert_eq!(program.orders.last(), Some(&Order::Restart));
}

#[test]
fn a_socket_starts_again_only_when_its_card_changes() {
    let mut program = Program::new("hdmi5.hdmi_color = Off\n");
    assert_eq!(
        program.tv.promise().full_color,
        [true, true, true, true, false]
    );
    // Also for an input that is not on the screen.
    for (path, value) in [
        ("devices/hdmi2/hdmi_color", "Off"),
        ("devices/hdmi2/hdmi_color", "Off"),
        ("devices/hdmi5/hdmi_color", "On"),
    ] {
        program.set(path, value);
    }
    assert_eq!(program.orders, [Order::Cards, Order::Cards]);
    assert_eq!(
        program.tv.promise().full_color,
        [true, false, true, true, true]
    );
    let other = json!({"order": "set", "path": "devices/cast/hdmi_color", "value": "On"});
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
fn only_the_visible_pairing_request_can_be_consumed() {
    let mut p = Program::new("");
    let show = json!({"order":"pin","request":123456,"pin":"2471"});
    let finish = json!({"order":"pin","request":123456});
    let open = Some(json!({"pairing":true}));
    assert_eq!(p.ask(show.clone()), Ok(open.clone()));
    assert_eq!(
        p.ask(json!({"order":"pin","request":999999})),
        Err(OTHER_SCREEN.into())
    );
    for bad in [
        json!(-1),
        json!(0),
        json!("123456"),
        json!(1000000),
        Json::Null,
    ] {
        assert_eq!(
            p.ask(json!({"order":"pin","request":bad})),
            Err(NO_VALUE.into())
        );
    }
    assert_eq!(p.ask(json!({"order":"pin","pin":42})), Err(NO_VALUE.into()));
    assert_eq!(p.tv.pin(), Some("2471"));
    assert_eq!(p.ask(finish.clone()), Ok(Some(json!({"pairing":false}))));
    assert_eq!(p.ask(finish.clone()), Err(OTHER_SCREEN.into()));
    for key in ["back", "exit", "off", "listen"] {
        assert_eq!(p.ask(show.clone()), Ok(open.clone()));
        p.done(json!({"order":"press","key":key}));
        assert_eq!(p.tv.pin(), None);
        if matches!(key, "off" | "listen") {
            assert!(p.ask(show.clone()).is_err());
            assert!(!p.tv.screen_on());
            p.done(json!({"order":"press","key":"on"}));
        }
        assert!(p.tv.screen_on());
        assert_eq!(p.ask(finish.clone()), Err(OTHER_SCREEN.into()));
    }
    assert_eq!(p.ask(show), Ok(open));
    // Even before the next call to pass(), the deadline counts.
    p.now += PIN_STAYS;
    assert_eq!(p.ask(finish), Err(OTHER_SCREEN.into()));
}

#[test]
fn foreground_keeps_inputs_distinct_and_says_nothing_while_covered() {
    let mut p = Program::new("google_terms = On\n");
    p.tv.found(vec![&cast::GOOGLE_TERMS]);
    assert_eq!(p.state()["foreground"], "hdmi1");
    p.set("devices/current_input", "HDMI-5");
    assert_eq!(p.state()["foreground"], "hdmi5");
    p.done(json!({"order":"pin","pin":"7331"}));
    assert_eq!(p.state().get("foreground"), Some(&Json::Null));
    p.done(json!({"order":"pin"}));
    p.tv.monitor_receiver(p.now);
    p.set("devices/current_input", "Chromecast");
    assert_eq!(p.state()["foreground"], Json::Null);
    p.done(json!({"order":"casting","on":true}));
    assert_eq!(p.state()["foreground"], "chromecast");
    p.tv.receiver_ended(p.now);
    assert_eq!(p.state()["foreground"], Json::Null);
    p.set("devices/current_input", "HDMI-3");
    p.done(json!({"order":"do","path":SCREEN_OFF}));
    assert_eq!(p.state()["foreground"], Json::Null);
    p.tv.press(Key::Off, p.now);
    assert_eq!(p.state()["foreground"], Json::Null);
}

#[test]
fn a_phone_can_recognize_googles_receiver_and_what_it_can_show() {
    let mut program = Program::new("google_terms = On\npower_mode = Quick Start\n");
    let number = "0123456789abcdef0123456789abcdef";
    let meet = |number: &str| json!({"order": "receiver", "number": number});
    program.tv.takes_movies(true);
    program.done(meet(number));
    assert_eq!(program.state()["receiver"], Json::Null, "no such program");
    program.tv.found(vec![&cast::GOOGLE_TERMS]);
    let receiver = json!({"number": number, "video": "1920x1080@60"});
    assert_eq!(program.state()["receiver"], receiver);
    let (zeros, long) = ("0".repeat(32), format!("{number}0"));
    let strange = number.replace('a', "\u{e4}");
    for wrong in ["", "12", &zeros, &long, &strange, &number.to_uppercase()] {
        assert_eq!(program.ask(meet(wrong)), Err(NO_VALUE.into()), "{wrong}");
    }
    // It goes on while the TV only looks switched off.
    program.done(json!({"order": "press", "key": "off"}));
    assert_eq!(program.state()["receiver"], receiver);
    program.tv.takes_movies(false);
    let slow = json!({"number": number, "video": null});
    assert_eq!(program.state()["receiver"], slow);
    program.set("cast/google_terms", "Off");
    assert_eq!(program.state()["receiver"], Json::Null);
}

#[test]
fn the_receiver_says_when_somebody_casts() {
    let mut program = Program::new("google_terms = On\n");
    program.tv.found(vec![&crate::settings::cast::GOOGLE_TERMS]);
    let casting = |on: Json| json!({"order": "casting", "on": on});
    for wrong in [json!(1), json!("On"), Json::Null] {
        assert_eq!(
            program.ask(casting(wrong)),
            Err("not one of its values".into())
        );
    }
    program.ask(casting(json!(true))).unwrap();
    assert_eq!(program.orders, [Order::Show(Input::CAST)]);
    let input = json!({"input": "chromecast"});
    assert_eq!(program.ask(json!({"order": "input"})), Ok(Some(input)));
    program.ask(casting(json!(false))).unwrap();
    program.now += Duration::from_secs(5);
    let back = program.tv.pass(program.now);
    assert_eq!(back, Some(Order::Show(Input::HDMI_1)));
}

#[test]
fn the_receiver_has_to_be_certain_before_the_tv_turns_on() {
    let mut program = Program::new("google_terms = On\npower_mode = Quick Start\n");
    program.tv.found(vec![&crate::settings::cast::GOOGLE_TERMS]);
    program.tv.press(Key::Off, program.now);
    program.now += Duration::from_secs(60);
    for by_sender in [json!(false), json!("true"), json!(1), Json::Null] {
        let order = json!({"order": "casting", "on": true, "by_sender": by_sender});
        program.ask(order).unwrap();
        assert!(program.tv.is_asleep() && program.orders.is_empty());
    }
    // The program of another release does not say it at all.
    let order = json!({"order": "casting", "on": true});
    program.ask(order).unwrap();
    assert!(program.tv.is_asleep());
    let order = json!({"order": "casting", "on": true, "by_sender": true});
    program.ask(order).unwrap();
    assert_eq!(program.orders, [Order::Wake(Input::CAST)]);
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

#[test]
fn player_switch_requires_the_extra_and_keeps_its_value_offline() {
    use crate::settings::general::NETWORK;
    let mut program = Program::new("");
    let change = |value| json!({"order":"set", "path":"lumo/player","value":value});
    assert!(
        !program.state()["settings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["path"] == PLAYER.path)
    );
    assert!(program.ask(change("On")).is_err());
    program.tv.found(vec![&HUB, &PLAYER, &NETWORK]);
    assert!(program.tv.player_enabled());
    program.tv.change(&NETWORK, 0, program.now);
    assert!(program.tv.player_enabled() && !program.tv.player_online());
    program.ask(change("Off")).unwrap();
    program.tv.change(&NETWORK, 1, program.now);
    assert!(!program.tv.player_enabled());
    program.ask(change("On")).unwrap();
    assert!(program.tv.player_enabled());
    program.tv.change(&HUB, 0, program.now);
    assert!(!program.tv.player_enabled());
}

#[test]
fn selecting_hub_or_requesting_an_app_shows_the_hub_input_once() {
    for request in [
        json!({"order":"set","path":CURRENT_INPUT.path,"value":hub::NAME}),
        json!({"order":"app","id":"app.scoreboard"}),
    ] {
        let mut p = Program::new("");
        p.tv.found(vec![&HUB]);
        p.tv.plugged([true; 5], p.now);
        p.ask(request).unwrap();
        assert_eq!(p.tv.connected(Input::APP), None);
        assert_eq!(p.orders, [Order::Show(Input::APP)]);
        assert_eq!(p.value(CURRENT_INPUT.path), hub::NAME);
        assert_eq!(
            p.ask(json!({"order":"input"})),
            Ok(Some(json!({"input":hub::ID})))
        );
        let state = p.state();
        let inputs = state["inputs"].as_array().unwrap();
        let selected = inputs.iter().find(|row| row["id"] == hub::ID).unwrap();
        assert_eq!(selected["opening"], true);
        assert!(state["picture"].is_null() && state["foreground"].is_null());
        let screen = p.ask(json!({"order":"screen"})).unwrap().unwrap();
        assert_eq!(
            screen["screen"]["input"],
            json!({
                "id":hub::ID,"name":hub::NAME,"picture":null,"sound":null
            })
        );
        // An earlier HDMI read must not authorize a switch out of Hub.
        assert_eq!(
            p.ask(
                json!({"order":"set","path":CURRENT_INPUT.path,"value":"HDMI-5","from":"HDMI-1"})
            ),
            Err(OTHER_VALUE.into())
        );
        assert_eq!(p.orders, [Order::Show(Input::APP)]);
    }
}

#[test]
fn losing_hub_leaves_the_chooser_without_a_selected_socket() {
    let mut p = Program::new("");
    p.tv.found(vec![&HUB]);
    p.set(CURRENT_INPUT.path, hub::NAME);
    p.tv.hub_running(false, p.now);
    assert_eq!(p.value(CURRENT_INPUT.path), "");
    assert_eq!(
        p.ask(json!({"order":"input"})),
        Ok(Some(json!({"input":null})))
    );
    let screen = p.ask(json!({"order":"screen"})).unwrap().unwrap();
    assert!(screen["screen"]["choice"].is_object());
    assert_eq!(
        screen["screen"]["input"],
        json!({
            "id":null,"name":null,"picture":null,"sound":null
        })
    );
    p.set(CURRENT_INPUT.path, "HDMI-5");
    assert_eq!(p.value(CURRENT_INPUT.path), "HDMI-5");
}

#[test]
fn standby_remembers_hub_without_seeing_an_app() {
    let mut p = Program::new("power_mode = Quick Start\n");
    p.tv.found(vec![&HUB]);
    p.set(CURRENT_INPUT.path, hub::NAME);
    p.done(json!({"order":"press","key":"off"}));
    assert!(p.tv.is_asleep());
    assert_eq!(p.value(CURRENT_INPUT.path), hub::NAME);
    assert!(p.state()["foreground"].is_null());
    assert_eq!(
        p.ask(json!({"order":"input"})),
        Ok(Some(json!({"input":null})))
    );
    let screen = p.ask(json!({"order":"screen"})).unwrap().unwrap();
    assert_eq!(screen["screen"]["input"]["id"], hub::ID);
    p.done(json!({"order":"press","key":"on"}));
    assert_eq!(p.value(CURRENT_INPUT.path), hub::NAME);
}
