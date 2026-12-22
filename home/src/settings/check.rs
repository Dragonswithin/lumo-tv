// SPDX-License-Identifier: GPL-2.0-or-later
//! Which new value the TV may get for an entry.
//!
//! The TV's own settings service is old and closed, and what it does with an
//! unexpected form is not known. `check` therefore only lets a value through
//! that has the type, the size and the fields of its entry. It never looks at
//! the TV: the caller (home/src/settings.rs) hands over the words that a list
//! can have at the moment. Whether a value makes sense, such as an address that
//! fits the home network, stays with the client and the TV.
use super::table::{Entry, Kind};
use crate::status::Refusal;
use serde_json::Value;
use std::net::Ipv4Addr;

/// Longer than every name on the TV and a Wi-Fi password.
const TEXT_LIMIT: usize = 128;

type Outcome = Result<(), Refusal>;
/// The fields that an object may have, and what each one must be.
type Form = [(&'static str, fn(&Value) -> Outcome)];

const LABEL: &Form = &[("NAME", text), ("METADATA", text)];
const NETWORK: &Form = &[("NAME", text), ("PASSWORD", text)];
const ADDRESSES: &Form = &[
    ("DHCP_MODE", mode),
    ("IP_ADDRESS", address),
    ("SUBNET_MASK", address),
    ("DEFAULT_GATEWAY", address),
    ("PREF_DNS", address),
    ("ALT_DNS", address),
];

fn when(fits: bool, refusal: Refusal) -> Outcome {
    fits.then_some(()).ok_or(refusal)
}

fn text(value: &Value) -> Outcome {
    let text = value.as_str().ok_or(Refusal::TYPE_ERROR)?;
    let fits = text.chars().count() <= TEXT_LIMIT && !text.chars().any(char::is_control);
    when(fits, Refusal::INVALID_PARAMETER)
}

fn address(value: &Value) -> Outcome {
    let text = value.as_str().ok_or(Refusal::TYPE_ERROR)?;
    when(text.parse::<Ipv4Addr>().is_ok(), Refusal::INVALID_PARAMETER)
}

fn mode(value: &Value) -> Outcome {
    when(value == "On" || value == "Off", Refusal::INVALID_PARAMETER)
}

/// An object needs the first field of its form and has no unknown one.
fn object(value: &Value, form: &Form) -> Outcome {
    let object = value.as_object().ok_or(Refusal::TYPE_ERROR)?;
    when(object.contains_key(form[0].0), Refusal::INVALID_PARAMETER)?;
    object.iter().try_for_each(|(name, value)| {
        let field = form.iter().find(|(known, _)| known == name);
        field.ok_or(Refusal::INVALID_PARAMETER)?.1(value)
    })
}

/// `choices` are the words that a list can have now.
pub fn check(entry: &Entry, value: &Value, choices: &[String]) -> Outcome {
    match entry.kind {
        Kind::Number { low, high } | Kind::Scale { low, high, .. } => {
            let number = value.as_i64().ok_or(Refusal::TYPE_ERROR)?;
            when((low..=high).contains(&number), Refusal::OUT_OF_RANGE)
        }
        Kind::List(_) | Kind::Open => {
            // The TV marks a changed picture mode with a star and takes both forms.
            let plain = |word: &str| word.strip_suffix('*').unwrap_or(word).to_owned();
            let word = value.as_str().ok_or(Refusal::INVALID_PARAMETER)?;
            let known = choices.iter().any(|choice| plain(choice) == plain(word));
            when(known, Refusal::INVALID_PARAMETER)
        }
        Kind::Plain("T_VALUE_V1") => when(value.is_i64(), Refusal::TYPE_ERROR),
        Kind::Plain("T_DEVICE_V1") => object(value, LABEL),
        // The Wi-Fi network to use comes in a list of its own.
        Kind::Plain("T_AP_V1") => match value.as_array().map(Vec::as_slice) {
            Some([network]) => object(network, NETWORK),
            Some(_) => Err(Refusal::INVALID_PARAMETER),
            None => Err(Refusal::TYPE_ERROR),
        },
        Kind::Plain("T_MANUAL_IP_CONFIG_V1") => object(value, ADDRESSES),
        Kind::Plain("T_STRING_V1" | "T_TEXT_ENTRY_V1") | Kind::Action(_) => text(value),
        Kind::Plain(_) | Kind::Folder(_) => Err(Refusal::NOT_SUPPORTED),
    }
}
