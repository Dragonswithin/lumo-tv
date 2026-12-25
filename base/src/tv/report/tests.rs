// SPDX-License-Identifier: GPL-2.0-or-later
//! What an assistant learns about the TV, and what it can do with that.
use super::*;
use crate::format::{Format, Heard};
use crate::keys::Key;
use crate::settings::general::{
    AUTO_POWER_OFF, CURRENT_INPUT, MUTE, NETWORK, PHONE_CONTROL, VOLUME,
};
use crate::settings::picture::GAMMA;
use crate::settings::{Settings, all};
use crate::signal::Signal;
use serde_json::{Value as Json, json};
use std::time::Instant;

struct Assistant {
    tv: Tv,
    now: Instant,
}

impl Assistant {
    fn new(settings: &str) -> Self {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::read(settings), now);
        let signal = Signal {
            width: 1920,
            height: 1080,
            interlaced: false,
            rate: 60,
            hdr: None,
        };
        tv.picture(Some(signal), now);
        tv.found(vec![&NETWORK, &PHONE_CONTROL]);
        Self { tv, now }
    }

    /// Send an order. The answer is what came before its end, or why it has failed.
    fn ask(&mut self, mut order: Json) -> Result<Json, String> {
        order["by"] = json!("assistant");
        let (answer, _) = self.tv.answer(&order.to_string(), self.now);
        self.tv.pass(self.now);
        let answer: Vec<Json> = answer
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let end = answer.last().unwrap();
        match end["why"].as_str() {
            Some(why) => Err(why.into()),
            None => Ok(answer[0].clone()),
        }
    }

    fn settings(&mut self) -> Vec<Json> {
        let answer = self.ask(json!({"order": "settings"})).unwrap();
        answer["settings"].as_array().unwrap().clone()
    }

    fn setting(&mut self, path: &str) -> Json {
        let mut settings = self.settings().into_iter();
        let setting = settings.find(|setting| setting["path"] == path);
        setting.unwrap_or_else(|| panic!("{path} is missing"))
    }

    fn screen(&mut self) -> Json {
        self.ask(json!({"order": "screen"})).unwrap()["screen"].clone()
    }

    fn press(&mut self, keys: &[&str]) -> Result<Json, String> {
        let press = |key| self.ask(json!({"order": "press", "key": key}));
        keys.iter().map(press).last().unwrap()
    }

    /// Go down in the menu to the row with this title.
    fn go_to(&mut self, title: &str) {
        for _ in 0..20 {
            let menu = self.screen()["menu"].clone();
            let focus = menu["focus"].as_u64().unwrap() as usize;
            if menu["rows"][focus]["title"] == title {
                return;
            }
            self.press(&["down"]).unwrap();
        }
        panic!("{title} is not on this page");
    }
}

#[test]
fn everything_in_the_menu_is_described() {
    let mut assistant = Assistant::new("");
    let settings = assistant.settings();
    let paths: Vec<_> = settings
        .iter()
        .map(|s| s["path"].as_str().unwrap())
        .collect();
    for setting in all() {
        let own = path_for(setting.path, assistant.tv.input());
        // These have orders and keys of their own.
        let elsewhere = [CURRENT_INPUT.path, VOLUME.path, MUTE.path];
        let is_known = paths.contains(&own.as_str());
        assert!(is_known != elsewhere.contains(&own.as_str()), "{own}");
    }
    let mut once = paths.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), paths.len(), "each one is there only once");
    for setting in &settings {
        let path = &setting["path"];
        for text in ["title", "help", "scope"] {
            assert_ne!(setting[text].as_str(), Some(""), "{path} {text}");
        }
        let kinds = ["choices", "lowest", "longest"];
        let kinds = kinds.iter().filter(|kind| setting.get(**kind).is_some());
        assert_eq!(kinds.count(), 1, "{path}");
        if let Some(choices) = setting["choices"].as_array() {
            assert!(choices.contains(&setting["value"]), "{path}");
        }
    }
    // The program for the phones reads such a line in one piece.
    assert!(json!(settings).to_string().len() < 100_000);
}

