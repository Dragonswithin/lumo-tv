// SPDX-License-Identifier: GPL-2.0-or-later
//! What an assistant can do with the TV, and what it cannot.
use super::*;
use lumo_base::format::Format;
use lumo_base::keys::Key;
use lumo_base::settings::general::{NETWORK, PHONE_CONTROL};

const BACKLIGHT: &str = "picture/backlight";

impl Room {
    /// The names of the tools that are offered.
    fn tools(&mut self) -> Vec<String> {
        let list = self.call("tools/list", json!({})).body["result"]["tools"].take();
        let tools = list.as_array().unwrap().iter();
        tools
            .map(|tool| tool["name"].as_str().unwrap().into())
            .collect()
    }

    fn setting(&mut self, path: &str) -> Value {
        let found = self.tool("tv_settings", json!({"search": path})).unwrap();
        let mut settings = found["settings"].as_array().unwrap().iter();
        settings
            .find(|setting| setting["path"] == path)
            .unwrap()
            .clone()
    }

    fn all_settings(&mut self) -> Vec<Value> {
        let mut settings = Vec::new();
        let pages = self.tool("tv_settings", json!({})).unwrap()["pages"].take();
        for page in pages.as_array().unwrap() {
            let page = json!({"page": page["page"]});
            let mut found = self.tool("tv_settings", page).unwrap();
            settings.append(found["settings"].as_array_mut().unwrap());
            self.now += Duration::from_secs(1);
        }
        settings
    }

    /// The network and the phone control are parts of this TV.
    fn with_parts(self) -> Self {
        let parts = vec![&NETWORK, &PHONE_CONTROL];
        self.lab.base.borrow_mut().tv.found(parts);
        self
    }

    fn screen(&mut self) -> Value {
        self.tool("tv_screen", json!({})).unwrap()
    }

    fn press(&mut self, keys: &[&str]) -> Result<Value, Value> {
        let mark = self.screen()["mark"].clone();
        self.tool("tv_press_keys", json!({"keys": keys, "seen": mark}))
    }

    /// Open the page of the system.
    fn open_system(&mut self) {
        let mut screen = self.press(&["menu"]).unwrap()["screen"].clone();
        while row(&screen)["title"] != "System" {
            screen = self.press(&["down"]).unwrap()["screen"].clone();
        }
        self.press(&["ok"]).unwrap();
    }

    fn go_to(&mut self, title: &str) {
        let mut screen = self.screen();
        while row(&screen)["title"] != title {
            screen = self.press(&["down"]).unwrap()["screen"].clone();
        }
    }
}

/// The row with the focus.
fn row(screen: &Value) -> Value {
    let focus = screen["menu"]["focus"].as_u64().unwrap() as usize;
    screen["menu"]["rows"][focus].clone()
}

#[test]
fn an_assistant_only_looks_until_the_owner_allows_more() {
    let mut room = Room::new("tools-rights");
    assert_eq!(room.tools(), ["tv_status", "tv_settings", "tv_screen"]);
    let change = json!({"path": BACKLIGHT, "value": 10, "from": 70});
    let error = room.tool("tv_change_setting", change.clone()).unwrap_err();
    assert_eq!(error["code"], "forbidden");
    assert!(error["error"].as_str().unwrap().contains("System, Phones"));
    assert_eq!(room.lab.base.borrow_mut().done(), Vec::<Value>::new());
    assert_eq!(
        room.tool("tv_status", json!({})).unwrap()["may_change"],
        false
    );
    let mut room = room.allow();
    assert_eq!(room.tools().len(), 10);
    assert_eq!(
        room.tool("tv_status", json!({})).unwrap()["may_change"],
        true
    );
    room.tool("tv_change_setting", change).unwrap();
    // The owner takes it back.
    room.lab.interface.phones.allow("ai-1", false).unwrap();
    assert_eq!(room.tools().len(), LOOKS);
    assert_eq!(
        room.refusal("tv_set_volume", json!({"muted": true})),
        "forbidden"
    );
}

#[test]
fn each_tool_describes_itself() {
    let mut room = Room::new("tools-describe").allow();
    let list = room.call("tools/list", json!({})).body["result"]["tools"].take();
    for tool in list.as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        assert!(name.starts_with("tv_"), "{name}");
        assert!(tool["description"].as_str().unwrap().len() > 60, "{name}");
        let schema = &tool["inputSchema"];
        assert_eq!(
            (&schema["type"], &schema["additionalProperties"]),
            (&json!("object"), &json!(false))
        );
        for needed in schema["required"].as_array().into_iter().flatten() {
            assert!(
                schema["properties"][needed.as_str().unwrap()].is_object(),
                "{name} {needed}"
            );
        }
        let hints = &tool["annotations"];
        let looks = ["tv_status", "tv_settings", "tv_screen"].contains(&name);
        assert_eq!(hints["readOnlyHint"], looks, "{name}");
        assert_eq!(
            room.refusal(name, json!({"nonsense": 1})),
            "invalid_input",
            "{name}"
        );
        assert_eq!(room.refusal(name, json!([])), "invalid_input", "{name}");
    }
}

