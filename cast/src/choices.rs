// SPDX-License-Identifier: GPL-2.0-or-later
//! What the owner lets the receiver do, in the file in which the receiver keeps its settings.
//!
//! Left alone, the receiver sends reports about its use and its crashes to Google. The file is only
//! in memory, so this program writes it before each start, and what the receiver changes there
//! itself is gone with it.

use lumo_line::client::Client;
use serde_json::Value;
use std::io::{Error, ErrorKind, Result};

/// The receiver's settings, in its home folder.
pub const FILE: &str = ".eureka.conf";

/// Nothing is allowed unless the owner has said so.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Choices {
    /// The owner has accepted Google's terms. Nobody else may set this, no test either.
    pub terms: bool,
    /// Usage statistics and crash reports. The receiver has one setting for both. Its network
    /// interface shows it twice, as `opt_in.stats` and `opt_in.crash`.
    pub reports: bool,
}

impl Choices {
    pub fn text(self) -> String {
        let Self { terms, reports } = self;
        format!(r#"{{"opt-in":{{"stats":{reports}}},"tos-accepted":{terms}}}"#)
    }
}

/// Ask the base for the choices, and whether it knows the time.
pub fn ask(base: &mut Client) -> Result<(Choices, bool)> {
    let answer = base.ask(r#"{"order":"state"}"#)?;
    answer
        .first()
        .and_then(|line| understand(line))
        .ok_or(Error::new(ErrorKind::InvalidData, "no state of the TV"))
}

fn understand(line: &str) -> Option<(Choices, bool)> {
    let mut answer: Value = serde_json::from_str(line).ok()?;
    let state = answer["state"].take();
    let settings = state["settings"].as_array()?;
    let is_on = |path: &str| {
        let mut all = settings.iter();
        all.any(|setting| setting["path"] == path && setting["value"] == "On")
    };
    let choices = Choices {
        terms: is_on("cast/google_terms"),
        reports: is_on("cast/google_reports"),
    };
    let time = state["time"].as_str().unwrap_or_default();
    Some((choices, !time.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nothing_goes_to_google_without_a_yes() {
        let none = Choices::default();
        assert_eq!(
            none.text(),
            r#"{"opt-in":{"stats":false},"tos-accepted":false}"#
        );
        let terms = Choices {
            terms: true,
            ..none
        };
        assert_eq!(
            terms.text(),
            r#"{"opt-in":{"stats":false},"tos-accepted":true}"#
        );
    }

    #[test]
    fn the_base_says_what_the_owner_wants() {
        let state = |terms: &str, reports: &str, time: &str| {
            let settings = json!([
                {"path": "volume", "value": 20},
                {"path": "cast/google_terms", "value": terms},
                {"path": "cast/google_reports", "value": reports},
            ]);
            understand(&json!({"state": {"settings": settings, "time": time}}).to_string())
        };
        for (terms, reports) in [(false, false), (true, false), (true, true)] {
            let word = |is_on| if is_on { "On" } else { "Off" };
            let time = "2026-12-26 12:00:00";
            let known = Some((Choices { terms, reports }, true));
            assert_eq!(state(word(terms), word(reports), time), known);
        }
        assert_eq!(state("On", "Off", "").unwrap().1, false);
        // A TV that does not have the choices has not made them.
        let nothing = r#"{"state":{"settings":[],"time":""}}"#;
        assert_eq!(understand(nothing), Some((Choices::default(), false)));
        assert_eq!(understand("{}"), None);
    }
}
