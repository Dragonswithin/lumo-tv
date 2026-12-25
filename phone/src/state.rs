// SPDX-License-Identifier: GPL-2.0-or-later
//! What the base says about the TV at one moment. Each request asks anew, and nothing of
//! it is kept.
//!
//! `lumo_base::tv` describes the parts. A place is the path of a setting below
//! `tv_settings/`.
use crate::program::Program;
use crate::reply::Refusal;
use serde_json::{Value, json};

pub struct State(Value);

impl State {
    pub fn ask(base: &mut dyn Program) -> Result<Self, Refusal> {
        let lines = base.ask(&json!({"order": "state"}))?;
        let mut states = lines.into_iter().filter_map(|mut line| {
            let state = line.get_mut("state")?;
            Some(Self(state.take()))
        });
        states.next().ok_or(Refusal::BUSY)
    }

    /// Whether the TV is on. While it only looks switched off, the base still answers.
    pub fn is_on(&self) -> bool {
        self.0["on"] != false
    }

    /// The name of the TV in the home network.
    pub fn name(&self) -> &str {
        self.0["name"].as_str().unwrap_or_default()
    }

    /// The day and the time where the TV is, in the form of e-mails. `None` as long as the
    /// TV does not know them.
    pub fn time(&self) -> Option<&str> {
        self.0["time"].as_str()
    }

    /// The size, the rate and the kind of the picture that comes in, or null.
    pub fn picture(&self) -> &Value {
        &self.0["picture"]
    }

    /// The `format` of the sound that comes in and the one that `leaves` the TV, or null.
    pub fn sound(&self) -> &Value {
        &self.0["sound"]
    }

    pub fn inputs(&self) -> impl Iterator<Item = &Value> {
        self.0["inputs"].as_array().into_iter().flatten()
    }

    /// The devices that have told the TV their name: the `name`, the `input` and the `address`
    /// on the wire between them.
    pub fn devices(&self) -> impl Iterator<Item = &Value> {
        self.0["devices"].as_array().into_iter().flatten()
    }

    /// Everything about each setting: its `path`, its `value` and more.
    pub fn settings(&self) -> impl Iterator<Item = &Value> {
        self.0["settings"].as_array().into_iter().flatten()
    }

    /// `None` if the TV does not have the setting.
    pub fn setting(&self, place: &str) -> Option<&Value> {
        self.settings().find(|setting| setting["path"] == place)
    }

    /// The value of a setting that has a word.
    pub fn word(&self, place: &str) -> Option<&str> {
        self.setting(place)?["value"].as_str()
    }
}
