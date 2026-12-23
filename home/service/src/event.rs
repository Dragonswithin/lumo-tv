// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV tells its manager without being asked.
//!
//! An event is a path of the TV's settings service with a new value. Lumo keeps no
//! copy of any value, so most events only mean that something has to be read again,
//! or nothing at all. The same goes for the keys that the TV has already used itself.
//! The TV also hands over what it leaves to its manager: the Home
//! key of its own remote, and an app to open. That comes from the button of an app, or
//! from the TV itself when SmartCast becomes its input.
//!
//! The TV writes most events as JSON. A few have a comma after their last value, which
//! JSON does not allow. The one about its power is among them.
use crate::television::POWER;
use serde_json::Value;

/// The set and the code of the Home key.
const HOME: (u64, u64) = (4, 15);
/// The same for the keys that can change a setting in the TV's own menu: Left, OK and Right.
const CHANGES: [(u64, u64); 3] = [(3, 1), (3, 2), (3, 7)];

#[derive(Debug, PartialEq)]
pub enum Event {
    /// The Home key of the TV's own remote.
    Home,
    /// A list of other keys, which the TV takes back as it is (`Host::give_back`).
    Keys(Value),
    /// The TV wants this app open, in the form of a phone's request.
    Open(Value),
    /// The input or the app on the screen may have changed, or the list of inputs.
    Screen,
    /// The TV has been turned on, or off.
    Power(bool),
    /// The TV has opened a menu of its own, which it draws below Lumo Home, or closed it.
    Menu(bool),
    /// The picture may change now. The TV goes to another picture mode, whoever has chosen
    /// it, or someone has pressed a key that can change a setting in the TV's own menu. The
    /// TV does not say more about the second one. The key may come from a phone as well.
    Picture,
    /// Events were lost, so everything has to be read again.
    Missed,
}

/// The text without the comma after its last value.
fn tidy(text: &[u8]) -> Option<Vec<u8>> {
    let inside = text.trim_ascii_end().strip_suffix(b"}")?;
    let values = inside.trim_ascii_end().strip_suffix(b",")?;
    Some([values, b"}"].concat())
}

impl Event {
    /// Returns `None` for an event that Lumo has no use for.
    pub fn read(text: &[u8]) -> Option<Self> {
        let event: Value = serde_json::from_slice(text)
            .or_else(|error| serde_json::from_slice(&tidy(text).ok_or(error)?))
            .ok()?;
        let value = &event["VALUE"];
        let code = |key: &Value| key["CODESET"].as_u64().zip(key["CODE"].as_u64());
        Some(match event["URI"].as_str()? {
            "key_command" => {
                let keys = value["KEYLIST"]
                    .as_array()
                    .filter(|keys| !keys.is_empty())?;
                match keys.iter().find(|key| code(key) == Some(HOME)) {
                    // One press may come as two events. The first one counts.
                    Some(key) if key["ACTION"] == "KEYUP" => return None,
                    Some(_) => Self::Home,
                    None => Self::Keys(value["KEYLIST"].clone()),
                }
            }
            "app/launch" => Self::Open(value.clone()),
            "system/input/current_input" | "system/input/list" | "app/current" => Self::Screen,
            // 0 is the standby of Quick Start, and 2 the way into Eco Mode.
            POWER => Self::Power(*value == 1),
            "system_menu/enabled" => Self::Menu(*value == 1),
            "tv_settings/picture/picture_mode" => Self::Picture,
            "ir_command" if CHANGES.contains(&code(&value["KEY"])?) => Self::Picture,
            _ => return None,
        })
    }
}
