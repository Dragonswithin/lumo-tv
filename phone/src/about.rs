// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV says about itself to anyone in the home network.
//!
//! A phone has to find its TV before it can send its key, and it asks whether the TV is on.
//! There is nothing more here than known programs read.
use crate::device::{Device, MODEL};
use crate::program::Program;
use crate::reply::{Fields, Refusal};
use crate::settings::table::{ROOT, table};
use crate::state::State;
use serde_json::{Value, json};

pub const DEVICE: &str = "/state/device/deviceinfo";
pub const POWER: &str = "/state/device/power_mode";

pub fn device(device: &Device) -> Fields {
    let value = json!({
        "MODEL_NAME": MODEL,
        "SETTINGS_ROOT": ROOT,
        "SYSTEM_INFO": {
            "MODEL_NAME": MODEL,
            "SERIAL_NUMBER": device.serial,
            "VERSION": device.version,
        },
        "SYSTEM_PICTURE_MODES": table().picture_modes(),
    });
    item(
        ["deviceinfo", "T_VIZIO_DEVICE_INFO_V1", "About This TV"],
        value,
    )
}

/// Whether the TV is on: 1 or 0.
pub fn power(base: &mut dyn Program) -> Result<Fields, Refusal> {
    let power = u8::from(State::ask(base)?.is_on());
    Ok(item(
        ["power_mode", "T_VALUE_V1", "Power Mode"],
        power.into(),
    ))
}

fn item([name, kind, label]: [&str; 3], value: Value) -> Fields {
    let item = json!([{"CNAME": name, "TYPE": kind, "NAME": label, "VALUE": value}]);
    Fields::from_iter([("ITEMS".into(), item)])
}
