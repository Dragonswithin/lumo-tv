// SPDX-License-Identifier: GPL-2.0-or-later
//! The settings of the whole TV.
//!
//! `SLEEP_TIMER` and `MUTE` count for one evening. `tv::Tv` has their values, and there
//! is no line for them.
use super::{Kind, Scope, Setting, Usual};

/// The input to begin with. It is the last one that somebody chose. The words are those of
/// `Input`, in the order of its numbers.
pub static CURRENT_INPUT: Setting = Setting {
    path: "devices/current_input",
    title: "Current Input",
    help: "",
    kind: Kind::Choice(&[
        "HDMI-1",
        "HDMI-2",
        "HDMI-3",
        "HDMI-4",
        "HDMI-5",
        "Chromecast",
    ]),
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

pub static VOLUME: Setting = Setting {
    path: "audio/volume",
    title: "Volume",
    help: "How loud the speakers of the TV are.",
    kind: Kind::Level(0, 100),
    scope: Scope::Tv,
    usual: Usual::Value(20),
};

pub static MUTE: Setting = Setting {
    path: "audio/mute",
    title: "Mute",
    help: "Silences the speakers of the TV.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

pub static VOLUME_CONTROL_DISPLAY: Setting = Setting {
    path: "audio/volume_control_display",
    title: "Volume Control Display",
    help: "Shows the volume on the screen while it changes. Without the speakers of the \
           TV, it can be off.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(1),
};

pub static SLEEP_TIMER: Setting = Setting {
    path: "timers/sleep_timer",
    title: "Sleep Timer",
    help: "Turns the TV off after this time. A message comes one minute before.",
    kind: Kind::Choice(&[
        "Off",
        "30 minutes",
        "60 minutes",
        "90 minutes",
        "120 minutes",
        "180 minutes",
    ]),
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

pub static AUTO_POWER_OFF: Setting = Setting {
    path: "timers/auto_power_off_timer",
    title: "Auto Power Off",
    help: "Turns the TV off when its input has had no picture for this long. A message \
           comes one minute before.",
    kind: Kind::Choice(&["10 minutes", "Off"]),
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

pub static POWER_MODE: Setting = Setting {
    path: "system/power_mode",
    title: "Power Mode",
    help: "With Quick Start the TV is on at once, and a phone can turn it on. Eco Mode \
           needs the least power.",
    kind: Kind::Choice(&["Eco Mode", "Quick Start"]),
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

pub static POWER_INDICATOR: Setting = Setting {
    path: "system/reset_and_admin/power_indicator",
    title: "Power Indicator",
    help: "The light on the front stays on while the TV is on.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(0),
};

/// Which of its two cards a socket shows, see `Input::has_full_color`.
pub static FULL_COLOR: Setting = Setting {
    path: "devices/*/hdmi_color",
    title: "Full UHD Color",
    help: "The device may send finer colors in 4K. If it shows no picture then, turn this \
           off again.",
    kind: Kind::Switch,
    scope: Scope::Input,
    usual: Usual::Value(0),
};

/// Whether an input is in the list of all inputs. The one in use always is.
pub static HIDE_INPUT: Setting = Setting {
    path: "devices/*/hide_input",
    title: "Hide From Input List",
    help: "A hidden input is not in the list that the Input key opens.",
    kind: Kind::Choice(&["Visible", "Hidden"]),
    scope: Scope::Input,
    usual: Usual::Value(0),
};

/// Whether the program for the network runs, see `parts`.
pub static NETWORK: Setting = Setting {
    path: "lumo/network",
    title: "Network",
    help: "Connects the TV to the home network. The inputs work without it.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(1),
};

/// Whether the program for the phones runs, see `parts`.
pub static PHONE_CONTROL: Setting = Setting {
    path: "lumo/phone_control",
    title: "Phone Control",
    help: "Lets phones and home automation in the home network control the TV.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(1),
};

/// The page of Lumo's own login, see `lumo_start::login`. That program does not need this one, so
/// it has its switch itself. This one is always on and in no list, and only names the page.
pub static ROOT_ACCESS: Setting = Setting {
    path: "lumo/root_access",
    title: "Root Access",
    help: "Which computers can log in to this TV over the network.",
    kind: Kind::Switch,
    scope: Scope::Tv,
    usual: Usual::Value(1),
};

pub static ALL: [&Setting; 12] = [
    &CURRENT_INPUT,
    &VOLUME,
    &MUTE,
    &VOLUME_CONTROL_DISPLAY,
    &SLEEP_TIMER,
    &AUTO_POWER_OFF,
    &POWER_MODE,
    &POWER_INDICATOR,
    &FULL_COLOR,
    &HIDE_INPUT,
    &NETWORK,
    &PHONE_CONTROL,
];
