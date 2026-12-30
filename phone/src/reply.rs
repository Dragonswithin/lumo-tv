// SPDX-License-Identifier: GPL-2.0-or-later
//! What a phone gets back: whether it worked, and the fields that go with it.
//!
//! Programs compare the word for the outcome, so it is that of the interface. The sentence
//! beside it is for people, who find it in the log of such a program.
use crate::launch::Launch;
use crate::settings::CaptionChange;
use serde_json::{Map, Value, json};
use std::time::Instant;

/// One outstanding response per connection. Other clients still run.
pub(crate) enum Delivery {
    Now(Reply),
    /// The connection ends with this one.
    #[cfg(feature = "bluetooth-setup")]
    Last(Reply),
    Later(Pending),
}

pub(crate) enum Pending {
    Launch(Launch),
    Captions(CaptionChange),
}

impl Pending {
    pub(crate) fn next(&self) -> Instant {
        match self {
            Self::Launch(request) => request.next,
            Self::Captions(request) => request.next,
        }
    }
}

/// Why nothing was done, or why nobody knows whether it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal(&'static str, &'static str);

/// The fields of an answer, apart from the two that each one has.
pub type Fields = Map<String, Value>;

impl Refusal {
    pub const FAILURE: Self = Self("FAILURE", "The TV could not do that.");
    pub const BLOCKED: Self = Self("BLOCKED", "The TV cannot do that at the moment.");
    pub const BUSY: Self = Self("BUSY", "The TV does not answer yet. Try again.");
    pub const INVALID_PARAMETER: Self = Self(
        "INVALID_PARAMETER",
        "Something in this request is missing or wrong.",
    );
    pub const OUT_OF_RANGE: Self = Self("VALUE_OUT_OF_RANGE", "This value is not possible here.");
    pub const TYPE_ERROR: Self = Self("TYPE_ERROR", "This needs another kind of value.");
    pub const HASHVAL_ERROR: Self = Self(
        "HASHVAL_ERROR",
        "This has changed in the meantime. Read it again first.",
    );
    pub const URI_NOT_FOUND: Self = Self("URI_NOT_FOUND", "The TV has nothing under this path.");
    pub const READ_ONLY_ERROR: Self = Self("READ_ONLY_ERROR", "This can only be read.");
    pub const REQUIRES_PAIRING: Self = Self(
        "REQUIRES_PAIRING",
        "The TV does not know this device. Pair it first.",
    );
    pub const TOO_MANY_PAIRED_DEVICES: Self = Self(
        "TOO_MANY_PAIRED_DEVICES",
        "The list of paired devices is full. Remove one first.",
    );
    pub const PAIRING_DENIED: Self = Self(
        "PAIRING_DENIED",
        "This request does not belong to the PIN on the TV.",
    );
    pub const CHALLENGE_INCORRECT: Self = Self("CHALLENGE_INCORRECT", "The PIN is wrong.");
    pub const MAX_CHALLENGES_EXCEEDED: Self = Self(
        "MAX_CHALLENGES_EXCEEDED",
        "The PIN was wrong too often. Try again later.",
    );
    pub const NOT_SUPPORTED: Self = Self("NOT_SUPPORTED", "This TV cannot do that.");
    pub const WIFI_NEEDS_PASSWORD: Self = Self(
        "NET_WIFI_MISSING_PASSWORD",
        "This network needs a password.",
    );
    pub const WIFI_NOT_FOUND: Self =
        Self("NET_WIFI_NOT_EXISTED", "The TV does not find this network.");
    pub const WIFI_UNUSABLE: Self = Self(
        "NET_WIFI_CONNECTION_ERROR",
        "The TV cannot use the protection of this network. It needs WPA2 with a password.",
    );
    pub const WIFI_JOINED: Self = Self(
        "NET_WIFI_ALREADY_CONNECTED",
        "The TV is in this network already.",
    );
    pub const WIFI_NOT_CHOSEN: Self = Self("NET_WIFI_NEEDS_VALID_SSID", "Choose a network first.");
    pub const WIFI_REJECTED: Self = Self(
        "NET_WIFI_AUTH_REJECTED",
        "A Wi-Fi password has 8 to 63 letters, digits and signs.",
    );
    pub const ADDRESS_REJECTED: Self = Self(
        "NET_IP_MANUAL_CONFIG_ERROR",
        "The TV cannot use this address in its network.",
    );

    pub fn status(self) -> Value {
        json!({"RESULT": self.0, "DETAIL": self.1})
    }
}

#[derive(Debug, PartialEq)]
pub struct Reply {
    /// The HTTP code. It is 200 even if the interface refuses something.
    pub code: u16,
    pub body: Value,
}

impl Reply {
    /// The answer to a request for this path.
    pub fn new(path: &str, outcome: Result<(), Refusal>, mut fields: Fields) -> Self {
        const SUCCESS: Refusal = Refusal("SUCCESS", "Done.");
        fields.insert("URI".into(), path.into());
        let status = outcome.err().unwrap_or(SUCCESS).status();
        fields.insert("STATUS".into(), status);
        Self {
            code: 200,
            body: fields.into(),
        }
    }

    /// The request has something else than JSON in it.
    pub fn unreadable(path: &str) -> Self {
        Self {
            code: 400,
            ..Self::new(path, Err(Refusal::INVALID_PARAMETER), Fields::new())
        }
    }

    /// The answer to somebody whose request was not even looked at.
    pub fn bare(code: u16, why: Refusal) -> Self {
        Self {
            code,
            body: json!({"STATUS": why.status()}),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_home::status::Refusal as Original;

    #[test]
    fn programs_find_the_words_that_they_know() {
        let mut sentences = Vec::new();
        // By the numbers that the original's programs have for them.
        for (number, refusal) in [
            (-1, Refusal::FAILURE),
            (1, Refusal::BLOCKED),
            (2, Refusal::BUSY),
            (4, Refusal::INVALID_PARAMETER),
            (6, Refusal::OUT_OF_RANGE),
            (7, Refusal::TYPE_ERROR),
            (8, Refusal::HASHVAL_ERROR),
            (9, Refusal::URI_NOT_FOUND),
            (10, Refusal::READ_ONLY_ERROR),
            (11, Refusal::REQUIRES_PAIRING),
            (12, Refusal::TOO_MANY_PAIRED_DEVICES),
            (13, Refusal::PAIRING_DENIED),
            (14, Refusal::CHALLENGE_INCORRECT),
            (15, Refusal::MAX_CHALLENGES_EXCEEDED),
            (22, Refusal::NOT_SUPPORTED),
            (2001, Refusal::WIFI_NEEDS_PASSWORD),
            (2002, Refusal::WIFI_NOT_FOUND),
            (2003, Refusal::WIFI_JOINED),
            (2004, Refusal::WIFI_NOT_CHOSEN),
            (2005, Refusal::WIFI_REJECTED),
            (2010, Refusal::ADDRESS_REJECTED),
        ] {
            let known = Original::from_code(number).words();
            assert_eq!(refusal.status()["RESULT"], known["RESULT"]);
            sentences.push(refusal.1);
        }
        let count = sentences.len();
        sentences.sort_unstable();
        sentences.dedup();
        assert_eq!(sentences.len(), count, "each refusal says something else");
    }
}
