// SPDX-License-Identifier: GPL-2.0-or-later
//! The status words of the SmartCast interface, by the numbers that the TV's own
//! service uses for them. Clients compare the first word. The sentence beside it is
//! Lumo's own, for people who read the log of such a client.
use serde_json::{Value, json};

/// A status number. Everything except `SUCCESS` means that nothing was done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal(i64);

const WORDS: [(i64, &str, &str); 24] = [
    (-1, "FAILURE", "The TV could not do that."),
    (0, "SUCCESS", "Done."),
    (1, "BLOCKED", "The TV cannot do that at the moment."),
    (2, "BUSY", "The TV is still busy with something. Try again."),
    (3, "ABORTED", "It was stopped before it was done."),
    (
        4,
        "INVALID_PARAMETER",
        "Something in this request is wrong.",
    ),
    (
        5,
        "MISSING_PARAMETER",
        "Something is missing in this request.",
    ),
    (6, "VALUE_OUT_OF_RANGE", "This value is not possible here."),
    (7, "TYPE_ERROR", "This needs another kind of value."),
    (
        8,
        "HASHVAL_ERROR",
        "This has changed in the meantime. Read it again first.",
    ),
    (9, "URI_NOT_FOUND", "The TV has nothing under this path."),
    (10, "READ_ONLY_ERROR", "This can only be read."),
    (
        11,
        "REQUIRES_PAIRING",
        "The TV does not know this device. Pair it first.",
    ),
    (
        12,
        "TOO_MANY_PAIRED_DEVICES",
        "The list of paired devices is full. Remove one first.",
    ),
    (
        13,
        "PAIRING_DENIED",
        "This request does not belong to the PIN on the TV.",
    ),
    (14, "CHALLENGE_INCORRECT", "The PIN is wrong."),
    (
        15,
        "MAX_CHALLENGES_EXCEEDED",
        "The PIN was wrong too often. Try again later.",
    ),
    (
        18,
        "REQUIRES_SYSTEM_PIN",
        "This needs the system PIN of the TV.",
    ),
    (
        20,
        "REQUIRES_NEW_SYSTEM_PIN",
        "Choose a new system PIN first.",
    ),
    (21, "NOT_IMPLEMENTED", "The TV has nothing for this yet."),
    (22, "NOT_SUPPORTED", "This TV cannot do that."),
    (23, "APP_NOT_AUTHORIZED", "This app may not do that."),
    (30, "NETWORK_ERROR", "The network did not work."),
    (31, "APP_NOT_FOUND", "The TV does not have this app."),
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
