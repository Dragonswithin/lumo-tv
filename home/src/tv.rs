// SPDX-License-Identifier: GPL-2.0-or-later
//! The connection to the TV's own settings service, and what a phone gets back.
//!
//! The service is part of the TV's main program. It has a value for each path,
//! such as `tv_settings/audio/volume` or `state/device/power_mode`, and it takes
//! the keys of a remote control. settings.rs, keys.rs, state.rs and apps.rs decide
//! what a phone may ask of it. An implementation of `Tv` carries that out, one call
//! after the other. Paired phones, program versions and the TV's advertising number
//! are the manager's own business, so for them it answers itself. The list of apps is
//! a file on the TV. Nothing here does any I/O.
use crate::apps::List;
use crate::status::Refusal;
use serde_json::{Map, Value};

/// The TV's list of its inputs.
pub(crate) const INPUTS: &str = "system/input/list";

/// What the picture of the input in use is like. `FULL_COLOR` is true if its signal has a
/// color of its own for each pixel, as many PCs send it (RGB or 4:4:4). `COMPUTER` is true
/// in the picture mode of that name and in the owner's modes that were made from it.
///
/// The TV's service has no such path. The manager finds this out in another way
/// (home/service/src/color.rs). Without an answer nothing is locked because of it.
pub const COLOR: &str = "lumo/color";

/// The input in use, by the TV's list. The TV can also be asked for the current input
/// alone, but that answer is often wrong. It is "unknown" once the TV has slept, until
/// the next change, and it is still the old input when an app has just opened.
pub(crate) fn selected(inputs: &Value) -> Option<&Value> {
    let mut rows = inputs.as_array().into_iter().flatten();
    rows.find(|row| row["SELECTED"] == true)
}

pub trait Tv {
    fn read(&mut self, path: &str) -> Result<Reading, Refusal>;
    /// `kind` is the type that the TV expects, like `T_LIST_V1`.
    fn write(&mut self, path: &str, kind: &str, value: &Value) -> Result<(), Refusal>;
    /// Press keys, in the form that keys.rs has made for the TV.
    fn press(&mut self, keys: &Value) -> Result<(), Refusal>;
    /// The TV's list of apps, as it is now.
    fn apps(&mut self) -> List;
}

/// One value of the TV, with its choices where only the TV knows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub value: Value,
    pub choices: Vec<String>,
}

impl From<Value> for Reading {
    fn from(value: Value) -> Self {
        Self {
            value,
            choices: Vec::new(),
        }
    }
}

impl Reading {
    /// The TV's answer to a read: a status number, and a value if it is 0.
    pub fn parse(reply: &Value) -> Result<Self, Refusal> {
        match reply.get("SUCCESS").map_or(Some(0), Value::as_i64) {
            Some(0) => {}
            other => return Err(Refusal::from_code(other.unwrap_or(-1))),
        }
        let words = reply["ELEMENTS"].as_array().into_iter().flatten();
        Ok(Self {
            value: reply.get("VALUE").ok_or(Refusal::FAILURE)?.clone(),
            choices: words
                .filter_map(|word| Some(word.as_str()?.to_owned()))
                .collect(),
        })
    }
}

/// A complete answer for a phone. It names the path that was asked for.
#[derive(Debug, PartialEq)]
pub struct Reply {
    /// The HTTP status. Refusals of the interface itself still have 200.
    pub code: u16,
    pub body: Value,
}

impl Reply {
    /// The outcome of a request, and the fields that go with it.
    pub fn new(path: &str, outcome: Result<(), Refusal>, mut fields: Map<String, Value>) -> Self {
        let status = outcome.err().unwrap_or(Refusal::SUCCESS).words();
        fields.insert("URI".to_owned(), path.into());
        fields.insert("STATUS".to_owned(), status);
        Self {
            code: 200,
            body: fields.into(),
        }
    }

    /// The phone sent a body that is not JSON.
    pub fn unreadable(path: &str) -> Self {
        Self {
            code: 400,
            ..Self::new(path, Err(Refusal::INVALID_PARAMETER), Map::new())
        }
    }
}