#[test]
fn the_first_look_tells_what_the_tv_does() {
    let mut room = Room::new("tools-status");
    room.lab.set("devices/hdmi2/name_input", "Player");
    room.lab.show((3840, 2160), false, 60);
    let status = room.tool("tv_status", json!({})).unwrap();
    assert_eq!(
        (&status["power"], &status["input"]),
        (&json!("on"), &json!("hdmi1"))
    );
    assert_eq!(status["picture"], "4K 60");
    assert_eq!(status["sound_format"], Value::Null);
    assert_eq!(status["inputs"][1]["name"], "Player");
    assert_eq!(status["inputs"][0]["name"], "HDMI-1");
    assert_eq!(status["sound"], json!({"volume": 20, "muted": false}));
    assert_eq!(status["picture_mode"], "Standard");
    assert_eq!(status["power_mode"], "Eco Mode");
    assert_eq!(status["sleep_timer"], "Off");
    assert!(
        !status.to_string().contains("LAB0123"),
        "nobody needs the serial number"
    );
    room.lab.play(Format::DolbyDigital, Format::Stereo);
    let status = room.tool("tv_status", json!({})).unwrap();
    assert_eq!(status["sound_format"], "Dolby Digital");
    room.lab.set("audio/tv_speakers", "Off");
    let sound = room.tool("tv_status", json!({})).unwrap()["sound"].clone();
    assert!(sound["obstacle"].is_string(), "{sound}");
}

#[test]
fn settings_are_found_by_page_and_by_word() {
    let mut room = Room::new("tools-settings");
    let pages = room.tool("tv_settings", json!({})).unwrap();
    assert_eq!(pages["settings"], Value::Null);
    let pages = pages["pages"].as_array().unwrap().clone();
    assert!(pages.len() > 10);
    let mut count = 0;
    for page in &pages {
        let found = room
            .tool("tv_settings", json!({"page": page["page"]}))
            .unwrap();
        let settings = found["settings"].as_array().unwrap();
        assert_eq!(
            (&json!(settings.len()), &found["more"]),
            (&page["settings"], &Value::Null)
        );
        assert!(
            settings
                .iter()
                .all(|setting| setting["page"] == page["page"])
        );
        count += settings.len();
        room.now += Duration::from_secs(1);
    }
    let all = room.tool("tv_settings", json!({"search": "/"})).unwrap();
    let shown = all["settings"].as_array().unwrap().len();
    assert_eq!(shown + all["more"].as_u64().unwrap() as usize, count);
    let picture = room
        .tool("tv_settings", json!({"page": " picture "}))
        .unwrap();
    let below = picture["pages"].as_array().unwrap();
    assert!(
        below
            .iter()
            .all(|page| page["page"].as_str().unwrap().starts_with("Picture > "))
    );
    let found = room.setting(BACKLIGHT);
    let range = ["value", "lowest", "highest", "usual"].map(|name| &found[name]);
    assert_eq!(range, [&json!(70), &json!(0), &json!(100), &json!(70)]);
    let search = json!({"search": "sleep TIMER"});
    let found = room.tool("tv_settings", search).unwrap();
    assert_eq!(found["settings"][0]["path"], "timers/sleep_timer");
    for nothing in [json!({"page": "Pictures"}), json!({"search": "teapot"})] {
        assert_eq!(room.refusal("tv_settings", nothing), "not_found");
    }
}

