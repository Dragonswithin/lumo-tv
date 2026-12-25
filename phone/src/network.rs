// SPDX-License-Identifier: GPL-2.0-or-later
//! How the TV is connected, whether that works, and the radio networks that a phone can
//! choose from.
//!
//! `lumo-net` knows all of this and does the work. An entry that it has no value for does
//! not exist, such as the name of the radio network of a TV that is in none.
//!
//! Joining a network takes longer than a phone waits, and the phone can lose the TV over
//! it. So an answer only says that the TV begins, and leaves before it does. Whether it is
//! in the network now is on the pages. A test of the connection can take as long, but the
//! phone keeps the TV, so it begins at once. Nobody may write a request into a log, because
//! it can have a passphrase.
//!
//! A phone can also give the TV a fixed address, with the form of `address`. `lumo-net` first
//! finds out whether the TV can have it. That takes two seconds, and all phones wait for it.
//! The TV changes its address a second after the answer.
mod address;

use crate::api::Interface;
use crate::program::{Failure, Program};
use crate::reply::Refusal;
use crate::settings::word;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How long an answer has to reach the phone before the TV may leave a network. Even in a
/// bad radio network it has several tries in this time.
const HEAD_START: Duration = Duration::from_millis(500);

/// The folders with the entries that are about the network.
const FOLDERS: [&str; 2] = ["network", "system/system_information/network_information"];

fn is_within(place: &str, folder: &str) -> bool {
    let rest = place.strip_prefix(folder);
    folder.is_empty() || rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Whether an entry is about the network.
pub fn owns(place: &str) -> bool {
    FOLDERS.iter().any(|folder| is_within(place, folder))
}

/// Whether an entry has any about the network below it, or is one.
pub fn concerns(place: &str) -> bool {
    owns(place) || FOLDERS.iter().any(|folder| is_within(folder, place))
}

/// What `lumo-net` says at one moment.
pub struct Network {
    state: Value,
    /// The networks of its last search.
    found: Vec<Value>,
}

/// The network that a phone wants to join.
pub struct Choice {
    name: Value,
    /// The TV is joining already, because it needs no passphrase from the phone.
    is_enough: bool,
}

impl Network {
    /// `None` if the program does not run.
    pub fn ask(net: &mut dyn Program) -> Option<Self> {
        let lines = net.ask(&json!({"order": "state"})).ok()?;
        let last = |name: &str| lines.iter().filter_map(|line| line.get(name)).next_back();
        let found = last("networks").and_then(Value::as_array);
        Some(Self {
            state: last("state")?.clone(),
            found: found.cloned().unwrap_or_default(),
        })
    }

    /// Whether the TV reaches the home network by radio.
    pub fn is_wireless(&self) -> bool {
        self.state["used"] == "radio"
    }

    /// Whether the TV has a radio that is not switched off.
    pub fn has_radio(&self) -> bool {
        let link = self.state["radio"]["link"].as_str();
        link.is_some_and(|link| !["missing", "off"].contains(&link))
    }

    fn joined(&self) -> Option<&Value> {
        Some(&self.state["radio"]).filter(|radio| radio["link"] == "joined")
    }

    /// The value of an entry that nobody can start.
    pub fn value(&self, place: &str) -> Option<Value> {
        let (cable, radio) = (&self.state["cable"], &self.state["radio"]);
        let used = if self.is_wireless() { radio } else { cable };
        let own = used["address"].as_str();
        let own = own.and_then(|text| text.split_once('/'));
        let signal = || self.joined()?["signal"].as_i64();
        Some(match place.rsplit('/').next()? {
            "connection_type" if self.is_wireless() => "Wi-Fi".into(),
            "connection_type" => "Ethernet".into(),
            "connection_status" if own.is_some() => "Connected".into(),
            "connection_status" => "Disconnected".into(),
            "dhcp_mode" | "dhcp" if address::is_fixed(used) => "Off".into(),
            "dhcp_mode" | "dhcp" => "On".into(),
            "manual_setup" => address::form(used, &self.state["names"])?,
            "ip_address" => own?.0.into(),
            "subnet_mask" => address::mask(own?.1)?.into(),
            "default_gateway" | "gateway" => used["router"].as_str()?.into(),
            "pref_dns_server" | "preferred_dns_server" => self.state["names"][0].as_str()?.into(),
            "alt_dns_server" | "alternate_dns_server" => self.state["names"][1].as_str()?.into(),
            "rj45_mac_address" => cable["hardware"].as_str()?.into(),
            "wireless_mac_address" | "wlan_mac_address" => radio["hardware"].as_str()?.into(),
            "current_ssid_name" | "ssid" => self.joined()?["name"].clone(),
            "security_type" => protection(self.joined()?).into(),
            "rssi" => format!("{} dBm", signal()?).into(),
            "wifi_signal_strength" => quality(signal()?).into(),
            "wifi_channel" => channel(self.joined()?)?.to_string().into(),
            "wireless_access_points" if self.has_radio() => self.found.iter().map(row).collect(),
            "current_access_point" if self.has_radio() => {
                self.joined().map(row).into_iter().collect()
            }
            "hidden_network" if self.has_radio() => json!([]),
            "test_connection_results" => self.results(),
            // A phone can write it, and nobody can read it.
            "set_wifi_password" if self.has_radio() => "".into(),
            _ => return None,
        })
    }

    /// How the last test went: one object for each part that it has finished, the nearest
    /// first. Lumo Remote shows them in this order and knows only some names.
    fn results(&self) -> Value {
        let test = &self.state["test"];
        if test.is_null() {
            return json!([]);
        }
        let first = match self.is_wireless() {
            true => "WIRELESS",
            false => "ETHERNET",
        };
        let mut results = vec![json!({first: "Connected"})];
        for (part, name) in [
            ("router", "GATEWAY"),
            ("names", "DNS"),
            ("internet", "INTERNET"),
        ] {
            let word = match test[part].as_str() {
                Some("works") => "Works",
                Some("missing") => "None",
                Some("silent") => "No Answer",
                Some("not found") => "Finds Nothing",
                _ => break,
            };
            results.push(json!({name: word}));
        }
        if test["running"] == true {
            results.push(json!({"STATUS": "Testing"}));
        }
        results.into()
    }
}

fn protection(network: &Value) -> &'static str {
    match network["security"].as_str() {
        Some("open") => "WEP/NONE",
        Some("passphrase") => "WPA2-PSK/AES",
        _ => "UNKNOWN",
    }
}

