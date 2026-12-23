// SPDX-License-Identifier: GPL-2.0-or-later
//! The settings of a TV that exists only in checks.
//!
//! It takes its entries from Lumo's own fixed listing, so it always has the
//! same ones, and gives each a plain value: the first choice of a list, 0 for a
//! number. A change is kept in memory and noted in `writes`, a key in `keys`. An
//! app is on the screen as soon as it starts, and the list of apps is invented
//! too. Only the list of inputs says which one is in use. A question about the
//! current input alone fails here, because a real TV often answers it wrongly.
//! `next` lets something happen between two questions.
//! `fixture.rs` (the Android and virtual phone checks) and the tests of settings,
//! keys, state and apps use this TV.
use lumo_home::apps::List;
use lumo_home::settings::answer;
use lumo_home::status::Refusal;
use lumo_home::tv::{Reading, Tv};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const INPUTS: &str = "system/input/list";
const SOURCE: &str = "system/input/current_input";
/// The same input as a setting, by the name that people see.
const NAMED: &str = "tv_settings/devices/current_input";
const MODE: &str = "tv_settings/picture/picture_mode";
const EDIT: &str = "tv_settings/picture/picture_mode_edit";

/// Something that happens to the TV. An error is its answer to the question.
type Happens = fn(&mut Synthetic) -> Result<(), Refusal>;

#[derive(Default)]
pub struct Synthetic {
    pub values: BTreeMap<String, Result<Reading, Refusal>>,
    /// Path, type and value of each change that reached the TV.
    pub writes: Vec<(String, String, Value)>,
    /// Each key that reached the TV.
    pub keys: Vec<Value>,
    /// The TV's list of apps, in the form of its file.
    pub apps: Value,
    /// What happens once, just before the next question for this path has its answer.
    pub next: Option<(&'static str, Happens)>,
}

impl Synthetic {
    pub fn new() -> Self {
        let mut tv = Self::default();
        let listing = "/menu_native/static/tv_settings?FLAT=FALSE";
        let listing = answer(&mut tv, "GET", listing, b"").expect("a settings path");
        tv.fill("tv_settings", &listing.body);
        let rows = [
            ("hdmi1", "HDMI-1", 0),
            ("hdmi2", "HDMI-2", 0),
            ("hdmi3", "HDMI-3", 0),
            ("hdmi4", "HDMI-4", 0),
            ("hdmi5", "HDMI-5", 0),
            ("comp", "COMP", 0),
            ("cast", "SmartCast", 1),
            ("usb", "USB", 1),
            ("watchfree", "WatchFree+", 1),
        ];
        let rows = rows.map(|(id, name, kind)| json!({"CNAME": id, "NAME": name, "CUSTOM_NAME": name, "INPUT_TYPE": kind, "ENABLED": true, "VISIBLE": true}));
        tv.set(INPUTS, json!(rows));
        tv.select("hdmi1");
        tv.set(
            "tv_settings/system/reset_and_admin/store_demo",
            "Disabled".into(),
        );
        tv.set("app/current", Value::Null);
        tv.apps = json!({
            "Version": "1.0",
            "ChromiumHtmlAppUris": {"10": "https://films.example/tv?from=menu", "62": " https://news.example/"},
            "CobaltAppUris": {"1": "https://videos.example/tv"},
            "AppMigration": {
                "N2:A10": {"NAME_SPACE": 4, "APP_ID": "10", "MESSAGE": null},
                "N0:AABCD1234": {"NAME_SPACE": 4, "APP_ID": "62", "MESSAGE": null},
            },
            "ApplicationFramework": {
                "ActivityDataRequiredApps2": [{"NAME_SPACE": 4, "APP_ID": "3014", "MESSAGE": null}],
            },
        });
        tv.set("state/device/power_mode", 1.into());
        tv.set("uli/is_updating", 0.into());
        tv.set("system/systemInfo", json!({"MODEL_NAME": "M60-D1", "SERIAL_NUMBER": "LAB0000001", "VERSION": "0.0.1-lab", "DIID": "private", "TVAD_ID": {"IFA": "private"}}));
        tv.set("system/displayInfo", json!({"CONTENT_FORMAT": 0, "CHROMA_SUBSAMPLING": 0, "HAS_SIGNAL": true, "PANEL_FREQ": 60, "CONTENT_FREQ": 60}));
        for (place, value, choices) in [
            ("audio/equalizer/audio_mode", "Flat", ["Flat", "Dynamic"]),
            (
                "picture/more_picture/color_temperature",
                "Cool",
                ["Normal", "Cool"],
            ),
            ("picture/picture_mode", "Standard", ["Standard", "Vivid"]),
            ("system/aspect_ratio", "Wide", ["Normal", "Wide"]),
        ] {
            let reading = Reading {
                value: value.into(),
                choices: choices.map(str::to_owned).to_vec(),
            };
            tv.values
                .insert(format!("tv_settings/{place}"), Ok(reading));
        }
        tv
    }

