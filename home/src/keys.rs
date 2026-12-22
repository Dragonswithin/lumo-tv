// SPDX-License-Identifier: GPL-2.0-or-later
//! The keys of a remote control, as a paired phone presses them.
//!
//! A request has a list of keys. Each has the number of a set, a code within that
//! set, and whether the key goes down, up or both. `answer` hands the list to the
//! TV (`Tv`) as a whole or not at all, so that a text never arrives with a gap.
//! The original interface leaves out keys that it does not know and reports
//! success. While the TV updates its firmware, only its power keys work.
//!
//! Lumo's own pages take their keys first (`navigation` in remote.rs). Everything
//! that they leave comes here. This module does no I/O and does not know who is
//! asking. The caller must have checked the phone's pairing, and must not log a
//! request, because a typed text can be a password.
use crate::remote::KEYS;
use crate::state::updating;
use crate::status::Refusal;
use crate::tv::{Reply, Tv};
use serde_json::{Map, Value, json};

/// The set of the keys for power off, power on and the other way round.
const POWER: u64 = 11;
const ACTIONS: [&str; 3] = ["KEYDOWN", "KEYUP", "KEYPRESS"];

/// Answer a request, or return `None` if its path is not about keys.
pub fn answer(tv: &mut impl Tv, method: &str, uri: &str, body: &[u8]) -> Option<Reply> {
    if uri != KEYS {
        return None;
    }
    let outcome = match (method, serde_json::from_slice(body)) {
        ("PUT", Ok(body)) => press(tv, &body),
        ("PUT", Err(_)) => return Some(Reply::unreadable(uri)),
        _ => Err(Refusal::NOT_SUPPORTED),
    };
    Some(Reply::new(uri, outcome, Map::new()))
}

fn press(tv: &mut impl Tv, body: &Value) -> Result<(), Refusal> {
    let list = given(body, "KEYLIST")?.as_array();
    let list = list.filter(|list| !list.is_empty());
    let keys = list.ok_or(Refusal::NOT_SUPPORTED)?.iter().map(key);
    let keys = keys.collect::<Result<Vec<_>, _>>()?;
    let power = |key: &(u64, u64, &str)| key.0 == POWER && key.1 < 2;
    if !keys.iter().all(power) && updating(tv)? {
        return Err(Refusal::BLOCKED);
    }
    let keys = keys
        .into_iter()
        .map(|(set, code, action)| json!({"CODESET": set, "CODE": code, "ACTION": action}));
    tv.press(&keys.collect())
}

fn given<'a>(object: &'a Value, name: &str) -> Result<&'a Value, Refusal> {
    let found = object.get(name).filter(|value| !value.is_null());
    found.ok_or(Refusal::INVALID_PARAMETER)
}

/// Whether the TV has a key.
fn known(set: u64, code: u64) -> bool {
    match set {
        // Text by its ASCII codes. 8 deletes a letter.
        0 => matches!(code, 8..=9 | 32..=127),
        // Playback: forward, back, pause, play and others.
        2 => matches!(code, 0..=4 | 9..=11),
        // Directions and OK.
        3 => code <= 8,
        // Back, Exit, Info, Menu, Home and others.
        4 => matches!(code, 0..=1 | 3..=4 | 6 | 8 | 15..=17),
        // Volume down and up, then mute off, on and the other way round.
        5 => code <= 4,
        // Picture mode and size.
        6 => matches!(code, 0 | 2),
        // Inputs.
        7 => matches!(code, 1 | 3 | 5),
        // Channel down, up and the last one.
        8 | POWER => code <= 2,
        1 | 9 => code <= 3,
        12 => code == 7,
        13 => code == 1,
        _ => false,
    }
}

/// The set, the code and the action of a key that the TV has.
fn key(key: &Value) -> Result<(u64, u64, &str), Refusal> {
    let (set, code) = (given(key, "CODESET")?, given(key, "CODE")?);
    let action = given(key, "ACTION")?.as_str();
    let found = set.as_u64().zip(code.as_u64()).zip(action);
    let ((set, code), action) = found.ok_or(Refusal::NOT_SUPPORTED)?;
    if !known(set, code) || !ACTIONS.contains(&action) {
        return Err(Refusal::NOT_SUPPORTED);
    }
    Ok((set, code, action))
}