#[test]
fn a_change_tells_what_was_before() {
    let mut room = Room::new("tools-change").allow();
    let change =
        |path: &str, value: Value, from: Value| json!({"path": path, "value": value, "from": from});
    let done = room.tool("tv_change_setting", change(BACKLIGHT, json!(40), json!(70)));
    assert_eq!(
        done.unwrap(),
        json!({"path": BACKLIGHT, "title": "Backlight", "before": 70,
        "after": 40, "also": [
            {"path": "picture/picture_mode", "before": "Standard", "after": "Standard*"}]})
    );
    // Somebody was there first.
    let error = room.tool("tv_change_setting", change(BACKLIGHT, json!(50), json!(70)));
    let error = error.unwrap_err();
    assert_eq!(error["code"], "changed");
    assert!(
        error["error"].as_str().unwrap().ends_with("It is 40 now."),
        "{error}"
    );
    assert_eq!(room.setting(BACKLIGHT)["value"], 40);
    for (path, value, from, part) in [
        (BACKLIGHT, json!(101), json!(40), "from 0 to 100"),
        (BACKLIGHT, json!("50"), json!(40), "from 0 to 100"),
        (
            "timers/sleep_timer",
            json!("5 minutes"),
            json!("Off"),
            "\"30 minutes\"",
        ),
        (
            "system/cast_name",
            json!(5),
            json!("Lumo TV"),
            "up to 24 letters",
        ),
    ] {
        let error = room
            .tool("tv_change_setting", change(path, value, from))
            .unwrap_err();
        assert_eq!(error["code"], "invalid_input", "{path}");
        assert!(error["error"].as_str().unwrap().contains(part), "{error}");
    }
    let unknown = change("picture/teapot", json!(1), json!(2));
    assert_eq!(room.refusal("tv_change_setting", unknown), "not_found");
    let name = change("devices/hdmi3/name_input", json!("Console"), json!(""));
    assert_eq!(
        room.tool("tv_change_setting", name).unwrap()["after"],
        "Console"
    );
}

#[test]
fn a_change_tells_why_nobody_notices_it() {
    let mut room = Room::new("tools-obstacle").allow();
    let mode = json!({"path": "picture/picture_mode", "value": "Game", "from": "Standard"});
    let done = room.tool("tv_change_setting", mode).unwrap();
    assert_eq!(
        (&done["after"], &done["power"]),
        (&json!("Game"), &Value::Null)
    );
    let settings = room.all_settings().into_iter();
    let mut blocked = settings.filter(|s| s["obstacle"].is_string() && s["choices"].is_array());
    let blocked = blocked
        .next()
        .expect("a mode for games cannot do everything");
    let mut choices = blocked["choices"].as_array().unwrap().iter();
    let other = choices.find(|choice| **choice != blocked["value"]).unwrap();
    let change = json!({"path": blocked["path"], "value": other, "from": blocked["value"]});
    let done = room.tool("tv_change_setting", change).unwrap();
    assert_eq!(
        (&done["after"], &done["obstacle"]),
        (other, &blocked["obstacle"])
    );
    room.lab
        .base
        .borrow_mut()
        .tv
        .press(Key::Off, Instant::now());
    let change = json!({"path": BACKLIGHT, "value": 10, "from": room.setting(BACKLIGHT)["value"]});
    assert_eq!(
        room.tool("tv_change_setting", change).unwrap()["power"],
        "off"
    );
}

#[test]
fn the_input_changes_only_from_the_one_that_was_seen() {
    let mut room = Room::new("tools-input").allow();
    room.lab.set("devices/hdmi4/name_input", "Console");
    let done = room.tool(
        "tv_switch_input",
        json!({"input": "hdmi4", "from": "hdmi1"}),
    );
    assert_eq!(
        done.unwrap(),
        json!({"before": "hdmi1", "after": "hdmi4", "name": "Console",
        "connected": null})
    );
    let late = json!({"input": "hdmi2", "from": "hdmi1"});
    assert_eq!(room.refusal("tv_switch_input", late), "changed");
    assert_eq!(room.tool("tv_status", json!({})).unwrap()["input"], "hdmi4");
    let unknown = json!({"input": "hdmi6", "from": "hdmi4"});
    assert_eq!(room.refusal("tv_switch_input", unknown), "invalid_input");
}

#[test]
fn the_volume_goes_up_in_steps_only() {
    let mut room = Room::new("tools-volume").allow();
    let sound = |volume: i32, muted: bool| json!({"volume": volume, "muted": muted});
    let done = room
        .tool("tv_set_volume", json!({"level": 30, "from": 20}))
        .unwrap();
    assert_eq!(
        done,
        json!({"before": sound(20, false), "after": sound(30, false)})
    );
    let error = room
        .tool("tv_set_volume", json!({"level": 41, "from": 30}))
        .unwrap_err();
    assert_eq!(error["code"], "refused");
    assert!(
        error["error"].as_str().unwrap().contains("to 40 now"),
        "{error}"
    );
    // A wrong `from` does not help to go further.
    assert_eq!(
        room.refusal("tv_set_volume", json!({"level": 60, "from": 55})),
        "changed"
    );
    let done = room.tool(
        "tv_set_volume",
        json!({"level": 5, "from": 30, "muted": true}),
    );
    assert_eq!(done.unwrap()["after"], sound(5, true));
    let done = room.tool("tv_set_volume", json!({"muted": false})).unwrap();
    assert_eq!(
        done,
        json!({"before": sound(5, true), "after": sound(5, false)})
    );
    for incomplete in [
        json!({}),
        json!({"level": 5}),
        json!({"from": 5}),
        json!({"from": 5, "muted": true}),
    ] {
        assert_eq!(room.refusal("tv_set_volume", incomplete), "invalid_input");
    }
}

