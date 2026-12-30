// SPDX-License-Identifier: GPL-2.0-or-later
//! Only the versioned fields of library rows cross the phone boundary.
use super::{INVALID, Refusal, Value, status, tag};
use crate::program::Program;
use serde_json::json;

fn reference(value: &Value) -> bool {
    value.as_str().is_some_and(tag)
}

pub(super) fn valid(request: &Value, count: usize) -> bool {
    let named = reference(&request["REF"]);
    let page = request["LIMIT"]
        .as_u64()
        .is_some_and(|n| (1..=20).contains(&n))
        && request["OFFSET"].as_u64().is_some_and(|n| n <= 5000);
    match request["OP"].as_str() {
        Some("ASK") => count == 4,
        Some("TITLE" | "ART") => named && count == 5,
        Some("PLAY") => {
            named
                && count == 7
                && reference(&request["LIST"])
                && matches!(request["MODE"].as_str(), Some("START" | "RESUME"))
        }
        Some("LIST") => (named || request["REF"] == "ROOT") && page && count == 7,
        Some("SEARCH") => {
            named
                && page
                && count == 8
                && request["QUERY"]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= 128)
        }
        _ => false,
    }
}

fn shape(value: &Value, size: usize) -> bool {
    value.as_object().is_some_and(|m| m.len() == size)
}

fn display(value: &Value, size: usize) -> bool {
    value
        .as_str()
        .is_some_and(|s| s.chars().count() <= size && !s.chars().any(char::is_control))
}

fn row(r: &Value) -> bool {
    shape(r, 7)
        && reference(&r["REF"])
        && matches!(
            r["KIND"].as_str(),
            Some(
                "source"
                    | "shelf"
                    | "folder"
                    | "show"
                    | "season"
                    | "film"
                    | "episode"
                    | "artist"
                    | "album"
                    | "song"
                    | "book"
                    | "chapter"
                    | "photo"
                    | "video"
            )
        )
        && display(&r["NAME"], 96)
        && display(&r["SUBTITLE"], 96)
        && ["DURATION_MS", "RESUME_MS"].iter().all(|&k| {
            r.get(k)
                .is_some_and(|n| n.is_null() || n.as_i64().is_some_and(|n| n >= 0))
        })
        && r["FLAGS"].as_array().is_some_and(|flags| {
            flags.len() <= 6
                && flags.iter().enumerate().all(|(i, f)| {
                    !flags[..i].contains(f)
                        && matches!(
                            f.as_str(),
                            Some("LIST" | "SEARCH" | "TITLE" | "ART" | "PLAY" | "RESUME")
                        )
                })
        })
}

// Only accept Player's bounded, padded encoding. There is no reason for
// Phone to feed an image to another decoder.
fn artwork(s: &str) -> bool {
    if !(4..=32768).contains(&s.len()) || !s.len().is_multiple_of(4) || !s.starts_with("/9j/") {
        return false;
    }
    let data = s.trim_end_matches('=');
    let Some(&last) = data.as_bytes().last() else {
        return false;
    };
    data.bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/'))
        && match s.len() - data.len() {
            0 => true,
            1 => b"AEIMQUYcgkosw048".contains(&last),
            2 => b"AQgw".contains(&last),
            _ => false,
        }
}

fn approved(data: &Value, request: &Value) -> bool {
    match data["STATE"].as_str() {
        Some("BUSY" | "PENDING" | "UNAVAILABLE" | "STALE" | "CLOSED") => shape(data, 1),
        Some("STARTED") => {
            shape(data, 2)
                && request["OP"] == "PLAY"
                && data
                    .get("ID")
                    .is_some_and(|id| id.is_null() || super::super::player_id(id))
        }
        Some("ART") => {
            shape(data, 2) && request["OP"] == "ART" && data["JPEG"].as_str().is_some_and(artwork)
        }
        Some("PAGE") => {
            shape(data, 4)
                && matches!(request["OP"].as_str(), Some("LIST" | "SEARCH"))
                && reference(&data["LIST"])
                && data["ROWS"].as_array().is_some_and(|rows| {
                    rows.len() as u64 <= request["LIMIT"].as_u64().unwrap_or(0)
                        && rows.iter().all(row)
                })
                && data.get("NEXT_OFFSET").is_some_and(|v| {
                    v.is_null()
                        || v.as_u64().is_some_and(|n| {
                            n > request["OFFSET"].as_u64().unwrap_or(5000) && n <= 5000
                        })
                })
        }
        Some("TITLE") => {
            shape(data, 3)
                && request["OP"] == "TITLE"
                && row(&data["ROW"])
                && data["ROW"]["REF"] == request["REF"]
                && display(&data["ABOUT"], 512)
        }
        _ => false,
    }
}

pub(super) fn fits(request: &Value, radio: bool) -> bool {
    !radio || (request["OP"] != "ART" && request["LIMIT"].as_u64().unwrap_or(0) <= 8)
}

pub(super) fn get(
    base: &mut dyn Program,
    ticket: &str,
    visit: &str,
    seq: u32,
    request: &Value,
    start: bool,
    radio: bool,
) -> Result<Value, Refusal> {
    if !fits(request, radio) {
        return Ok(status(seq, "UNAVAILABLE"));
    }
    let mut order = json!({"order":"library-job","ticket":ticket,"visit":visit,"seq":seq});
    if start {
        order["radio"] = radio.into();
        order["body"] = request.to_string().into();
        if order.to_string().len() >= 4096 {
            return Err(INVALID);
        }
    }
    // The sequence has already been consumed. An interrupted exchange
    // cannot tell us whether Base received the request. Never send it again.
    let Ok(lines) = base.ask(&order) else {
        return Ok(status(seq, "PENDING"));
    };
    let [only] = lines.as_slice() else {
        return Err(Refusal::FAILURE);
    };
    let result = only["result"].as_str().ok_or(Refusal::FAILURE)?;
    let mut data: Value = serde_json::from_str(result).map_err(|_| Refusal::FAILURE)?;
    if !approved(&data, request) {
        return Err(Refusal::FAILURE);
    }
    data["VERSION"] = 1.into();
    data["SEQ"] = seq.into();
    Ok(data)
}
