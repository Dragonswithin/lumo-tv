// SPDX-License-Identifier: GPL-2.0-or-later
//! Bluetooth input devices. Only the switch is a setting. A row carries
//! a session slot, never an address, a name or any pairing digits.
use super::{Entry, Menu, Place, Tv};
use crate::language::say;
use crate::settings::general::BLUETOOTH;
use crate::view::Value;
use lumo_line::radio::{Command, Device, Issue, Kind, Link, SAVED, State};
use std::time::{Duration, Instant};

// A search alone takes 30 seconds. Allow time to operate the accessory.
pub(super) const STAYS: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Sheet {
    Device(u8),
    Pairing(u8),
    Remove(u8),
    Guide,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Find,
    Stop,
    Device(u8),
    Guide,
    Pair(u8),
    Reconnect(u8),
    Rename(u8),
    Forget(u8),
    Remove(u8),
    Cancel,
    Allow(u8),
    Message(&'static str, &'static str),
}

pub(super) fn is_page(place: Place) -> bool {
    matches!(place, Place::Radio(_)) || place == Place::Part(&BLUETOOTH)
}

impl Menu {
    pub fn radio_open(&self) -> bool {
        self.pages.last().is_some_and(|&(place, _)| is_page(place))
    }

    /// Whether the page is only for somebody in front of the TV.
    pub(crate) fn is_private(&self) -> bool {
        #[cfg(feature = "bluetooth-setup")]
        if self
            .pages
            .last()
            .is_some_and(|(place, _)| matches!(place, Place::AddPhone { .. }))
        {
            return true;
        }
        self.radio_open()
    }

    pub(crate) fn pairing_slot(&self) -> Option<u8> {
        match self.pages.last() {
            Some((Place::Radio(Sheet::Pairing(slot)), _)) if self.typing.is_none() => Some(*slot),
            _ => None,
        }
    }

    pub(crate) fn radio_code(&self, tv: &Tv) -> Option<u32> {
        if self.pairing_slot().is_none()
            || tv.pin().is_some()
            || !tv.screen_on()
            || tv.value(&BLUETOOTH) == 0
            || tv.radio_state().is_none()
            || tv.radio_legacy().is_some()
        {
            return None;
        }
        tv.radio_passkey()
    }

    pub(super) fn follow_radio(&mut self, tv: &Tv) {
        let Some(&(Place::Radio(Sheet::Pairing(slot)), _)) = self.pages.last() else {
            return;
        };
        if state(tv).is_some_and(|s| s.issue.is_none())
            && device(tv, slot).is_none()
            && tv.radio_legacy().is_none()
            && tv.radio_passkey().is_none()
        {
            // Success replaces the nearby slot with a saved device.
            self.pages.pop();
        }
    }

    pub(super) fn stays(&self) -> Duration {
        if self.radio_open() {
            STAYS
        } else {
            super::STAYS
        }
    }

    pub(super) fn leave_radio(&self, tv: &mut Tv) {
        if let Place::Radio(Sheet::Pairing(slot)) = self.place() {
            let action = if tv.radio_legacy() == Some(slot) {
                Command::Confirm(false)
            } else {
                Command::Cancel
            };
            tv.radio_command(action);
        }
    }
}

fn state(tv: &Tv) -> Option<&State> {
    (tv.value(&BLUETOOTH) != 0)
        .then(|| tv.radio_state())
        .flatten()
}

fn device(tv: &Tv, slot: u8) -> Option<&Device> {
    state(tv)?.devices.iter().find(|d| d.slot == slot)
}

fn saved(slot: u8) -> bool {
    usize::from(slot) < SAVED
}

fn kind(d: &Device) -> &'static str {
    match d.kind {
        Kind::Keyboard => "Keyboard",
        Kind::Mouse => "Mouse",
        Kind::Controller => "Game Controller",
        Kind::Remote => "Remote Control",
        Kind::Unknown => "Input Device",
    }
}

fn name(d: &Device) -> String {
    crate::text::BODY
        .name(&d.name)
        .unwrap_or_else(|| say(kind(d)).into())
}

