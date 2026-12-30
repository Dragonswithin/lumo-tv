// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV has for each entry at the moment.
//!
//! The base knows most of it, `lumo-net` the network, and this program knows the paired
//! phones and the TV itself.
//! An entry that nobody has a value for does not exist on this TV, and neither does a
//! folder without entries.
use super::table::{Entry, Kind, table};
use crate::device::{Device, MODEL};
use crate::inputs;
use crate::network::{self, Network};
use crate::phones::{Phone, Phones, Rights};
use crate::state::State;
use serde_json::{Value, json};
use std::path::Path;

pub const MODE: &str = "picture/picture_mode";
pub const SAVE_MODE: &str = "picture/picture_mode_edit/save_picture_mode";
pub const RESET_MODE: &str = "picture/picture_mode_edit/reset_picture_mode";
pub const DELETE_MODE: &str = "picture/picture_mode_edit/delete_picture_mode";
pub const REMOVE_PHONE: &str = "system/mobile_devices/delete_paired_device";
const TUNER: &str = "picture/color_calibration/color_tuner/";
const RESET_TUNER: &str = "picture/color_calibration/reset_color_tuner";
/// The page for the calibration repeats what a person calibrates there.
const REPEATED: [(&str, &str); 2] = [
    ("picture/color_calibration/picture_mode", MODE),
    (
        "picture/color_calibration/color_temperature",
        "picture/more_picture/color_temperature",
    ),
];
/// What the base can start. The settings that it has are in its state.
const ACTIONS: [&str; 7] = [
    "timers/blank_screen",
    SAVE_MODE,
    RESET_MODE,
    DELETE_MODE,
    RESET_TUNER,
    "system/reset_and_admin/factory_reset",
    "system/reset_and_admin/service_reset",
];
/// They only change the sound of the TV's own speakers. The base says when those are silent,
/// but a phone can change all of these at any time, as with the TV's first system. A saved copy
/// of the settings comes back in any order, and the speakers can be off in it.
const FOR_SPEAKERS: [&str; 4] = [
    "audio/surround_sound",
    "audio/volume_leveling",
    "audio/balance",
    "audio/equalizer",
];
/// What `lumo-net` can start with its radio.
const WIFI_ACTIONS: [&str; 3] = [
    "network/start_ap_search",
    "network/stop_ap_search",
    "network/forget_wifi_network",
];
/// What it can start with any network.
const TESTS: [&str; 2] = [
    "network/test_connection/test_connection",
    "network/test_connection/retest",
];
const ABOUT: &str = "system/system_information/tv_information/";
/// Lumo Remote looks for exactly this before it shows anything that only this system has.
const SOFTWARE: &str = "Lumo TV";

/// An entry as a phone sees it now.
pub struct Reading {
    /// Binds the hash of a temporary caption switch to the current film.
    pub(super) movie: Option<String>,
    pub value: Value,
    /// The words of a list.
    pub choices: Vec<String>,
    pub enabled: bool,
    pub hidden: bool,
}

/// Everything that one answer is made from.
pub struct Now<'a> {
    pub tv: State,
    /// It is only there for entries that need it.
    pub network: Option<Network>,
    pub phones: &'a Phones,
    pub device: &'a Device,
}