fn row(network: &Value) -> Value {
    let is_low = network["frequency"].as_u64() < Some(3000);
    json!({
        "NAME": network["name"],
        "RSSI": network["signal"],
        "BAND": if is_low { "2.4 GHz" } else { "5 GHz" },
        "EM": protection(network),
        "OPEN": word(network["security"] == "open"),
    })
}

/// How good a signal in dBm is, in the words of the TV's menu. The pages of `lumo-net` say
/// where the limits come from.
fn quality(signal: i64) -> &'static str {
    match signal {
        -64.. => "Strong",
        -74.. => "Good",
        _ => "Weak",
    }
}

/// The channel for the frequency of a network.
fn channel(network: &Value) -> Option<u64> {
    match network["frequency"].as_u64()? {
        2484 => Some(14),
        low @ 2412..2484 => Some((low - 2407) / 5),
        high @ 5000..6000 => Some((high - 5000) / 5),
        _ => None,
    }
}

/// Whether a network can have this passphrase, or the key itself in 64 digits.
fn check(passphrase: &str) -> Result<(), Refusal> {
    let is_key = passphrase.len() == 64 && passphrase.bytes().all(|b| b.is_ascii_hexdigit());
    match passphrase.len() {
        _ if is_key => Ok(()),
        64.. => Err(Refusal::OUT_OF_RANGE),
        8.. if passphrase.bytes().all(|b| (b' '..=b'~').contains(&b)) => Ok(()),
        _ => Err(Refusal::WIFI_REJECTED),
    }
}

