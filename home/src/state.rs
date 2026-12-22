// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV says about itself to anyone in the home network.
//!
//! A phone looks for its TV by the serial number when the address has changed,
//! before it sends its key. The power state is just as open in the original
//! interface. That also gives everyone VIZIO's identifier of the TV and the one
//! for advertising. Lumo leaves both out, and every field that no known client
//! reads.
//!
//! This module does no I/O. The readings come from the TV (`Tv`) for each request.
use crate::remote::POWER;
use crate::settings::picture_modes;
use crate::status::Refusal;
use crate::tv::{Reply, Tv};
use serde_json::{Map, Value, json};

pub const DEVICE: &str = "/state/device/deviceinfo";

/// Answer a request, or return `None` if its path is not about the TV itself.
pub fn answer(tv: &mut impl Tv, method: &str, uri: &str) -> Option<Reply> {
    let (name, kind, label) = match uri {
        POWER => ("power_mode", "T_VALUE_V1", "Power Mode"),
        DEVICE => ("deviceinfo", "T_VIZIO_DEVICE_INFO_V1", "VIZIO Device Info"),
        _ => return None,
    };
    let value = match (method, uri) {
        ("GET", POWER) => tv
            .read("state/device/power_mode")
            .map(|reading| reading.value),
        ("GET", _) => device(tv),
        _ => Err(Refusal::NOT_SUPPORTED),
    };
    let mut fields = Map::new();
    let outcome = value.map(|value| {
        let item = json!([{"CNAME": name, "TYPE": kind, "NAME": label, "VALUE": value}]);
        fields.insert("ITEMS".to_owned(), item);
    });
    Some(Reply::new(uri, outcome, fields))
}

/// Whether the TV is installing new firmware. Only its power keys work then.
pub(crate) fn updating(tv: &mut impl Tv) -> Result<bool, Refusal> {
    Ok(tv.read("uli/is_updating")?.value == 1)
}

fn device(tv: &mut impl Tv) -> Result<Value, Refusal> {
    let mut known = tv.read("system/systemInfo")?.value;
    let mut system = Map::new();
    for name in ["MODEL_NAME", "SERIAL_NUMBER", "VERSION"] {
        if let Some(value) = known.get_mut(name) {
            system.insert(name.to_owned(), value.take());
        }
    }
    Ok(json!({
        "MODEL_NAME": system.get("MODEL_NAME"),
        "SETTINGS_ROOT": "tv_settings",
        "SYSTEM_INFO": system,
        "SYSTEM_PICTURE_MODES": picture_modes(tv),
    }))
}