#[test]
fn a_description_says_where_what_and_why() {
    let mut assistant = Assistant::new("hdmi1.name_input = Player\n");
    let gamma = assistant.setting(GAMMA.path);
    assert_eq!(gamma["pages"], json!(["Picture", "Light and Dark"]));
    assert_eq!(gamma["scope"], "picture mode");
    assert_eq!(
        (&gamma["value"], &gamma["usual"]),
        (&json!("2.2"), &json!("2.2"))
    );
    let backlight = assistant.setting("picture/backlight");
    let range = [
        &backlight["lowest"],
        &backlight["highest"],
        &backlight["usual"],
    ];
    assert_eq!(range, [&json!(0), &json!(100), &json!(70)]);
    // The first page has it, too, but the other one has all that goes with it.
    assert_eq!(backlight["pages"], json!(["Picture"]));
    assert!(
        backlight["help"]
            .as_str()
            .unwrap()
            .starts_with("How bright the whole screen is.")
    );
    assert!(backlight["obstacle"].is_null());
    let name = assistant.setting("devices/hdmi1/name_input");
    assert_eq!(
        (&name["value"], &name["longest"]),
        (&json!("Player"), &json!(24))
    );
    assert_eq!(name["pages"], json!(["Inputs", "HDMI-1"]));
    // What does not work now says so, and still what it is for.
    let order = json!({"order": "set", "path": "picture/picture_mode", "value": "Game"});
    assistant.ask(order).unwrap();
    let settings = assistant.settings();
    let blocked = settings.iter().find(|s| s.get("obstacle").is_some());
    let blocked = blocked.expect("a mode for games cannot do everything");
    assert_ne!(blocked["help"], blocked["obstacle"]);
    assert_eq!(assistant.setting(AUTO_POWER_OFF.path).get("obstacle"), None);
}

#[test]
fn the_screen_can_be_read() {
    let mut assistant = Assistant::new("hdmi1.name_input = Player\n");
    let screen = assistant.screen();
    let input = json!({"id": "hdmi1", "name": "Player", "picture": "1080p 60", "sound": null});
    assert_eq!(screen["input"], input);
    for nothing in ["menu", "keyboard", "choice", "notice", "volume"] {
        assert_eq!(screen[nothing], Json::Null, "{nothing}");
    }
    assistant.tv.hears(Some(Heard {
        format: Format::DolbyDigital,
        handed_on: false,
    }));
    assert_eq!(assistant.screen()["input"]["sound"], "Dolby Digital");
    assistant.press(&["menu"]).unwrap();
    assistant.go_to("Picture");
    assistant.press(&["ok"]).unwrap();
    assistant.go_to("Backlight");
    let screen = assistant.screen();
    let menu = &screen["menu"];
    assert_eq!(menu["pages"], json!(["Menu", "Picture"]));
    let row = json!({"title": "Backlight", "kind": "level", "value": 70, "lowest": 0,
        "highest": 100});
    assert_eq!(menu["rows"][menu["focus"].as_u64().unwrap() as usize], row);
    assert_ne!(menu["help"], "");
    assistant.press(&["exit", "louder"]).unwrap();
    assert_eq!(
        assistant.screen()["volume"],
        json!({"level": 21, "muted": false})
    );
    assistant.press(&["power"]).unwrap();
    let screen = assistant.screen();
    assert_eq!(
        (&screen["on"], &screen["lit"]),
        (&json!(false), &json!(false))
    );
}

#[test]
fn numbers_and_passwords_stay_on_the_screen() {
    let mut assistant = Assistant::new("");
    let pin = json!({"order": "pin", "pin": "4071"}).to_string();
    assistant.tv.answer(&pin, assistant.now);
    let screen = assistant.screen();
    assert_eq!(screen["pairing"], true);
    assert!(!screen.to_string().contains("4071"));
    let hidden = Keyboard::new("Password", true, 8..=63).with("secret word");
    let words = keyboard(&hidden).to_string();
    assert!(
        words.contains("Password") && !words.contains("secret word"),
        "{words}"
    );
}

#[test]
fn a_change_counts_only_from_the_known_value() {
    let mut assistant = Assistant::new("");
    let set = |value: i32, from: i32| json!({"order": "set", "path": "picture/backlight", "value": value, "from": from});
    assistant.ask(set(80, 70)).unwrap();
    let error = assistant.ask(set(90, 70)).unwrap_err();
    assert_eq!(error, "it has another value now");
    assert_eq!(assistant.setting("picture/backlight")["value"], 80);
    // The star of a changed picture mode belongs to its name.
    let mode = |from| json!({"order": "set", "path": "picture/picture_mode", "value": "Vivid", "from": from});
    assistant.ask(mode("Standard")).unwrap_err();
    assistant.ask(mode("Standard*")).unwrap();
    let name = json!({"order": "set", "path": "devices/hdmi2/name_input", "value": "Box",
        "from": ""});
    assistant.ask(name.clone()).unwrap();
    assistant.ask(name).unwrap_err();
}

