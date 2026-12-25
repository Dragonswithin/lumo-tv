// SPDX-License-Identifier: GPL-2.0-or-later
//! Whether a phone may send a value for an entry: its type, its size and its fields.
//!
//! What the TV does with the value is up to the program that it belongs to.
use super::table::{Entry, Kind};
use crate::reply::Refusal;
use serde_json::Value;
use std::net::Ipv4Addr;

/// Longer than every name on the TV and every passphrase.
const LONGEST_TEXT: usize = 128;

type Outcome = Result<(), Refusal>;

fn when(fits: bool, refusal: Refusal) -> Outcome {
    fits.then_some(()).ok_or(refusal)
}

fn text(value: &Value) -> Outcome {
    let text = value.as_str().ok_or(Refusal::TYPE_ERROR)?;
    let is_short = text.chars().count() <= LONGEST_TEXT;
    let is_clean = !text.chars().any(char::is_control);
    when(is_short && is_clean, Refusal::INVALID_PARAMETER)
}

/// An object with a `NAME`, perhaps with another field, and with nothing else.
fn named(value: &Value, other: &str) -> Outcome {
    let fields = value.as_object().ok_or(Refusal::TYPE_ERROR)?;
    let mut names = fields.keys();
    let is_known = names.all(|name| name == "NAME" || name == other);
    let has_name = fields.contains_key("NAME");
    when(is_known && has_name, Refusal::INVALID_PARAMETER)?;
    fields.values().try_for_each(text)
}

/// The form for the address of the TV, with nothing else in it. What is missing only counts
/// if it is needed.
fn address(value: &Value) -> Outcome {
    let fields = value.as_object().ok_or(Refusal::TYPE_ERROR)?;
    let is_known = fields.iter().all(|(name, value)| {
        let text = value.as_str().unwrap_or_default();
        match name.as_str() {
            "DHCP_MODE" => ["On", "Off"].contains(&text),
            "IP_ADDRESS" | "SUBNET_MASK" | "DEFAULT_GATEWAY" | "PREF_DNS" | "ALT_DNS" => {
                text.parse::<Ipv4Addr>().is_ok()
            }
            _ => false,
        }
    });
    let is_whole = is_known && fields.contains_key("DHCP_MODE");
    when(is_whole, Refusal::INVALID_PARAMETER)
}

/// `choices` are the words that a list has now.
pub fn check(entry: &Entry, value: &Value, choices: &[String]) -> Outcome {
    match entry.kind {
        Kind::Number { low, high } | Kind::Scale { low, high, .. } => {
            let number = value.as_i64().ok_or(Refusal::TYPE_ERROR)?;
            when((low..=high).contains(&number), Refusal::OUT_OF_RANGE)
        }
        Kind::List(_) | Kind::Open(_) => {
            // A picture mode with changes has a star, and both forms mean the same one.
            let plain = |word: &str| word.trim_end_matches('*').to_owned();
            let word = value.as_str().ok_or(Refusal::INVALID_PARAMETER)?;
            let is_known = choices.iter().any(|choice| plain(choice) == plain(word));
            when(is_known, Refusal::INVALID_PARAMETER)
        }
        Kind::Plain("T_DEVICE_V1") => named(value, "METADATA"),
        // The radio network to use comes in a list of its own.
        Kind::Plain("T_AP_V1") => match value.as_array().map(Vec::as_slice) {
            Some([network]) => named(network, "PASSWORD"),
            Some(_) => Err(Refusal::INVALID_PARAMETER),
            None => Err(Refusal::TYPE_ERROR),
        },
        Kind::Plain("T_MANUAL_IP_CONFIG_V1") => address(value),
        Kind::Plain("T_STRING_V1" | "T_TEXT_ENTRY_V1") | Kind::Action(_) => text(value),
        Kind::Plain(_) | Kind::Folder(_) => Err(Refusal::NOT_SUPPORTED),
    }
}
