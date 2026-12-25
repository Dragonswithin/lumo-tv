// SPDX-License-Identifier: GPL-2.0-or-later
//! The settings of the clock. `tv::clock` has the time that they lead to.
use super::{Kind, Scope, Setting, Settings, Usual};
use crate::clock::zones;
use std::time::Duration;

/// Whether the network sets the clock. If not, a person does.
pub static AUTOMATIC_TIME: Setting = Setting {
    path: "system/local_time_settings/automatic_time",
    title: "Automatic Time",
    help: "The TV gets the time over the network. Without this, you set the clock \
           yourself.",
    kind: Kind::Choice(&["Enabled", "Disabled"]),
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

/// The clocks that the TV follows, see `clock::zones`. Nothing can tell the TV where it is,
/// so it has no clock before a person has chosen them.
pub static TIME_ZONE: Setting = Setting {
    path: "system/local_time_settings/timezone",
    title: "Time Zone",
    help: "Where the TV is. The clock appears as soon as this is set.",
    kind: Kind::Choice(&zones::NAMES),
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

/// Its values are those of `clock::Daylight`, in the same order.
pub static DAYLIGHT_SAVINGS: Setting = Setting {
    path: "system/local_time_settings/daylight_savings_time",
    title: "Daylight Savings Time",
    help: "With Auto, the clock changes on the same days as all others in the time zone.",
    kind: Kind::Choice(&["Auto", "On", "Off"]),
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

pub static TIME_FORMAT: Setting = Setting {
    path: "system/local_time_settings/time_format",
    title: "Time Format",
    help: "How the TV shows the time, such as 7:25 PM or 19:25.",
    kind: Kind::Choice(&["12 hour", "24 hour"]),
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

pub static ALL: [&Setting; 4] = [&AUTOMATIC_TIME, &TIME_ZONE, &DAYLIGHT_SAVINGS, &TIME_FORMAT];

/// The line with the time that the TV has noted, in seconds since the beginning of 1970.
const NOTED: &str = "last_time";

impl Settings {
    /// A time that was right once. After a power cut, a person who sets the clock begins
    /// there.
    pub fn noted_time(&self) -> Option<Duration> {
        let seconds = self.lines.get(NOTED)?.parse().ok()?;
        Some(Duration::from_secs(seconds))
    }

    pub fn note_time(&mut self, time: Duration) {
        self.lines.insert(NOTED.into(), time.as_secs().to_string());
    }
}