#[test]
fn keys_are_for_the_screen_that_was_seen() {
    let mut room = Room::new("tools-keys").allow();
    let before = room.screen()["mark"].clone();
    let done = room.press(&["menu", "down", "down"]).unwrap();
    assert_eq!(done["pressed"], json!(["menu", "down", "down"]));
    assert_eq!(done["screen"]["menu"]["focus"], 2);
    let error = room
        .tool("tv_press_keys", json!({"keys": ["ok"], "seen": before}))
        .unwrap_err();
    assert_eq!(error["code"], "changed");
    assert_eq!(
        error["screen"]["menu"]["focus"], 2,
        "it can go on from here"
    );
    // All of it is checked before anything happens.
    for keys in [
        json!(["down", "power"]),
        json!([]),
        json!(["down", "louder"]),
        json!("down"),
    ] {
        let mark = room.screen()["mark"].clone();
        let wrong = json!({"keys": keys, "seen": mark});
        assert_eq!(room.refusal("tv_press_keys", wrong), "invalid_input");
        assert_eq!(room.screen()["mark"], mark);
    }
}

#[test]
fn the_keys_lead_to_everything_that_a_person_can_do() {
    let mut room = Room::new("tools-owner").allow().with_parts();
    let part = room.setting(PHONE_CONTROL.path);
    let change = json!({"path": part["path"], "value": "On", "from": part["value"]});
    room.tool("tv_change_setting", change).unwrap();
    assert_eq!(room.setting(PHONE_CONTROL.path)["value"], "On");
    room.open_system();
    room.go_to("About This TV");
    room.press(&["ok"]).unwrap();
    room.go_to("Reset to Factory Settings");
    // The last of these keys resets the TV, which is the work of the base.
    let keys = json!(["ok", "down", "ok"]);
    assert_eq!(room.press(&["ok", "down", "ok"]).unwrap()["pressed"], keys);
}

#[test]
fn no_key_comes_before_its_page() {
    let mut room = Room::new("tools-opening").allow().with_parts();
    room.open_system();
    room.go_to("Network");
    let done = room.press(&["ok", "down", "down"]).unwrap();
    assert_eq!(done["pressed"], json!(["ok"]));
    assert_eq!(done["screen"]["menu"]["opening"], true);
}

#[test]
fn a_text_goes_into_the_open_keyboard() {
    let mut room = Room::new("tools-text").allow();
    let mark = room.screen()["mark"].clone();
    let error = room
        .tool("tv_type_text", json!({"text": "a", "seen": mark}))
        .unwrap_err();
    assert_eq!(
        (&error["code"], &error["screen"]["on"]),
        (&json!("not_ready"), &json!(true))
    );
    room.open_system();
    room.go_to("About This TV");
    room.press(&["ok"]).unwrap();
    room.go_to("Name of the TV");
    let mark = room.press(&["ok"]).unwrap()["screen"]["mark"].clone();
    let typed = json!({"text": "Attic", "replace": true, "seen": mark});
    let screen = room.tool("tv_type_text", typed.clone()).unwrap()["screen"].clone();
    assert_eq!(
        (&screen["keyboard"]["text"], &screen["keyboard"]["focus"]),
        (&json!("Attic"), &json!("Done"))
    );
    assert_eq!(room.refusal("tv_type_text", typed), "changed");
    let typed = json!({"text": " \"TV\"", "seen": screen["mark"]});
    let screen = room.tool("tv_type_text", typed).unwrap()["screen"].clone();
    assert_eq!(screen["keyboard"]["text"], "Attic \"TV\"");
    room.press(&["ok"]).unwrap();
    assert_eq!(
        room.tool("tv_status", json!({})).unwrap()["name"],
        "Attic \"TV\""
    );
}