fn issue(issue: Issue) -> &'static str {
    match issue {
        Issue::Busy => "Bluetooth is busy",
        Issue::Full => "Three devices saved",
        Issue::Failed => "Could not connect",
        Issue::Unsupported => "Unsupported device",
        Issue::Storage => "Could not save changes",
    }
}

pub(super) fn about(tv: &Tv) -> String {
    let label = match state(tv) {
        _ if tv.radio_search_stopped() => "Search stopped",
        Some(State { issue: Some(i), .. }) => issue(*i),
        Some(s) if s.searching => "Searching…",
        _ => "Bluetooth LE",
    };
    say(label).into()
}

pub(super) fn devices(tv: &Tv, rows: &mut Vec<Entry>) {
    if tv.value(&BLUETOOTH) == 0 {
        return;
    }
    let Some(state) = state(tv) else {
        rows.push(Entry::Radio(if tv.radio_unavailable() {
            Action::Message(
                "Bluetooth unavailable",
                "If this continues, turn Bluetooth off and on again.",
            )
        } else {
            let help = if tv.radio_search_stopped() { RETRY } else { "" };
            Action::Message("Starting Bluetooth…", help)
        }));
        return;
    };
    rows.push(Entry::Radio(if state.searching {
        Action::Stop
    } else {
        Action::Find
    }));
    for d in &state.devices {
        rows.push(Entry::Radio(Action::Device(d.slot)));
    }
    rows.push(Entry::Radio(Action::Guide));
}

const RETRY: &str = "When Bluetooth is ready, choose Find Devices to try again.";
const REMOVE: &str = "Remove and pair again.";
const FIND: &str = "Put your device in pairing mode. Only Bluetooth LE input devices are shown.";
const LEGACY: &str =
    "This device needs older pairing with less protection. Continue only if you trust this device.";
const TYPE: &str = "Type the six digits on the Bluetooth keyboard and press Enter.";

impl Sheet {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Device(_) => "Bluetooth Device",
            Self::Pairing(_) => "Pair Device",
            Self::Remove(_) => "Remove This Device?",
            Self::Guide => "Compatible Devices",
        }
    }

    pub(super) fn about(self, tv: &Tv) -> String {
        match self {
            Self::Device(i) | Self::Pairing(i) | Self::Remove(i) => {
                device(tv, i).map(name).unwrap_or_else(|| about(tv))
            }
            Self::Guide => say("Bluetooth LE").into(),
        }
    }

    pub(super) fn entries(self, tv: &Tv) -> Vec<Entry> {
        use Action::*;
        let Some(s) = state(tv) else {
            return vec![Entry::Leave];
        };
        let actions = match self {
            Self::Guide => vec![
                Message("Bluetooth LE", FIND),
                Message(
                    "Xbox Series X|S",
                    "The Xbox Series X|S controller, model 1914, supports Bluetooth LE.",
                ),
                Message(
                    "Older Controllers",
                    "Older controllers may need newer firmware for Bluetooth LE. Some only support classic Bluetooth.",
                ),
            ],
            Self::Device(i) if device(tv, i).is_some() => {
                if saved(i) {
                    let mut rows = Vec::new();
                    if let Some(d) = device(tv, i) {
                        match d.link {
                            Link::Asleep => rows.push(Reconnect(i)),
                            Link::Rejected => rows.push(Message("Pairing refused", REMOVE)),
                            _ => {}
                        }
                    }
                    rows.extend([Rename(i), Forget(i)]);
                    rows
                } else {
                    vec![Pair(i)]
                }
            }
            Self::Remove(i) if saved(i) && device(tv, i).is_some() => vec![Cancel, Remove(i)],
            Self::Pairing(i) if tv.radio_legacy() == Some(i) => vec![Cancel, Allow(i)],
            Self::Pairing(_) => {
                if let Some(error) = s.issue {
                    vec![Message(issue(error), FIND), Cancel]
                } else {
                    vec![Cancel]
                }
            }
            // A forgotten or vanished device has no actions left.
            _ => return vec![Entry::Leave],
        };
        actions.into_iter().map(Entry::Radio).collect()
    }
}

