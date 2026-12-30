// SPDX-License-Identifier: GPL-2.0-or-later
//! The keys of a remote control, as phones press them.
//!
//! A request has a list of keys. Each one has the number of a set, a code in that set, and
//! whether the key goes down, up or both. Set 0 is for text. Either the TV knows all keys
//! of a list, or it does nothing at all, so a text never arrives with a gap.
//!
//! The keys are those that known remotes send: Lumo Remote, Lumo CLI and Home Assistant.
//! CC opens the active Player's track list. Keys without a current use succeed
//! and do nothing, because the remote has the button and would show a fault otherwise. Those
//! for channels go through the inputs, like the ones on the TV's own remote control.
//!
//! Nobody may write a request into a log, because a typed text can be a passphrase.
use crate::program::{Failure, Program};
use crate::reply::Refusal;
use serde_json::{Value, json};

pub const PATH: &str = "/key_command/";
const BACKSPACE: u64 = 8;

#[derive(Clone, Copy)]
enum Key {
    /// A key of the base, by the name that it has there.
    Named(&'static str),
    Letter(char),
    /// Off or on, no matter what it was before.
    Mute(bool),
    Captions,
    Useless,
}

fn find(set: u64, code: u64) -> Option<Key> {
    let name = match (set, code) {
        (0, BACKSPACE | 0x20..=0x7e) => return Some(Key::Letter(code as u8 as char)),
        (2, 0) => "forward",
        (2, 1) => "rewind",
        (2, 2) => "pause",
        (2, 3) => "play",
        (3, 0) => "down",
        (3, 1) => "left",
        (3, 2) => "ok",
        (3, 7) => "right",
        (3, 8) => "up",
        (4, 0) => "back",
        (4, 3) => "exit",
        (4, 6) => "info",
        (4, 8) => "menu",
        (4, 15) => "home",
        (5, 0) => "quieter",
        (5, 1) => "louder",
        (5, 2 | 3) => return Some(Key::Mute(code == 3)),
        (5, 4) => "mute",
        (6, 0) => "picture_mode",
        (6, 2) => "size",
        (7, 1) => "input",
        (8, 0) => "channel_down",
        (8, 1) => "channel_up",
        (8, 2) => "last",
        (11, 0) => "off",
        // The first one is what Lumo Remote sends to end Screen Off.
        (9, 0) | (11, 1) => "on",
        (11, 2) => "power",
        // The tuner key has no function on this model.
        (0, 9) => return Some(Key::Useless),
        (4, 4) => return Some(Key::Captions),
        _ => return None,
    };
    Some(Key::Named(name))
}

fn given<'a>(key: &'a Value, name: &str) -> Result<&'a Value, Refusal> {
    let field = key.get(name).filter(|value| !value.is_null());
    field.ok_or(Refusal::INVALID_PARAMETER)
}

/// A key, and the order for the base that goes with what happens to it.
fn read(key: &Value) -> Result<(Key, &'static str), Refusal> {
    let (set, code) = (given(key, "CODESET")?, given(key, "CODE")?);
    let order = match given(key, "ACTION")?.as_str() {
        Some("KEYPRESS") => "press",
        Some("KEYDOWN") => "hold",
        Some("KEYUP") => "release",
        _ => return Err(Refusal::NOT_SUPPORTED),
    };
    let numbers = set.as_u64().zip(code.as_u64());
    let key = numbers.and_then(|(set, code)| find(set, code));
    Ok((key.ok_or(Refusal::NOT_SUPPORTED)?, order))
}

/// Press the keys of a request, one after the other.
pub fn press(base: &mut dyn Program, body: &Value, received: Option<u64>) -> Result<(), Refusal> {
    let list = given(body, "KEYLIST")?.as_array();
    let list = list.filter(|list| !list.is_empty());
    let keys = list.ok_or(Refusal::NOT_SUPPORTED)?.iter().map(read);
    let keys = keys.collect::<Result<Vec<_>, _>>()?;
    let mut text = String::new();
    for (key, order) in keys {
        if let Key::Letter(letter) = key {
            text.extend((order != "release").then_some(letter));
            continue;
        }
        write(base, &std::mem::take(&mut text))?;
        match key {
            Key::Named(name) => {
                let mut command = json!({"order": order, "key": name});
                if order == "press"
                    && let Some(at) = received
                {
                    command["controller_at"] = Value::String(at.to_string());
                }
                base.ask(&command)?
            }
            Key::Captions if order != "release" => {
                let state = crate::state::State::ask(base)?;
                let Some(movie) = state.caption_movie() else {
                    continue;
                };
                base.ask(
                    &json!({"order":"do","path":lumo_line::player::CHOOSE_CAPTIONS,"value":movie}),
                )?
            }
            Key::Mute(on) if order != "release" => {
                let word = if on { "On" } else { "Off" };
                base.ask(&json!({"order": "set", "path": "audio/mute", "value": word}))?
            }
            _ => continue,
        };
    }
    write(base, &text)
}

/// Write into the text that the TV asks for. If it does not ask for any, only the digits
/// mean something, because a remote control has a key for each of them.
fn write(base: &mut dyn Program, text: &str) -> Result<(), Refusal> {
    if text.is_empty() {
        return Ok(());
    }
    match base.ask(&json!({"order": "type", "text": text})) {
        Err(Failure::Refused(_)) => {}
        answer => return answer.map(drop).map_err(Into::into),
    }
    for digit in text.chars().filter(char::is_ascii_digit) {
        base.ask(&json!({"order": "press", "key": digit}))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
