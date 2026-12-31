// SPDX-License-Identifier: GPL-2.0-or-later
//! Only the TV can show pairing prompts. The private worker owns the bonds.
use super::Tv;
use crate::settings::general::{BLUETOOTH, CONTROL_WITHOUT_WIFI, PHONE_CONTROL};
use lumo_line::radio::{Command, Link, News, SAVED, State};
use std::fmt;

/// This belongs to the open menu, not a particular worker. A worker
/// restart must neither forget an interruption nor repeat the search.
#[derive(Clone, Copy, Default, PartialEq)]
enum Search {
    #[default]
    Idle,
    Active,
    Interrupted,
}

#[derive(Clone, Default)]
pub(super) struct Panel {
    search: Search,
    state: Option<State>,
    passkey: Option<u32>,
    legacy: Option<u8>,
    commands: Vec<Command>,
    pub(super) totals: Option<std::sync::Arc<crate::hid::radio::Totals>>,
    open: bool,
    unavailable: bool,
    pub(super) address: Option<[u8; 6]>,
}

impl Panel {
    // Keep the worker's identity through quick start. Pairing prompts,
    // pending actions and visit state always end with the page.
    pub(super) fn after_sleep(&self) -> Self {
        Self {
            address: self.address,
            totals: self.totals.clone(),
            state: self.state.clone(),
            ..Self::default()
        }
    }
}

impl fmt::Debug for Panel {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("Bluetooth")
    }
}

impl Tv {
    pub(crate) fn radio_enabled(&self) -> bool {
        self.parts.contains(&&BLUETOOTH) && self.value(&BLUETOOTH) != 0
    }

    pub(crate) fn input_totals(&mut self, totals: std::sync::Arc<crate::hid::radio::Totals>) {
        self.radio.totals = Some(totals);
    }

    pub(super) fn input_counts(&self) -> lumo_line::json::Value {
        self.radio
            .totals
            .as_ref()
            .map_or(lumo_line::json::Value::Nothing, |t| t.read())
    }

    pub(super) fn remote_requested(&self) -> bool {
        self.parts.contains(&&BLUETOOTH)
            && self.parts.contains(&&PHONE_CONTROL)
            && self.value(&CONTROL_WITHOUT_WIFI) != 0
    }

    pub(crate) fn remote_enabled(&self) -> bool {
        self.remote_requested() && self.value(&PHONE_CONTROL) != 0
    }

    /// Whether phones reach the TV over Bluetooth now. A first pairing needs that before
    /// anybody has saved the choice, so only the radio may ask this.
    pub(crate) fn remote_wanted(&self) -> bool {
        #[cfg(feature = "bluetooth-setup")]
        if self.setup_holds_radio() {
            return true;
        }
        self.remote_enabled()
    }

    pub(crate) fn remote_address(&mut self, address: Option<[u8; 6]>) {
        self.radio.address = address.filter(|_| self.remote_wanted());
    }

    /// Private reply to Phone Control. Never include the address in
    /// settings, the screen report, a log or the Bluetooth count.
    pub(super) fn remote_info(&self) -> lumo_line::json::Value {
        use lumo_line::json::Value;
        if !self.parts.contains(&&BLUETOOTH) {
            return Value::Nothing;
        }
        match self.radio.address.filter(|_| self.remote_enabled()) {
            None => false.into(),
            Some(bytes) => bytes.map(|b| format!("{b:02X}")).join(":").into(),
        }
    }

    pub(crate) fn radio_state(&self) -> Option<&State> {
        self.radio.state.as_ref()
    }

    pub fn radio_passkey(&self) -> Option<u32> {
        self.radio.passkey
    }

    pub(crate) fn radio_legacy(&self) -> Option<u8> {
        self.radio.legacy
    }

