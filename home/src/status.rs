// SPDX-License-Identifier: GPL-2.0-or-later
//! The status words of the SmartCast interface, by the numbers that the TV's own
//! service uses for them. Clients compare the first word, people read the second.
use serde_json::{Value, json};

/// A status number. Everything except `SUCCESS` means that nothing was done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal(i64);

const WORDS: [(i64, &str, &str); 24] = [
    (-1, "FAILURE", "Failure"),
    (0, "SUCCESS", "Success"),
    (1, "BLOCKED", "Operation blocked"),
    (2, "BUSY", "Operation underway"),
    (3, "ABORTED", "Operation aborted"),
    (4, "INVALID_PARAMETER", "Invalid parameter"),
    (5, "MISSING_PARAMETER", "Missing parameter"),
    (6, "VALUE_OUT_OF_RANGE", "Value out of range"),
    (7, "TYPE_ERROR", "Type error"),
    (8, "HASHVAL_ERROR", "Hashval error"),
    (9, "URI_NOT_FOUND", "URI not found"),
    (10, "READ_ONLY_ERROR", "Attempt to modify read only"),
    (11, "REQUIRES_PAIRING", "Pairing is required"),
    (
        12,
        "TOO_MANY_PAIRED_DEVICES",
        "Reached limit of paired device",
    ),
    (13, "PAIRING_DENIED", "Pairing request denied"),
    (14, "CHALLENGE_INCORRECT", "Challenge incorrect"),
    (
        15,
        "MAX_CHALLENGES_EXCEEDED",
        "Too many challenge responses attempted",
    ),
    (
        18,
        "REQUIRES_SYSTEM_PIN",
        "This API requires valid system PIN",
    ),
    (20, "REQUIRES_NEW_SYSTEM_PIN", "Must set new System PIN"),
    (21, "NOT_IMPLEMENTED", "Not implemented"),
    (22, "NOT_SUPPORTED", "Not supported"),
    (23, "APP_NOT_AUTHORIZED", "App not authorized"),
    (30, "NETWORK_ERROR", "Network error"),
    (31, "APP_NOT_FOUND", "App not found"),
];
/// The TV's network has its own words, numbered from here. They stand for both.
const NETWORK: i64 = 2000;
const NETWORK_WORDS: [&str; 12] = [
    "RESTAPI_CALL_TIMEOUT",
    "NET_WIFI_MISSING_PASSWORD",
    "NET_WIFI_NOT_EXISTED",
    "NET_WIFI_ALREADY_CONNECTED",
    "NET_WIFI_NEEDS_VALID_SSID",
    "NET_WIFI_AUTH_REJECTED",
    "NET_WIFI_CONNECT_TIMEOUT",
    "NET_WIFI_CONNECT_ABORTED",
    "NET_WIFI_CONNECTION_ERROR",
    "NET_IP_DHCP_FAILED",
    "NET_IP_MANUAL_CONFIG_ERROR",
    "NET_UNKNOWN_ERROR",
];

impl Refusal {
    pub const FAILURE: Self = Self(-1);
    pub(crate) const SUCCESS: Self = Self(0);
    pub const BLOCKED: Self = Self(1);
    pub const BUSY: Self = Self(2);
    pub const INVALID_PARAMETER: Self = Self(4);
    pub const OUT_OF_RANGE: Self = Self(6);
    pub const TYPE_ERROR: Self = Self(7);
    pub const HASHVAL_ERROR: Self = Self(8);
    pub const URI_NOT_FOUND: Self = Self(9);
    pub const READ_ONLY_ERROR: Self = Self(10);
    pub const REQUIRES_PAIRING: Self = Self(11);
    pub const TOO_MANY_PAIRED_DEVICES: Self = Self(12);
    pub const PAIRING_DENIED: Self = Self(13);
    pub const CHALLENGE_INCORRECT: Self = Self(14);
    pub const MAX_CHALLENGES_EXCEEDED: Self = Self(15);
    pub const REQUIRES_SYSTEM_PIN: Self = Self(18);
    pub const REQUIRES_NEW_SYSTEM_PIN: Self = Self(20);
    pub const NOT_SUPPORTED: Self = Self(22);
    pub const APP_NOT_AUTHORIZED: Self = Self(23);
    pub const APP_NOT_FOUND: Self = Self(31);

    /// The TV's own number. An unknown one is a plain failure.
    pub fn from_code(code: i64) -> Self {
        let known = code != 0 && Self(code).find().is_some();
        if known { Self(code) } else { Self::FAILURE }
    }

    fn find(self) -> Option<(&'static str, &'static str)> {
        let row = WORDS.iter().find(|(number, ..)| *number == self.0);
        row.map(|(_, result, detail)| (*result, *detail))
            .or_else(|| {
                let word = NETWORK_WORDS.get(usize::try_from(self.0 - NETWORK).ok()?)?;
                Some((word, word))
            })
    }

    pub fn words(self) -> Value {
        let (result, detail) = self.find().unwrap_or((WORDS[0].1, WORDS[0].2));
        json!({"RESULT": result, "DETAIL": detail})
    }
}