    pub fn set(&mut self, path: &str, value: Value) {
        self.values.insert(path.to_owned(), Ok(value.into()));
    }

    fn inputs(&mut self) -> &mut Vec<Value> {
        let list = self.values.get_mut(INPUTS).expect("a list of inputs");
        let list = list.as_mut().expect("a list that can be read");
        list.value.as_array_mut().expect("rows")
    }

    /// Show another input, by the short name of its row.
    pub fn select(&mut self, name: &str) {
        for row in self.inputs() {
            row["SELECTED"] = (row["CNAME"] == name).into();
        }
    }

    fn fill(&mut self, folder: &str, listing: &Value) {
        for item in listing["ITEMS"].as_array().into_iter().flatten() {
            let path = format!("{folder}/{}", item["CNAME"].as_str().expect("a name"));
            match item["TYPE"].as_str().expect("a type") {
                "T_LIST_V1" => self.set(&path, item["ELEMENTS"][0].clone()),
                "T_VALUE_V1" | "T_VALUE_ABS_V1" => self.set(&path, 0.into()),
                "T_DEVICE_V1" => self.set(&path, json!({"NAME": item["NAME"], "METADATA": ""})),
                "T_APS_V1" | "T_LIST_CEC_DEVICE_V1" | "T_LIST_PAIRED_DEVICES_V1" => {
                    self.set(&path, json!([]))
                }
                _ if item.get("ITEMS").is_some() => self.fill(&path, item),
                _ => self.set(&path, "".into()),
            }
        }
    }

    /// Picture modes of the owner's, the way the TV keeps them.
    fn mode(&mut self, action: &str, name: &str) {
        let Some(Ok(modes)) = self.values.get_mut(MODE) else {
            return;
        };
        modes.choices.retain(|mode| mode != name);
        modes.value = if action == "save_picture_mode" {
            modes.choices.push(name.to_owned());
            name.into()
        } else {
            modes.choices[0].as_str().into()
        };
    }
}

impl Tv for Synthetic {
    fn read(&mut self, path: &str) -> Result<Reading, Refusal> {
        if let Some((_, happens)) = self.next.take_if(|(at, _)| *at == path) {
            happens(self)?;
        }
        let found = self.values.get(path).cloned();
        found.unwrap_or(Err(Refusal::URI_NOT_FOUND))
    }

    fn write(&mut self, path: &str, kind: &str, value: &Value) -> Result<(), Refusal> {
        self.writes
            .push((path.to_owned(), kind.to_owned(), value.clone()));
        if let Some(action) = path.strip_prefix(EDIT).filter(|_| kind == "T_ACTION_V1") {
            self.mode(
                action.trim_start_matches('/'),
                value.as_str().unwrap_or_default(),
            );
        } else if path == "system/input/visible" {
            let mut rows = self.inputs().iter_mut();
            let row = rows.find(|row| row["CNAME"] == value["CNAME"]);
            row.ok_or(Refusal::OUT_OF_RANGE)?["VISIBLE"] = value["VALUE"].clone();
        } else if path == SOURCE {
            self.select(value.as_str().unwrap_or_default());
        } else if path == NAMED {
            let mut rows = self.inputs().iter();
            let row = rows.find(|row| row["NAME"] == *value);
            let name = row.ok_or(Refusal::OUT_OF_RANGE)?["CNAME"].clone();
            self.select(name.as_str().unwrap_or_default());
            self.set(path, value.clone());
        } else if path == "app/launch" {
            self.set("app/current", value.clone());
            self.select("cast");
        } else if let Some(Ok(reading)) = self.values.get_mut(path) {
            reading.value = value.clone();
        }
        Ok(())
    }

    fn apps(&mut self) -> List {
        List::deserialize(&self.apps).unwrap_or_default()
    }

    fn press(&mut self, keys: &Value) -> Result<(), Refusal> {
        self.keys
            .extend(keys.as_array().into_iter().flatten().cloned());
        Ok(())
    }
}