#[test]
fn a_key_counts_only_on_the_screen_that_it_is_for() {
    let mut assistant = Assistant::new("");
    let seen = |screen: &Json, key| json!({"order": "press", "key": key, "seen": screen["mark"]});
    let before = assistant.screen();
    assistant.ask(seen(&before, "menu")).unwrap();
    // Somebody else goes one row down.
    let first = assistant.screen();
    assistant.tv.press(Key::Down, assistant.now);
    let error = assistant.ask(seen(&first, "ok")).unwrap_err();
    assert_eq!(error, "the screen has changed");
    let second = assistant.screen();
    assert_eq!(second["menu"]["focus"], 1);
    // A sentence that comes and goes does not change what a key means.
    assistant.tv.say("Hello", assistant.now);
    assistant.ask(seen(&second, "up")).unwrap();
    assert_eq!(assistant.screen()["mark"], first["mark"]);
}

#[test]
fn each_key_of_the_keyboard_is_a_screen_of_its_own() {
    let mut assistant = Assistant::new("");
    assistant.press(&["menu"]).unwrap();
    assistant.go_to("System");
    assistant.press(&["ok"]).unwrap();
    assistant.go_to("Name of the TV");
    assistant.press(&["ok"]).unwrap();
    let mut marks = vec![assistant.screen()["mark"].clone()];
    for key in ["right", "menu", "up"] {
        assistant.press(&[key]).unwrap();
        let mark = assistant.screen()["mark"].clone();
        assert!(!marks.contains(&mark), "{key}");
        marks.push(mark);
    }
}

#[test]
fn a_page_says_that_the_next_one_is_on_its_way() {
    let mut assistant = Assistant::new("");
    assistant.press(&["menu"]).unwrap();
    assistant.go_to("System");
    assistant.press(&["ok"]).unwrap();
    assistant.go_to(NETWORK.title);
    assert_eq!(assistant.screen()["menu"]["opening"], Json::Null);
    let system = json!(["Menu", "System"]);
    assistant.press(&["ok"]).unwrap();
    let menu = assistant.screen()["menu"].clone();
    assert_eq!((&menu["opening"], &menu["pages"]), (&json!(true), &system));
    // Its program does not answer.
    assistant.now += std::time::Duration::from_secs(1);
    assistant.tv.pass(assistant.now);
    let menu = assistant.screen()["menu"].clone();
    assert_eq!(menu["opening"], Json::Null);
    assert_eq!(menu["pages"], json!(["Menu", "System", NETWORK.title]));
}

#[test]
fn a_person_decides_what_cannot_be_taken_back() {
    let mut assistant = Assistant::new("");
    let owner = Err("only a person can do that".to_owned());
    for path in [NETWORK.path, PHONE_CONTROL.path] {
        assert_eq!(assistant.setting(path)["owner"], true);
        let order = json!({"order": "set", "path": path, "value": "Off"});
        assert_eq!(assistant.ask(order), owner);
    }
    let tuner = "picture/color_calibration/reset_color_tuner";
    let mode = "picture/picture_mode_edit/delete_picture_mode";
    let restart = "system/reset_and_admin/service_reset";
    let everything = "system/reset_and_admin/factory_reset";
    for order in [
        json!({"order": "do", "path": tuner}),
        json!({"order": "do", "path": mode}),
        json!({"order": "do", "path": restart}),
        json!({"order": "do", "path": everything}),
        json!({"order": "pin", "pin": "1234"}),
    ] {
        assert_eq!(assistant.ask(order), owner);
    }
    assistant
        .ask(json!({"order": "do", "path": "timers/blank_screen"}))
        .unwrap();
    assistant.press(&["on", "menu"]).unwrap();
    // The same things in the menu: the way there is free, but not the last step.
    assistant.go_to("System");
    assistant.press(&["ok"]).unwrap();
    assistant.go_to("Reset to Factory Settings");
    assistant.press(&["ok"]).unwrap();
    assistant.press(&["down"]).unwrap();
    let menu = assistant.screen()["menu"].clone();
    assert_eq!(
        (&menu["rows"][0]["owner"], &menu["rows"][1]["owner"]),
        (&Json::Null, &json!(true))
    );
    // The middle key of the small remote control is OK while a menu is open.
    for key in ["ok", "right", "play_pause"] {
        assert_eq!(assistant.press(&[key]), owner, "{key}");
    }
    assistant.press(&["up", "ok"]).unwrap();
    assert_eq!(
        assistant.screen()["menu"]["pages"],
        json!(["Menu", "System"])
    );
    // A name can be typed.
    assistant.go_to("Name of the TV");
    assistant.press(&["ok"]).unwrap();
    let keyboard = assistant.screen()["keyboard"].clone();
    assert_eq!(
        (&keyboard["text"], &keyboard["focus"]),
        (&json!("Lumo TV"), &json!("h"))
    );
    assistant
        .ask(json!({"order": "type", "text": "!"}))
        .unwrap();
    assert_eq!(assistant.screen()["keyboard"]["focus"], "Done");
    assistant.press(&["ok"]).unwrap();
    assert_eq!(assistant.tv.settings().tv_name(), "Lumo TV!");
}
