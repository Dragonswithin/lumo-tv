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

    /// Older Base versions do not confirm individual app presentations.
    /// A present null is a supported read with nothing to identify.
    pub fn foreground(&self) -> Result<Option<&str>, Refusal> {
        match self.0.get("foreground") {
            None => Err(Refusal::URI_NOT_FOUND),
            Some(Value::Null) => Ok(None),
            Some(Value::String(id)) if self.0["on"] == true && self.0["screen"] == true => {
                Ok(Some(id))
            }
            _ => Err(Refusal::FAILURE),
        }
    }

    /// An idle Base that supports paired launches reports a null shortcut.
    /// An older Base omits it, even if it can identify the foreground app.
    pub(crate) fn has_shortcuts(&self) -> bool {
        self.0.get("shortcut").is_some()
    }

    pub(crate) fn shortcut_ready(&self, ticket: &str) -> Result<bool, Refusal> {
        let status = &self.0["shortcut"];
        if self.0["on"] != true || self.0["screen"] != true || status["ticket"] != ticket {
            return Err(Refusal::FAILURE);
        }
        status["ready"].as_bool().ok_or(Refusal::FAILURE)
    }

    pub(crate) fn caption_movie(&self) -> Option<&str> {
        let movie = self.setting(lumo_line::player::CAPTIONS)?["movie"].as_str()?;
        let (visit, instance) = movie.split_once('.')?;
        (movie.len() <= 41 && [visit, instance].iter().all(|s| s.parse::<u64>().is_ok()))
            .then_some(movie)
    }

    pub fn inputs(&self) -> impl Iterator<Item = &Value> {
        self.0["inputs"].as_array().into_iter().flatten()
    }

    /// The devices that have told the TV their name: the `name`, the `input` and the `address`
    /// on the wire between them.
    pub fn devices(&self) -> impl Iterator<Item = &Value> {
        self.0["devices"].as_array().into_iter().flatten()
    }

    /// Google's Cast receiver: the `number` with which it announces itself, and the largest `video`
    /// that the TV can play for it, or null. All of it is null without a receiver.
    pub fn receiver(&self) -> &Value {
        &self.0["receiver"]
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inputs::current_app;

    #[test]
    fn foreground_namespaces_need_one_live_consistent_source() {
        let mut state = json!({
            "on":true, "screen":true,
            "inputs":[{"id":"lumohub"}, {"id":"hdmi1"}, {"id":"chromecast"}],
            "settings":[{"path":"devices/current_input","value":"Lumo Hub"}]
        });
        assert_eq!(
            current_app(&State(state.clone())),
            Err(Refusal::URI_NOT_FOUND)
        );
        for (id, namespace) in [
            ("lumohub", 3),
            ("lumoplayer", 3),
            ("web.photos-2", 4),
            ("app.hdmi1", 3),
        ] {
            state["foreground"] = id.into();
            let reply = current_app(&State(state.clone())).unwrap();
            assert_eq!(
                reply["ITEM"]["VALUE"],
                json!({"NAME_SPACE":namespace, "APP_ID":id, "MESSAGE":null})
            );
        }
        // Only the desktop brings its name, because the list of apps doesn't have it.
        state["foreground"] = "web.desktop".into();
        assert_eq!(
            current_app(&State(state.clone())).unwrap()["ITEM"],
            json!({"TYPE":"T_APP_V1", "NAME":"Desktop",
                "VALUE":{"NAME_SPACE":4, "APP_ID":"web.desktop", "MESSAGE":null}})
        );
        for bad in [
            json!("hdmi1"),
            json!("chromecast"),
            json!("web.https://a"),
            json!("app.x.0.1"),
            json!(5),
            json!({"APP_ID":"secret"}),
        ] {
            state["foreground"] = bad;
            assert_eq!(current_app(&State(state.clone())), Err(Refusal::FAILURE));
        }
        state["settings"][0]["value"] = "Chromecast".into();
        state["foreground"] = "chromecast".into();
        assert_eq!(
            current_app(&State(state.clone())).unwrap()["ITEM"]["VALUE"]["NAME_SPACE"],
            8
        );
        state["inputs"] = json!([{"id":"chromecast"},{"id":"chromecast"}]);
        assert_eq!(current_app(&State(state.clone())), Err(Refusal::FAILURE));
        state["inputs"] = json!([]);
        assert_eq!(current_app(&State(state.clone())), Err(Refusal::FAILURE));
        state["inputs"] = json!([{"id":"chromecast"}]);
        state["screen"] = false.into();
        assert_eq!(current_app(&State(state)), Err(Refusal::FAILURE));
    }
}