impl Now<'_> {
    /// `None` if this TV does not have the entry.
    pub fn read(&self, entry: &Entry) -> Option<Reading> {
        let setting = self.tv.setting(entry.place());
        let value = self.value(entry)?;
        let own = setting.and_then(|setting| setting["choices"].as_array());
        let choices = match own {
            Some(words) => words
                .iter()
                .filter_map(|w| Some(w.as_str()?.into()))
                .collect(),
            None => table().words(entry).iter().map(|&w| w.into()).collect(),
        };
        let is_free = setting.is_none_or(|setting| setting["obstacle"].is_null())
            || FOR_SPEAKERS
                .iter()
                .any(|place| Path::new(entry.place()).starts_with(place));
        let works = is_free && self.has_use(entry.place());
        let movie = if entry.place() == lumo_line::player::CAPTIONS {
            Some(self.tv.caption_movie()?.to_owned())
        } else {
            None
        };
        Some(Reading {
            movie,
            value,
            choices,
            enabled: works && !entry.disabled,
            hidden: entry.hidden || entry.vanishes && !works,
        })
    }

    fn value(&self, entry: &Entry) -> Option<Value> {
        let place = entry.place();
        let repeated = REPEATED.iter().find(|(again, _)| *again == place);
        let place = repeated.map_or(place, |(_, first)| first);
        match entry.kind {
            Kind::Folder(_) if entry.unlisted => Some(Value::Null),
            Kind::Folder(_) => {
                let mut below = table().below(entry);
                below
                    .any(|entry| self.read(entry).is_some())
                    .then_some(Value::Null)
            }
            Kind::Action(kind) => {
                let is_known = match network::owns(place) {
                    true if TESTS.contains(&place) => self.network.is_some(),
                    true => WIFI_ACTIONS.contains(&place) && self.network.as_ref()?.has_radio(),
                    false => ACTIONS.contains(&place) || place == REMOVE_PHONE,
                };
                is_known.then(|| kind.into())
            }
            _ if network::owns(place) => self.network.as_ref()?.value(place),
            Kind::Plain("T_DEVICE_V1") => {
                let name = inputs::name(&self.tv, entry.input()?)?;
                Some(json!({"NAME": name, "METADATA": ""}))
            }
            // Lumo TV never has a radio network of its own.
            _ if place == "cast/soft_ap_status" => Some("Off".into()),
            // Before Lumo Remote sends a page to a receiver, it compares its number with this one.
            _ if place == "cast/google_cast_id" => text(&self.tv.receiver()["number"]),
            _ if place == "cast/google_video" => text(&self.tv.receiver()["video"]),
            _ if place == "devices/current_inputs" => Some(inputs::list(&self.tv)),
            _ if place == "system/mobile_devices/paired_devices" => Some(self.paired()),
            _ if place == "system/cec/device_discovery" => Some(inputs::devices(&self.tv)),
            _ if place == "system/local_time_settings/date_time" => Some(self.tv.time()?.into()),
            _ => match place.strip_prefix(ABOUT) {
                Some(name) => self.about(name),
                None => self
                    .tv
                    .setting(place)
                    .map(|setting| setting["value"].clone()),
            },
        }
    }

    /// Whether something makes sense now, apart from what the base says about it.
    fn has_use(&self, place: &str) -> bool {
        let mode = self.tv.word(MODE).unwrap_or_default();
        let plain = mode.trim_end_matches('*');
        let is_usual = table().picture_modes().contains(&plain);
        match place {
            SAVE_MODE => is_usual,
            RESET_MODE => is_usual && plain != mode,
            DELETE_MODE => !is_usual,
            REMOVE_PHONE => !self.phones.list().is_empty(),
            RESET_TUNER => self.is_tuned(),
            // Lumo Remote can follow the TV from one radio network to another. A TV with a
            // cable stays where it is, and the app would search for it in vain.
            "network/start_ap_search"
            | "network/stop_ap_search"
            | "network/current_ssid_name"
            | "system/system_information/network_information/ssid"
            | "system/system_information/network_information/security_type" => {
                self.network.as_ref().is_some_and(Network::is_wireless)
            }
            _ => true,
        }
    }

    /// Whether something in the tuner is not as in a new TV: a number, or a primary color
    /// that is switched off.
    fn is_tuned(&self) -> bool {
        let is_usual = |value: &Value| *value == 0 || *value == "On";
        let mut settings = self.tv.settings();
        settings.any(|setting| {
            let path = setting["path"].as_str().unwrap_or_default();
            path.starts_with(TUNER) && !is_usual(&setting["value"])
        })
    }

    fn paired(&self) -> Value {
        let row = |phone: &Phone| {
            let name = match phone.rights {
                Rights::Control => phone.name.clone(),
                // The app has no other field that people could see.
                Rights::Assist { .. } => format!("{} (AI assistant)", phone.name),
            };
            json!({"DEVICE ID": phone.id, "DEVICE NAME": name})
        };
        self.phones.list().iter().map(row).collect()
    }

    /// The TV itself, and the picture and the sound that come in. Without them, only their source
    /// is told.
    fn about(&self, name: &str) -> Option<Value> {
        let (picture, sound) = (self.tv.picture(), self.tv.sound());
        Some(match name {
            "cast_name" => self.tv.name().into(),
            "serial_number" => self.device.serial.as_str().into(),
            "model_name" => MODEL.into(),
            "version" => self.device.version.into(),
            "software" => SOFTWARE.into(),
            "source_type" => match self.tv.word(super::CURRENT_INPUT)? {
                "" => return None,
                source @ (lumo_line::hub::NAME | lumo_line::cast::NAME) => source.into(),
                _ => "HDMI".into(),
            },
            "resolution" => resolution(picture)?.into(),
            "vertical_frequency" => picture["rate"].as_u64()?.into(),
            "audio_type" => sound["format"].as_str()?.into(),
            "audio_type_out" => sound["leaves"].as_str()?.into(),
            "hdr" if !picture.is_null() => picture["hdr"].as_str().unwrap_or("NO").into(),
            _ => return None,
        })
    }
}

fn text(value: &Value) -> Option<Value> {
    value.is_string().then(|| value.clone())
}

/// The usual sizes of video are known by their lines, and all others by both numbers.
fn resolution(picture: &Value) -> Option<String> {
    let size = (picture["width"].as_u64()?, picture["height"].as_u64()?);
    let is_video = matches!(
        size,
        (640 | 720 | 1440, 480) | (720 | 1440, 576) | (1280, 720) | (1920, 1080) | (3840, 2160)
    );
    let (width, height) = size;
    let order = if picture["interlaced"] == true {
        "i"
    } else {
        "p"
    };
    Some(if is_video {
        format!("{height}{order}")
    } else {
        format!("{width}x{height}")
    })
}
