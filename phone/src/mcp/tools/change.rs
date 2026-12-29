// SPDX-License-Identifier: GPL-2.0-or-later
//! The tools of an assistant that change something on the TV.
//!
//! Each one ends with what the TV says about itself, and not with what was sent. If the TV
//! or its screen is off, the answer has a `power`, because nobody notices the change then.
use super::look::{all_settings, sound};
use super::{Base, Caller, Failure, MUTE, Outcome, POWER_MODE, VOLUME};
use super::{ask, order, power as now, text};
use crate::inputs;
use crate::state::State;
use serde_json::{Value, json};

const INPUT: &str = "devices/current_input";
/// How much louder one call can make the TV. That is clearly louder, but frightens nobody.
const LOUDER: i64 = 10;
/// How many letters of an assistant's name stand before its message on the screen.
const NAME_IN_MESSAGE: usize = 16;
/// The longest text that the TV asks for, in letters.
pub const LONGEST_TEXT: u64 = 128;

/// The keys of a remote control that no other tool stands for.
pub const KEYS: [&str; 27] = [
    "up",
    "down",
    "left",
    "right",
    "ok",
    "back",
    "exit",
    "menu",
    "home",
    "input",
    "info",
    "picture_mode",
    "play",
    "pause",
    "stop",
    "rewind",
    "forward",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
];

/// Say in an answer that nobody notices the change at the moment.
fn with_power(base: Base, mut answer: Value) -> Outcome {
    let power = now(&ask(base, "screen")?);
    if power != "on" {
        answer["power"] = power.into();
    }
    Ok(answer)
}

pub fn setting(base: Base, _: &Caller, arguments: &Value) -> Outcome {
    let path = text(arguments, "path");
    let find = |all: &[Value]| all.iter().find(|setting| setting["path"] == path).cloned();
    let before = all_settings(base)?;
    let Some(setting) = find(&before) else {
        let text = "The menu has no setting with this path. tv_settings finds it by a word.";
        return Err(Failure::new("not_found", text));
    };
    let [value, from] = ["value", "from"].map(|name| &arguments[name]);
    let set = json!({"order": "set", "path": path, "value": value, "from": from});
    order(base, set).map_err(|mut failure| {
        match failure.code {
            "changed" => failure.text += &format!(" It is {} now.", setting["value"]),
            "invalid_input" => failure.text = values(&setting),
            _ => {}
        }
        failure
    })?;
    let after = all_settings(base)?;
    let present = find(&after).unwrap_or(Value::Null);
    let mut answer = json!({"path": path, "title": setting["title"],
        "before": setting["value"], "after": present["value"]});
    if let Some(obstacle) = present.get("obstacle") {
        answer["obstacle"] = obstacle.clone();
    }
    let others = after.iter().filter_map(|present| {
        let is_it = |old: &&Value| old["path"] == present["path"];
        let old = before.iter().find(is_it)?;
        let (before, after) = (&old["value"], &present["value"]);
        let has_changed = before != after && present["path"] != path;
        has_changed.then(|| json!({"path": old["path"], "before": before, "after": after}))
    });
    let others: Vec<_> = others.collect();
    if !others.is_empty() {
        answer["also"] = others.into();
    }
    with_power(base, answer)
}

/// The values that a setting can have.
fn values(setting: &Value) -> String {
    if let Some(choices) = setting["choices"].as_array() {
        let choices: Vec<_> = choices.iter().map(Value::to_string).collect();
        return format!("It can only be one of {}.", choices.join(", "));
    }
    let [lowest, highest, longest] = ["lowest", "highest", "longest"].map(|name| &setting[name]);
    if longest.is_null() {
        return format!("It can only be a whole number from {lowest} to {highest}.");
    }
    format!("It can only be a name with up to {longest} letters.")
}

pub fn input(base: Base, _: &Caller, arguments: &Value) -> Outcome {
    let [wanted, from] = ["input", "from"].map(|name| text(arguments, name));
    let [value, known] = [wanted, from].map(inputs::printed);
    order(
        base,
        json!({"order": "set", "path": INPUT, "value": value, "from": known}),
    )?;
    let state = if wanted == lumo_line::hub::ID {
        inputs::confirm_hub(base)?
    } else {
        State::ask(base)?
    };
    let screen = ask(base, "screen")?;
    let present = &screen["input"]["id"];
    let input = state.inputs().find(|input| input["id"] == *present);
    let id = present.as_str().unwrap_or_default();
    let answer = json!({"before": from, "after": present, "name": inputs::name(&state, id),
        "connected": input.map(|input| &input["connected"])});
    with_power(base, answer)
}

