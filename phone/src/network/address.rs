// SPDX-License-Identifier: GPL-2.0-or-later
//! The form in which a phone reads and changes the address of the TV.
//!
//! It always has six fields: whether the network chooses the address, the address itself, the
//! size of the network, its router and two name servers. An empty field is 0.0.0.0.
//!
//! Lumo Remote reads the form right after a change and compares it with what it has sent. So
//! the form has the address that a person has chosen, even while the TV cannot use it. What
//! the TV does use is on the pages beside it.
use crate::reply::Refusal;
use serde_json::{Value, json};
use std::net::Ipv4Addr;

/// An empty field.
const NOTHING: &str = "0.0.0.0";

/// The interface writes the size of a network as an address.
pub(super) fn mask(size: &str) -> Option<String> {
    let rest = 32u32.checked_sub(size.parse().ok()?)?;
    let mask = u32::MAX.checked_shl(rest).unwrap_or(0);
    Some(Ipv4Addr::from(mask).to_string())
}

fn size(mask: &str) -> Option<u32> {
    let mask = u32::from(mask.parse::<Ipv4Addr>().ok()?);
    let size = mask.leading_ones();
    (mask.count_ones() == size).then_some(size)
}

/// Whether the TV uses an address that a person has chosen. `side` is what `lumo-net` says
/// about the cable or the radio.
pub(super) fn is_fixed(side: &Value) -> bool {
    !side["fixed"].is_null() && side["fixed"]["address"] == side["address"]
}

/// What the form has now. `names` are the servers that the TV uses.
pub(super) fn form(side: &Value, names: &Value) -> Option<Value> {
    let fixed = &side["fixed"];
    let (word, from, names) = match fixed["names"].as_str() {
        Some(names) => ("Off", fixed, names.split_whitespace().collect()),
        None => {
            let names = names.as_array().into_iter().flatten();
            ("On", side, names.filter_map(Value::as_str).collect())
        }
    };
    let names: Vec<&str> = names;
    let (address, size) = from["address"].as_str()?.split_once('/')?;
    Some(json!({
        "DHCP_MODE": word,
        "IP_ADDRESS": address,
        "SUBNET_MASK": mask(size)?,
        "DEFAULT_GATEWAY": from["router"].as_str().unwrap_or(NOTHING),
        "PREF_DNS": names.first().unwrap_or(&NOTHING),
        "ALT_DNS": names.get(1).unwrap_or(&NOTHING),
    }))
}

/// What `lumo-net` has to do if a phone sends this form. `medium` is `cable` or `radio`.
pub(super) fn order(medium: &Value, form: &Value) -> Result<Value, Refusal> {
    if form["DHCP_MODE"] == "On" {
        return Ok(json!({"order": "automatic", "medium": medium}));
    }
    let wrong = Refusal::INVALID_PARAMETER;
    let field = |name: &str| form[name].as_str().ok_or(wrong);
    let size = size(field("SUBNET_MASK")?).ok_or(wrong)?;
    let names = match [field("PREF_DNS")?, field("ALT_DNS")?] {
        [NOTHING, NOTHING] => String::new(),
        [first, NOTHING] => first.into(),
        // The only server would come back in the first field, and no phone expects that.
        [NOTHING, _] => return Err(wrong),
        both => both.join(" "),
    };
    Ok(json!({
        "order": "fix",
        "medium": medium,
        "address": format!("{}/{size}", field("IP_ADDRESS")?),
        "router": field("DEFAULT_GATEWAY")?,
        "names": names,
    }))
}

/// Why `lumo-net` has refused an order: the answer for the phone, and a sentence for the
/// screen of the TV if the person has to choose something else. The app only knows that the
/// TV has declined.
pub(super) fn explain(why: &str, order: &Value) -> (Refusal, Option<String>) {
    let place = |name: &str| {
        let text = order[name].as_str().unwrap_or_default();
        text.split('/').next().unwrap_or_default().to_owned()
    };
    let text = match why {
        "in use" => format!(
            "Another device has the address {}. Choose a free one.",
            place("address")
        ),
        "no router" => format!(
            "No router answers at {}. The TV keeps its address.",
            place("router")
        ),
        "not an order" => return (Refusal::INVALID_PARAMETER, None),
        _ => return (Refusal::FAILURE, None),
    };
    (Refusal::ADDRESS_REJECTED, Some(text))
}

#[cfg(test)]
mod tests;
