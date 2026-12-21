// SPDX-License-Identifier: GPL-2.0-or-later
//! Narrow read-only adapters. Drop device names, page content and unrecognized fields.
use lumo_manager::{AppId, Input, Signal, Source, View};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq)]
pub enum Format {
    Commands,
    Status,
    Inputs,
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
struct Listing {
    status: Outcome,
    items: Vec<Inputs>,
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
struct Outcome {
    result: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
struct Inputs {
    value: Vec<Choice>,
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
struct Choice {
    cname: String,
    #[serde(default)]
    selected: Selection,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Selection {
    Flag(bool),
    Word(Word),
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
enum Word {
    True,
    False,
}

impl Default for Selection {
    fn default() -> Self {
        Self::Flag(false)
    }
}

impl Listing {
    fn status(mut self) -> Status {
        let mut selected_inputs = Vec::new();
        if self.status.result == "SUCCESS" && self.items.len() == 1 {
            for option in self.items.remove(0).value {
                if matches!(
                    option.selected,
                    Selection::Flag(true) | Selection::Word(Word::True)
                ) {
                    selected_inputs.push(option.cname);
                }
            }
        }
        Status {
            selected_inputs,
            app_id: None,
        }
    }
}
// The PC controller can report the last app on an HDMI input. A status
// response alone never establishes that an application's page is ready.
#[derive(Deserialize)]
struct Status {
    selected_inputs: Vec<String>,
    app_id: Option<String>,
}

fn from_status(status: Status, seq: u64, catalog: &BTreeSet<AppId>) -> Input {
    let [selected] = status.selected_inputs.as_slice() else {
        return Input::Lost {};
    };
    let source = match selected.to_ascii_lowercase().as_str() {
        "cast" => Source::Apps,
        "" => return Input::Lost {},
        name => match name.strip_prefix("hdmi") {
            Some(n) => match n.strip_prefix('-').unwrap_or(n).as_bytes() {
                [port @ b'1'..=b'5'] => Source::Hdmi((port - b'0').try_into().unwrap()),
                _ => return Input::Lost {},
            },
            None => Source::Other,
        },
    };
    let app = status
        .app_id
        .and_then(|s| AppId::try_from(s).ok())
        .filter(|app| catalog.contains(app));
    Input::Observe {
        seq,
        id: None,
        view: View {
            source,
            signal: Signal::Unknown,
            app,
            ready: false,
            error: None,
        },
    }
}

impl Format {
    pub fn decode(
        self,
        line: &[u8],
        seq: &mut u64,
        catalog: &BTreeSet<AppId>,
    ) -> serde_json::Result<Input> {
        let status = match self {
            Self::Commands => return serde_json::from_slice(line),
            Self::Status => serde_json::from_slice::<Status>(line)?,
            Self::Inputs => serde_json::from_slice::<Listing>(line)?.status(),
        };
        *seq += 1;
        Ok(from_status(status, *seq, catalog))
    }
}
