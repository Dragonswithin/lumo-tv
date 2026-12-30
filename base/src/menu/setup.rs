// SPDX-License-Identifier: GPL-2.0-or-later
//! On the TV itself, either before the first phone or after losing one.
//! These are shortcuts into the installed programs. No settings or keys
//! are copied here, and choosing a route never turns a service on. The page behind
//! Bluetooth is `code`. No release has it, see the feature `bluetooth-setup`.
use super::{Entry, Menu, Place, visit::runs};
use crate::language::say;
use crate::settings::general::{NETWORK, PHONE_CONTROL};
use crate::tv::Tv;
use crate::view::Value;
use std::time::Instant;

impl Menu {
    /// At first use the page stands alone. Back goes straight to the input.
    pub(crate) fn first_phone(now: Instant) -> Self {
        Self {
            pages: vec![(Place::Setup, Some(0))],
            until: now + super::TYPING_STAYS,
            ..Self::open(now)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum SetupRow {
    Wifi,
    Bluetooth,
    Pair,
    Lost,
    Later,
}

impl SetupRow {
    pub(super) fn entries() -> Vec<Entry> {
        [
            Self::Wifi,
            Self::Bluetooth,
            Self::Pair,
            Self::Lost,
            Self::Later,
        ]
        .map(Entry::Setup)
        .to_vec()
    }

    pub(super) fn row(self, tv: &Tv) -> (String, Value) {
        let page = |word: &str| Value::Page(word.into());
        let (title, value) = match self {
            Self::Wifi => (
                "Wi-Fi",
                page(if runs(&NETWORK, tv) { "" } else { say("Off") }),
            ),
            #[cfg(feature = "bluetooth-setup")]
            Self::Bluetooth => ("Bluetooth", page("")),
            #[cfg(not(feature = "bluetooth-setup"))]
            Self::Bluetooth => ("Bluetooth", Value::Fact(say("Virtual only").into())),
            Self::Pair => (
                "Pair a Phone",
                if runs(&PHONE_CONTROL, tv) {
                    Value::Page(tv.own_name())
                } else {
                    page(say("Off"))
                },
            ),
            Self::Lost => ("Lost Phone", page("")),
            Self::Later => ("Not Now", Value::Action),
        };
        (say(title).into(), value)
    }

    pub(super) fn obstacle(self, tv: &Tv) -> Option<&'static str> {
        match self {
            #[cfg(feature = "bluetooth-setup")]
            Self::Bluetooth if !tv.parts().contains(&&PHONE_CONTROL) => {
                Some("Phone Control is not on this TV.")
            }
            #[cfg(feature = "bluetooth-setup")]
            Self::Bluetooth if !tv.parts().contains(&&crate::settings::general::BLUETOOTH) => {
                Some("Bluetooth isn’t installed on this TV.")
            }
            #[cfg(feature = "bluetooth-setup")]
            Self::Bluetooth if !tv.setup_possible() => {
                Some("Phone Control is off. Turn it on under System first.")
            }
            #[cfg(feature = "bluetooth-setup")]
            Self::Bluetooth => None,
            #[cfg(not(feature = "bluetooth-setup"))]
            Self::Bluetooth => Some(
                "Bluetooth pairing is available only in the virtual setup. Use Wi-Fi or Ethernet on this TV.",
            ),
            Self::Wifi | Self::Pair | Self::Lost if !tv.parts().contains(&&NETWORK) => {
                Some("Network is missing. The TV inputs still work.")
            }
            Self::Pair | Self::Lost if !tv.parts().contains(&&PHONE_CONTROL) => {
                Some("Phone Control is not on this TV.")
            }
            Self::Pair | Self::Lost if tv.value(&NETWORK) == 0 => {
                Some("Phones reach the TV over the network, which is off.")
            }
            Self::Lost if !runs(&PHONE_CONTROL, tv) => {
                Some("Open Pair a Phone to turn on Phone Control first.")
            }
            Self::Pair | Self::Lost => tv.obstacle(&PHONE_CONTROL),
            _ => None,
        }
    }

    pub(super) fn help(self, tv: &Tv) -> &'static str {
        match self {
            Self::Wifi if !runs(&NETWORK, tv) => "Open Network to turn it on. Then choose Wi-Fi.",
            Self::Wifi => {
                "Join the same network as your phone. Already connected by cable or Wi-Fi? Choose Pair a Phone."
            }
            #[cfg(feature = "bluetooth-setup")]
            Self::Bluetooth => "No Wi-Fi? Your phone can scan a code on the TV instead.",
            #[cfg(not(feature = "bluetooth-setup"))]
            Self::Bluetooth => {
                "Bluetooth pairing is available only in the virtual setup. Use Wi-Fi or Ethernet on this TV."
            }
            Self::Pair if !runs(&PHONE_CONTROL, tv) => "Open Phone Control to turn it on.",
            Self::Pair => {
                "Choose this TV in Lumo Remote. Type the number shown here into your phone."
            }
            Self::Lost => {
                "Choose the lost phone and confirm Remove. Come back here to pair another phone."
            }
            Self::Later => "Close setup. You can open it again under System.",
        }
    }

    pub(super) fn choose(self, menu: &mut Menu, tv: &mut Tv, now: Instant) {
        // The same page IDs the two programs offer in their main menus.
        let place = match self {
            Self::Wifi if !runs(&NETWORK, tv) => Place::Part(&NETWORK),
            Self::Wifi => Place::Guest(tv.guests_mut().number(&NETWORK, "wifi", now)),
            Self::Lost => Place::Guest(tv.guests_mut().number(&PHONE_CONTROL, "devices", now)),
            Self::Pair => Place::Part(&PHONE_CONTROL),
            #[cfg(feature = "bluetooth-setup")]
            Self::Bluetooth => Place::Code,
            #[cfg(not(feature = "bluetooth-setup"))]
            Self::Bluetooth => return,
            Self::Later => return,
        };
        menu.show(place, tv, now);
    }
}