    pub(crate) fn radio_command(&mut self, command: Command) {
        if matches!(command, Command::Confirm(_) | Command::Cancel) {
            self.radio.legacy = None;
            self.radio.passkey = None;
        }
        if self.radio.commands.len() < 8 {
            match command {
                // Track the request even if the worker exits before its first reply.
                Command::Search => self.radio.search = Search::Active,
                Command::Cancel | Command::Pair(_) if self.radio.search == Search::Active => {
                    self.radio.search = Search::Idle;
                }
                _ => {}
            }
            self.radio.commands.push(command);
        }
    }

    pub(crate) fn radio_rename(&mut self, slot: u8, name: &str) -> bool {
        if usize::from(slot) >= SAVED
            || name.chars().count() > 48
            || name.chars().any(char::is_control)
            || self.radio.commands.len() >= 8
        {
            return false;
        }
        self.radio_command(Command::Rename {
            slot,
            name: name.trim().to_owned(),
        });
        true
    }

    pub(super) fn radio_page(&self) -> bool {
        self.screen_on() && self.pin.is_none() && self.menu().is_some_and(|m| m.radio_open())
    }

    /// The menu can close through Home, power, a timeout or another input.
    /// None of those may leave a pairing request running in the background.
    pub(crate) fn radio_commands(&mut self) -> Vec<Command> {
        let open = self.radio_page();
        if !open || !self.radio_enabled() {
            self.radio.search = Search::Idle;
        }
        if !open && self.radio.open {
            self.radio.commands.clear();
            self.radio_command(Command::Cancel);
        }
        self.radio.open = open;
        std::mem::take(&mut self.radio.commands)
    }

    pub(crate) fn radio_news(&mut self, news: News) {
        let pairing = self
            .menu()
            .filter(|_| self.radio_page())
            .and_then(|m| m.pairing_slot());
        match news {
            News::State(state) => {
                if self.radio.search != Search::Interrupted {
                    self.radio.search = if state.searching {
                        Search::Active
                    } else {
                        Search::Idle
                    };
                }
                self.radio.state = Some(state);
            }
            News::ClearPasskey => self.radio.passkey = None,
            News::Passkey(n) if pairing.is_some() => self.radio.passkey = Some(n),
            News::Legacy(slot) if pairing == Some(slot) => self.radio.legacy = Some(slot),
            News::Passkey(_) | News::Legacy(_) => self.radio_command(Command::Cancel),
            News::Input(..)
            | News::Count(_)
            | News::Listening(_)
            | News::MouseGap(_)
            | News::Unpaired(_) => {}
        }
    }

    pub(crate) fn radio_ended(&mut self, unavailable: bool) {
        #[cfg(feature = "bluetooth-setup")]
        self.setup_lost_radio(unavailable, std::time::Instant::now());
        let interrupted =
            self.radio_enabled() && self.radio_page() && self.radio.search != Search::Idle;
        self.radio = Panel {
            search: if interrupted {
                Search::Interrupted
            } else {
                Search::Idle
            },
            unavailable,
            ..Panel::default()
        };
    }

    pub(crate) fn radio_search_stopped(&self) -> bool {
        self.radio.search == Search::Interrupted && self.radio_enabled()
    }

    pub(crate) fn radio_unavailable(&self) -> bool {
        self.radio.unavailable
    }

    /// Only counts go to the existing local assistant interface.
    pub(super) fn radio_counts(&self) -> lumo_line::json::Value {
        use lumo_line::json::Value;
        if !self.parts.contains(&&BLUETOOTH) {
            return Value::Nothing;
        }
        let devices = self.radio_state().into_iter().flat_map(|s| &s.devices);
        let saved = devices
            .clone()
            .filter(|d| usize::from(d.slot) < SAVED)
            .count();
        let active = devices
            .clone()
            .filter(|d| d.link == Link::Connected)
            .count();
        let nearby = devices.filter(|d| d.link == Link::Nearby).count();
        Value::Object(vec![
            ("enabled", self.radio_enabled().into()),
            ("running", self.radio_state().is_some().into()),
            (
                "searching",
                self.radio_state().is_some_and(|s| s.searching).into(),
            ),
            ("nearby", (nearby as i64).into()),
            ("saved", (saved as i64).into()),
            ("connected", (active as i64).into()),
        ])
    }
}
