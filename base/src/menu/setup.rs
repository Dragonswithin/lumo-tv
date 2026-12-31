// SPDX-License-Identifier: GPL-2.0-or-later
//! The page Add a Phone: how a phone with Lumo Remote gets its key for this TV.
//!
//! It is below Phones, and it is the first page of a new TV. There it stands alone, so that the
//! three buttons on the TV are enough, and it has one more row that closes it.
//!
//! With the feature `bluetooth-setup`, opening the page shows a code to scan. `code` has the rows
//! for that. Without a code, a phone in the same network asks the TV for a number: `tv::pin`
//! shows it over whatever is on the screen, so this page only says how, and leads to the
//! network. Nothing here has a setting or a key, and choosing a row never turns a program on.
#[cfg(feature = "bluetooth-setup")]
use super::code::CodeRow;
use super::{Entry, Menu, Place, visit::runs};
use crate::language::say;
#[cfg(feature = "bluetooth-setup")]
use crate::settings::general::BLUETOOTH;
use crate::settings::general::NETWORK;
use crate::tv::Tv;
use crate::view::Value;
use std::time::Instant;

impl Menu {
    /// At first use the page stands alone. Back goes straight to the input.
    pub(crate) fn first_phone(now: Instant) -> Self {
        Self {
            pages: vec![(Place::AddPhone { first: true }, Some(0))],
            until: now + super::TYPING_STAYS,
            ..Self::open(now)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum SetupRow {
    /// For a phone that cannot scan.
    Number,
    /// Says why there is no code. Only the first page has it.
    Bluetooth,
    Later,
}

/// There is no code in a release.
#[cfg(not(feature = "bluetooth-setup"))]
const NO_CODE: &str =
    "Bluetooth pairing is available only in the virtual setup. Use Wi-Fi or Ethernet on this TV.";
#[cfg(feature = "bluetooth-setup")]
const NO_CODE: &str = "Bluetooth isn’t installed on this TV.";

#[cfg(not(feature = "bluetooth-setup"))]
const NUMBER: &str = "Put the TV on your phone’s network here. Then choose it in Lumo Remote and type the number that it shows.";
#[cfg(feature = "bluetooth-setup")]
const NUMBER: &str = "Can’t scan? Put the TV on your phone’s network here. Then choose it in Lumo Remote and type the number it shows.";

impl SetupRow {
    #[cfg_attr(
        not(feature = "bluetooth-setup"),
        expect(unused_variables, reason = "only a code depends on what the TV has")
    )]
    pub(super) fn entries(first: bool, tv: &Tv) -> Vec<Entry> {
        let later = first.then_some(Self::Later);
        #[cfg(feature = "bluetooth-setup")]
        if tv.parts().contains(&&BLUETOOTH) {
            let mut rows = CodeRow::entries(tv);
            if !CodeRow::is_alone(tv) {
                let others = std::iter::once(Self::Number).chain(later);
                rows.extend(others.map(Entry::Setup));
            }
            return rows;
        }
        let bluetooth = first.then_some(Self::Bluetooth);
        let rows = std::iter::once(Self::Number).chain(bluetooth).chain(later);
        rows.map(Entry::Setup).collect()
    }

    pub(super) fn row(self, tv: &Tv) -> (String, Value) {
        let (title, value) = match self {
            Self::Number => {
                let network = if runs(&NETWORK, tv) { "Wi-Fi" } else { "Off" };
                ("Use a Number", Value::Page(say(network).into()))
            }
            #[cfg(feature = "bluetooth-setup")]
            Self::Bluetooth => ("Bluetooth", Value::Fact(String::new())),
            #[cfg(not(feature = "bluetooth-setup"))]
            Self::Bluetooth => ("Bluetooth", Value::Fact(say("Virtual only").into())),
            Self::Later => ("Not Now", Value::Action),
        };
        (say(title).into(), value)
    }

    pub(super) fn obstacle(self, tv: &Tv) -> Option<&'static str> {
        match self {
            Self::Number if !tv.parts().contains(&&NETWORK) => {
                Some("Network is missing. The TV inputs still work.")
            }
            Self::Bluetooth => Some(NO_CODE),
            _ => None,
        }
    }

    pub(super) fn help(self, tv: &Tv) -> &'static str {
        match self {
            Self::Number if !runs(&NETWORK, tv) => "Open Network to turn it on. Then choose Wi-Fi.",
            Self::Number => NUMBER,
            Self::Bluetooth => NO_CODE,
            Self::Later => "Closes this page. You find it again under System and Phones.",
        }
    }

    pub(super) fn choose(self, menu: &mut Menu, tv: &mut Tv, now: Instant) {
        // The same page that the program for the network offers in its own list.
        let place = match self {
            Self::Number if !runs(&NETWORK, tv) => Place::Part(&NETWORK),
            Self::Number => Place::Guest(tv.guests_mut().number(&NETWORK, "wifi", now)),
            Self::Bluetooth | Self::Later => return,
        };
        menu.show(place, tv, now);
    }
}