impl Action {
    pub(super) fn row(self, tv: &Tv) -> (String, Value) {
        use Action::*;
        let title = match self {
            Find => "Find Devices",
            Stop => "Stop Search",
            Guide => return (say("Compatible Devices").into(), Value::Page(String::new())),
            Device(i) => {
                let Some(d) = device(tv, i) else {
                    return (say("Not connected").into(), Value::Fact(String::new()));
                };
                let state = match d.link {
                    Link::Nearby => "Nearby",
                    Link::Connecting => "Connecting",
                    Link::Connected => "Connected",
                    Link::Asleep => "Asleep",
                    Link::Rejected => "Pairing refused",
                };
                let mut label = say(state).to_owned();
                if let Some(n) = d.battery {
                    label.push_str(&format!(" · {n}%"));
                }
                return (name(d), Value::Page(label));
            }
            Pair(_) => "Pair Device",
            Reconnect(_) => "Reconnect",
            Rename(_) => "Rename",
            Forget(_) => return (say("Remove").into(), Value::Page(String::new())),
            Remove(_) => "Remove",
            Cancel => "Cancel",
            Allow(_) => "Allow Older Pairing",
            Message(title, _) => return (say(title).into(), Value::Fact(String::new())),
        };
        (say(title).into(), Value::Action)
    }

    pub(super) fn obstacle(self, tv: &Tv) -> Option<&'static str> {
        match self {
            Self::Find | Self::Pair(_)
                if state(tv).is_some_and(|s| {
                    s.devices.iter().filter(|d| saved(d.slot)).count() >= SAVED
                }) =>
            {
                Some("Remove a device before pairing another. You can save three.")
            }
            _ => None,
        }
    }

    pub(super) fn help(self, tv: &Tv) -> &'static str {
        use Action::*;
        match self {
            Find if tv.radio_search_stopped() => RETRY,
            Find | Stop | Guide => FIND,
            Device(i) => match device(tv, i) {
                Some(d) if d.link == Link::Rejected => REMOVE,
                Some(d) => kind(d),
                None => "",
            },
            Pair(_) => "Pair only a device you recognize.",
            Reconnect(_) => "Wake the device and choose Reconnect.",
            Rename(_) => "Choose a name for this device on this TV.",
            Forget(_) | Remove(_) => "It has to be paired again before it reaches this TV.",
            Allow(_) => LEGACY,
            Cancel if tv.radio_legacy().is_some() => LEGACY,
            Cancel if tv.radio_passkey().is_some() => TYPE,
            Cancel => "Press Back to cancel.",
            Message(_, help) => help,
        }
    }

    pub(super) fn choose(self, menu: &mut Menu, tv: &mut Tv, now: Instant) {
        use Action::*;
        match self {
            Find => tv.radio_command(Command::Search),
            Stop => tv.radio_command(Command::Cancel),
            Device(i) => menu.show(Place::Radio(Sheet::Device(i)), tv, now),
            Guide => menu.show(Place::Radio(Sheet::Guide), tv, now),
            Pair(i) => {
                tv.radio_command(Command::Pair(i));
                menu.pages.pop();
                menu.show(Place::Radio(Sheet::Pairing(i)), tv, now);
            }
            Reconnect(i) => {
                tv.radio_command(Command::Reconnect(i));
                menu.pages.pop();
            }
            Rename(i) => {
                if let Some(d) = device(tv, i) {
                    menu.ask(Entry::Radio(self), "Device Name", &name(d), now);
                }
            }
            Forget(i) => menu.show(Place::Radio(Sheet::Remove(i)), tv, now),
            Remove(i) => {
                tv.radio_command(Command::Remove(i));
                menu.pages.pop();
                menu.pages.pop();
            }
            Allow(i) if tv.radio_legacy() == Some(i) => {
                tv.radio_command(Command::Confirm(true));
                menu.pages.last_mut().unwrap().1 = Some(0);
            }
            Cancel => {
                menu.leave_radio(tv);
                menu.pages.pop();
            }
            Message(..) | Allow(_) => {}
        }
    }
}