#[test]
fn nobody_loses_the_tv_in_eco_mode() {
    let mut room = Room::new("tools-power").allow();
    let power = |to: &str, from: &str| json!({"to": to, "from": from});
    let error = room.tool("tv_power", power("off", "on")).unwrap_err();
    assert_eq!(error["code"], "refused");
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("even_without_return")
    );
    let done = room.tool("tv_power", power("screen_off", "on")).unwrap();
    assert_eq!(done, json!({"before": "on", "after": "screen_off"}));
    assert_eq!(room.refusal("tv_power", power("off", "on")), "changed");
    let done = room.tool("tv_power", power("on", "screen_off")).unwrap();
    assert_eq!(done["after"], "on");
    let agreed = json!({"to": "off", "from": "on", "even_without_return": true});
    assert_eq!(room.tool("tv_power", agreed).unwrap()["after"], "off");
    let done = room.tool("tv_power", power("on", "off")).unwrap();
    assert_eq!(done, json!({"before": "off", "after": "on"}));
    room.lab.set("system/power_mode", "Quick Start");
    assert_eq!(
        room.tool("tv_power", power("off", "on")).unwrap()["after"],
        "off"
    );
}

#[test]
fn a_message_has_the_name_of_the_assistant() {
    let mut room = Room::new("tools-message").allow();
    let done = room
        .tool("tv_show_message", json!({"text": "Dinner is ready"}))
        .unwrap();
    assert_eq!(done["shown"], "Helper: Dinner is ready");
    assert_eq!(room.screen()["notice"], "Helper: Dinner is ready");
    let long = "x".repeat(61);
    assert_eq!(
        room.refusal("tv_show_message", json!({"text": long})),
        "invalid_input"
    );
}

#[test]
fn the_number_for_a_new_phone_is_a_secret() {
    let mut room = Room::new("tools-pin").allow();
    let body = json!({"DEVICE_ID": "p-2", "DEVICE_NAME": "New"}).to_string();
    room.lab.ask_with(None, "PUT", "/pairing/start", &body);
    let pin = room.lab.base.borrow().tv.pin().unwrap().to_owned();
    let screen = room.screen();
    assert_eq!(screen["pairing"], true);
    assert!(!screen.to_string().contains(&pin), "{screen}");
}

#[test]
fn a_silent_tv_is_not_ready() {
    let mut room = Room::new("tools-silent").allow();
    room.lab.base.borrow_mut().runs = false;
    for (name, arguments) in [
        ("tv_status", json!({})),
        ("tv_settings", json!({})),
        ("tv_screen", json!({})),
        (
            "tv_change_setting",
            json!({"path": BACKLIGHT, "value": 1, "from": 70}),
        ),
        (
            "tv_switch_input",
            json!({"input": "hdmi1", "from": "hdmi1"}),
        ),
        ("tv_set_volume", json!({"muted": true})),
        ("tv_press_keys", json!({"keys": ["ok"], "seen": "a"})),
        ("tv_type_text", json!({"text": "a", "seen": "a"})),
        ("tv_power", json!({"to": "on", "from": "off"})),
        ("tv_show_message", json!({"text": "a"})),
    ] {
        assert_eq!(room.refusal(name, arguments), "not_ready", "{name}");
    }
}

#[test]
fn every_change_reaches_the_base() {
    let mut room = Room::new("tools-by").allow();
    room.lab.base.borrow_mut().done();
    room.tool(
        "tv_change_setting",
        json!({"path": BACKLIGHT, "value": 1, "from": 70}),
    )
    .unwrap();
    room.tool(
        "tv_set_volume",
        json!({"level": 21, "from": 20, "muted": true}),
    )
    .unwrap();
    room.tool(
        "tv_switch_input",
        json!({"input": "hdmi2", "from": "hdmi1"}),
    )
    .unwrap();
    room.tool("tv_show_message", json!({"text": "a"})).unwrap();
    room.press(&["menu", "down"]).unwrap();
    room.tool("tv_power", json!({"to": "screen_off", "from": "on"}))
        .unwrap();
    let done = room.lab.base.borrow_mut().done();
    let changes = done.iter().filter(|order| order["order"] != "screen");
    assert!(changes.count() >= 7);
}

#[test]
fn hub_status_and_screen_agree_while_the_first_page_opens() {
    let mut room = Room::new("tools-hub").allow();
    room.lab
        .base
        .borrow_mut()
        .tv
        .found(vec![&lumo_base::settings::general::HUB]);
    room.lab.set("devices/current_input", "Lumo Hub");
    let status = room.tool("tv_status", json!({})).unwrap();
    let input = &room.screen()["input"];
    assert_eq!(status["input"], "lumohub");
    assert_eq!(status["input_name"], "Lumo Hub");
    assert_eq!(status["input"], input["id"]);
    assert_eq!(status["input_name"], input["name"]);
    assert!(input.get("retained").is_none());
    let switch = json!({"input":"hdmi4","from":"lumohub"});
    assert_eq!(
        room.tool("tv_switch_input", switch).unwrap()["after"],
        "hdmi4"
    );
}