pub fn volume(base: Base, _: &Caller, arguments: &Value) -> Outcome {
    let [level, from, muted] = ["level", "from", "muted"].map(|name| &arguments[name]);
    if level.is_null() != from.is_null() || level.is_null() && muted.is_null() {
        let text = "Send `level` together with `from`, or `muted`, or all three.";
        return Err(Failure::new("invalid_input", text));
    }
    if let (Some(level), Some(from)) = (level.as_i64(), from.as_i64())
        && level > from + LOUDER
    {
        let highest = from + LOUDER;
        let text = format!("One call makes the TV louder by {LOUDER} at most, to {highest} now.");
        return Err(Failure::new("refused", text));
    }
    let before = sound(&State::ask(base)?);
    if !level.is_null() {
        let set = json!({"order": "set", "path": VOLUME, "value": level, "from": from});
        order(base, set)?;
    }
    if let Some(muted) = muted.as_bool() {
        let value = if muted { "On" } else { "Off" };
        order(base, json!({"order": "set", "path": MUTE, "value": value}))?;
    }
    let after = sound(&State::ask(base)?);
    with_power(base, json!({"before": before, "after": after}))
}

pub fn keys(base: Base, _: &Caller, arguments: &Value) -> Outcome {
    let mut screen = json!({"mark": arguments["seen"]});
    let mut pressed = Vec::new();
    for key in arguments["keys"].as_array().into_iter().flatten() {
        // Each key is for the screen that the one before has left. So nobody else can come
        // between two of them.
        let press = json!({"order": "press", "key": key, "seen": screen["mark"]});
        if let Err(mut failure) = order(base, press) {
            if !pressed.is_empty() {
                let pressed = Value::from(pressed);
                failure.text += &format!(" These keys were pressed before {key}: {pressed}.");
            }
            failure.screen = ask(base, "screen").ok();
            return Err(failure);
        }
        pressed.push(key.clone());
        screen = ask(base, "screen")?;
        if screen["menu"]["opening"] == true {
            // Any other key would keep the page away.
            break;
        }
    }
    Ok(json!({"pressed": pressed, "screen": screen}))
}

pub fn type_text(base: Base, _: &Caller, arguments: &Value) -> Outcome {
    let mut letters = String::new();
    if arguments["replace"] == true {
        // One more than there are letters does nothing, and nobody can read a secret text.
        let longest = ask(base, "screen")?["keyboard"]["longest"].as_u64();
        let longest = longest.unwrap_or(0).min(LONGEST_TEXT);
        letters.extend((0..longest).map(|_| '\u{8}'));
    }
    letters += text(arguments, "text");
    let seen = &arguments["seen"];
    let typed = order(
        base,
        json!({"order": "type", "text": letters, "seen": seen}),
    );
    let screen = ask(base, "screen");
    match typed {
        Ok(_) => Ok(json!({"screen": screen?})),
        Err(mut failure) => {
            failure.screen = screen.ok();
            Err(failure)
        }
    }
}

pub fn power(base: Base, _: &Caller, arguments: &Value) -> Outcome {
    let [to, from] = ["to", "from"].map(|name| text(arguments, name));
    let screen = ask(base, "screen")?;
    let before = now(&screen);
    if before != from {
        let text = format!("It is `{before}` now. Somebody was there first.");
        return Err(Failure::new("changed", text));
    }
    let is_quick = State::ask(base)?.word(POWER_MODE) == Some("Quick Start");
    if to == "off" && from != "off" && !is_quick && arguments["even_without_return"] != true {
        let text = "In Eco Mode the TV has no network while it is off, so only the remote \
                    control or the button on the TV turns it on again. Ask the person. If they \
                    agree, send `even_without_return`, or change system/power_mode to Quick \
                    Start first.";
        return Err(Failure::new("refused", text));
    }
    let mut action = match to {
        "screen_off" => json!({"order": "do", "path": "timers/blank_screen"}),
        key => json!({"order": "press", "key": key}),
    };
    // It counts only if the TV is still as it was a moment ago.
    action["seen"] = screen["mark"].clone();
    order(base, action)?;
    Ok(json!({"before": before, "after": now(&ask(base, "screen")?)}))
}

pub fn message(base: Base, caller: &Caller, arguments: &Value) -> Outcome {
    let name: String = caller.name.chars().take(NAME_IN_MESSAGE).collect();
    let text = format!("{}: {}", name.trim(), text(arguments, "text"));
    order(base, json!({"order": "say", "text": text}))?;
    Ok(json!({"shown": text}))
}
