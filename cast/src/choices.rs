// SPDX-License-Identifier: GPL-2.0-or-later
//! What the owner lets the receiver do, in the file in which the receiver keeps its settings.
//!
//! Left alone, the receiver sends reports about its use and its crashes to Google. The file is only
//! in memory, so this program writes it before each start, and what the receiver changes there
//! itself is gone with it.

use lumo_line::cast::ID;
use lumo_line::client::Client;
use serde_json::{Map, Value, json};
use std::io::{Error, ErrorKind, Result};

/// The receiver's settings, in its home folder.
pub const FILE: &str = ".eureka.conf";

/// Nothing is allowed unless the owner has said so.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choices {
    /// The owner has accepted Google's terms. Nobody else may set this, no test either.
    pub terms: bool,
    /// Usage statistics and crash reports. The receiver has one setting for both. Its network
    /// interface shows it twice, as `opt_in.stats` and `opt_in.crash`.
    pub reports: bool,
    /// The name of the TV, which phones show. Without one the receiver makes one up.
    pub name: String,
}

impl Choices {
    /// The settings for the receiver, together with what it has to know of itself.
    pub fn text(&self, mut all: Map<String, Value>) -> String {
        all.insert("opt-in".into(), json!({"stats": self.reports}));
        all.insert("tos-accepted".into(), self.terms.into());
        if !self.name.is_empty() {
            all.insert("eureka-name".into(), self.name.as_str().into());
        }
        Value::Object(all).to_string()
    }
}

/// Whether the TV shows Chromecast now. Otherwise its layer would cover the picture of a socket.
pub fn is_on_screen(base: &mut Client) -> Result<bool> {
    let answer = base.ask(r#"{"order":"input"}"#)?;
    let line = answer.first().map_or("", |line| line);
    let answer: Value = serde_json::from_str(line)?;
    Ok(answer["input"] == ID)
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
        name: state["name"].as_str().unwrap_or_default().into(),
    };
    Some((choices, state["clock"] == true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_goes_to_google_without_a_yes() {
        let none = Choices::default();
        assert_eq!(
            none.text(Map::new()),
            r#"{"opt-in":{"stats":false},"tos-accepted":false}"#
        );
        let terms = Choices {
            terms: true,
            name: "Den \"2\"".into(),
            ..none
        };
        let itself = json!({"ssdp-udn": "12", "tos-accepted": false});
        assert_eq!(
            terms.text(itself.as_object().unwrap().clone()),
            r#"{"eureka-name":"Den \"2\"","opt-in":{"stats":false},"ssdp-udn":"12","tos-accepted":true}"#
        );
    }

    #[test]
    fn the_base_says_what_the_owner_wants() {
        let state = |terms: &str, reports: &str, clock: bool| {
            let settings = json!([
                {"path": "volume", "value": 20},
                {"path": "cast/google_terms", "value": terms},
                {"path": "cast/google_reports", "value": reports},
            ]);
            let state = json!({"name": "Den", "settings": settings, "clock": clock});
            understand(&json!({"state": state}).to_string())
        };
        for (terms, reports) in [(false, false), (true, false), (true, true)] {
            let word = |is_on| if is_on { "On" } else { "Off" };
            let name = "Den".into();
            let known = Choices {
                terms,
                reports,
                name,
            };
            let known = Some((known, true));
            assert_eq!(state(word(terms), word(reports), true), known);
        }
        assert!(!state("On", "Off", false).unwrap().1);
        // A TV that does not have the choices has not made them.
        let nothing = r#"{"state":{"settings":[]}}"#;
        assert_eq!(understand(nothing), Some((Choices::default(), false)));
        assert_eq!(understand("{}"), None);
    }
}