/// Without a passphrase, the TV takes the one that it knows for this network.
fn join(name: &Value, passphrase: &Value, is_hidden: bool) -> Result<Value, Refusal> {
    let passphrase = passphrase.as_str().filter(|text| !text.is_empty());
    passphrase.map_or(Ok(()), check)?;
    let name = name.as_str().filter(|name| !name.is_empty());
    let name = name.ok_or(Refusal::WIFI_NOT_CHOSEN)?;
    Ok(json!({"order": "join", "name": name, "passphrase": passphrase, "hidden": is_hidden}))
}

impl Interface {
    /// Let `lumo-net` do what a phone wants with an entry below `network`.
    pub fn change_network(
        &mut self,
        network: &Network,
        place: &str,
        value: &Value,
    ) -> Result<(), Refusal> {
        let order = match place.rsplit('/').next().unwrap_or_default() {
            "test_connection" | "retest" => {
                self.net.tell(&json!({"order": "test"}))?;
                return Ok(());
            }
            "manual_setup" => return self.change_address(&network.state["used"], value),
            "start_ap_search" => json!({"order": "scan"}),
            // A search is over after some seconds.
            "stop_ap_search" => return Ok(()),
            "forget_wifi_network" => {
                let joined = network.joined().ok_or(Refusal::FAILURE)?;
                json!({"order": "forget", "name": joined["name"]})
            }
            "hidden_network" => join(&value[0]["NAME"], &value[0]["PASSWORD"], true)?,
            "current_access_point" => {
                let (name, passphrase) = (&value[0]["NAME"], &value[0]["PASSWORD"]);
                if network
                    .joined()
                    .is_some_and(|joined| joined["name"] == *name)
                {
                    return Err(Refusal::WIFI_JOINED);
                }
                let same = network
                    .found
                    .iter()
                    .filter(|network| network["name"] == *name);
                let same: Vec<_> = same.collect();
                if same.is_empty() {
                    return Err(Refusal::WIFI_NOT_FOUND);
                }
                if same.iter().all(|network| network["security"] == "other") {
                    // The app only knows that the TV has declined.
                    let name = name.as_str().unwrap_or_default();
                    let need = "The TV needs WPA2 with a password to join";
                    self.say(&format!("{need} {name}"));
                    return Err(Refusal::WIFI_UNUSABLE);
                }
                let order = join(name, passphrase, false)?;
                let needs_none =
                    |network: &&Value| network["security"] == "open" || network["known"] == true;
                let is_enough = !order["passphrase"].is_null() || same.iter().all(needs_none);
                self.choice = Some(Choice {
                    name: name.clone(),
                    is_enough,
                });
                if !is_enough {
                    return Ok(());
                }
                order
            }
            "set_wifi_password" => {
                let choice = self.choice.as_ref().ok_or(Refusal::WIFI_NOT_CHOSEN)?;
                if value == "" {
                    return choice
                        .is_enough
                        .then_some(())
                        .ok_or(Refusal::WIFI_NEEDS_PASSWORD);
                }
                join(&choice.name, value, false)?
            }
            _ => return Err(Refusal::FAILURE),
        };
        self.later.push_back((Instant::now() + HEAD_START, order));
        Ok(())
    }

    fn change_address(&mut self, medium: &Value, form: &Value) -> Result<(), Refusal> {
        let order = address::order(medium, form)?;
        let why = match self.net.ask(&order) {
            Ok(_) => return Ok(()),
            Err(Failure::Refused(why)) => why,
            Err(silent) => return Err(silent.into()),
        };
        let (refusal, text) = address::explain(&why, &order);
        if let Some(text) = text {
            self.say(&text);
        }
        Err(refusal)
    }

    /// Show a sentence on the TV. The phone gets its answer, whether that works or not.
    fn say(&mut self, text: &str) {
        let _ = self.base.ask(&json!({"order": "say", "text": text}));
    }
}

#[cfg(test)]
pub(crate) mod tests;
