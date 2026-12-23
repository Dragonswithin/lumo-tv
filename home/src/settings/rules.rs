// SPDX-License-Identifier: GPL-2.0-or-later
//! What one request has read from the TV, and which settings it can change now.
//!
//! The TV reports values only. Whether an entry makes sense at the moment
//! follows from other values: game mode has no motion smoothing, a wired network
//! has no Wi-Fi name. `state` decides that for one entry from the readings of
//! the same request, so an answer never depends on earlier questions. A reading
//! that fails counts as "no" and changes nothing by itself.
//!
//! The TV takes a new value for an entry that it shows as disabled, and so does Lumo.
//! `allowed` refuses only the one value that breaks the picture, and `remedy` finds the
//! way back if the TV got there without anybody's wish. `needs_low_latency` has the reason.
use super::table::{Entry, ROOT, table};
use crate::status::Refusal;
use crate::tv::{COLOR, INPUTS, Reading, Tv, selected};
use serde_json::Value;
use std::collections::BTreeMap;

const GAME: &str = "picture/more_picture/game_low_latency";
const MOTION: [&str; 2] = [
    "picture/more_picture/reduce_judder",
    "picture/more_picture/reduce_motion_blur",
];
const LOCK: &str = "picture/picture_mode_edit/lock_unlock_picture_mode";
/// Values of `CONTENT_FORMAT` and `CHROMA_SUBSAMPLING` in the TV's display report. It names
/// full chroma only together with a kind of Dolby Vision, and never for the SDR of a PC.
const SDR: u64 = 0;
const FORMATS: [(u64, &str); 4] = [(1, "Dolby Vision"), (2, "HDR10"), (3, "HLG"), (4, "HDR10+")];
const FULL_CHROMA: u64 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub enabled: bool,
    pub hidden: bool,
}

impl State {
    /// Entries that are of no use at the moment also leave the menu.
    fn show(&mut self, useful: bool) {
        (self.enabled, self.hidden) = (useful, !useful);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PictureMode {
    Preset,
    /// A preset with changes, which the TV marks with a star.
    Changed,
    /// Saved under a name of the owner's.
    Own,
}

/// The readings of one request. Each path is asked for only once.
pub struct Facts<'a, T> {
    tv: &'a mut T,
    seen: BTreeMap<String, Result<Reading, Refusal>>,
}

fn truth(value: Option<Value>) -> bool {
    value.is_some_and(|v| v == true || v.as_i64().is_some_and(|n| n != 0))
}

impl<'a, T: Tv> Facts<'a, T> {
    pub fn new(tv: &'a mut T) -> Self {
        Self {
            tv,
            seen: BTreeMap::new(),
        }
    }

    pub fn read(&mut self, path: &str) -> Result<Reading, Refusal> {
        if let Some(known) = self.seen.get(path) {
            return known.clone();
        }
        let found = self.tv.read(path);
        self.seen.insert(path.to_owned(), found.clone());
        found
    }

    fn value(&mut self, path: &str) -> Option<Value> {
        self.read(path).ok().map(|reading| reading.value)
    }

    fn setting(&mut self, place: &str) -> Option<Value> {
        self.value(&format!("{ROOT}/{place}"))
    }

    /// One field of a report that the TV gives as an object.
    fn field(&mut self, path: &str, name: &str) -> Option<Value> {
        self.value(path)?.get(name).cloned()
    }

    fn display(&mut self, name: &str) -> Option<Value> {
        self.field("system/displayInfo", name)
    }

    /// The language of the TV's menus, by its position in the TV's own list.
    /// List values come in this language.
    pub fn language(&mut self) -> usize {
        let languages = table().words("languages", 0);
        let now = self.setting("system/menu_language");
        let at = languages
            .iter()
            .position(|word| now == Some((*word).into()));
        at.unwrap_or(0)
    }

    /// A choice of a fixed list, named in English, as the TV's menus spell it now.
    fn word(&mut self, place: &str, choice: &str) -> Option<&'static str> {
        let entry = table().find(&format!("{ROOT}/{place}"))?;
        let mut english = table().choices(entry, 0)?.iter();
        let at = english.position(|word| *word == choice)?;
        Some(table().choices(entry, self.language())?[at])
    }

    /// Whether a setting with a fixed list has this choice, named in English.
    fn is(&mut self, place: &str, choice: &str) -> bool {
        let word = self.word(place, choice);
        word.is_some() && self.setting(place).as_ref().and_then(Value::as_str) == word
    }

    /// One field of the input in use.
    fn selected(&mut self, name: &str) -> Option<Value> {
        let inputs = self.value(INPUTS)?;
        selected(&inputs)?.get(name).cloned()
    }

    fn input(&mut self) -> String {
        let name = self.selected("CNAME");
        name.and_then(|name| Some(name.as_str()?.to_owned()))
            .unwrap_or_default()
    }

    fn format(&mut self) -> Option<u64> {
        self.display("CONTENT_FORMAT")?.as_u64()
    }

    fn full_chroma(&mut self) -> bool {
        self.display("CHROMA_SUBSAMPLING") == Some(FULL_CHROMA.into())
    }

    /// Whether the picture stays whole only with Game Low Latency on.
    ///
    /// In picture mode Computer the TV leads the full color of a PC past its image
    /// processing. That processing takes time. Without Game Low Latency the TV waits for it
    /// all the same, so every line starts too late: the picture moves aside, with green
    /// where it was. HDMI-5 gets its picture another way and shows it right in both cases.
    fn needs_low_latency(&mut self) -> bool {
        matches!(self.input().as_str(), "hdmi1" | "hdmi2" | "hdmi3" | "hdmi4")
            && truth(self.field(COLOR, "FULL_COLOR"))
            && truth(self.field(COLOR, "COMPUTER"))
    }

    fn dvi(&mut self) -> bool {
        truth(self.display("IS_DVISIGNAL"))
    }

    fn demo(&mut self) -> bool {
        self.is("system/reset_and_admin/store_demo", "Enabled")
    }

    fn picture_mode(&mut self) -> Option<PictureMode> {
        let now = self.setting("picture/picture_mode")?;
        let now = now.as_str()?;
        let presets = table().words("picture_presets", self.language());
        let plain = now.strip_suffix('*');
        Some(if !presets.contains(&plain.unwrap_or(now)) {
            PictureMode::Own
        } else if plain.is_some() {
            PictureMode::Changed
        } else {
            PictureMode::Preset
        })
    }

    /// Whether the picture has the size and place of its input's own settings.
    fn adjustable(&mut self, entry: &Entry) -> bool {
        let shown = self.selected("VISIBLE");
        entry.input() == Some(self.input().as_str())
            && shown != Some(false.into())
            && truth(self.display("HAS_SIGNAL"))
            && !truth(self.display("IS_SOURCE_UHD"))
            && self.display("CONTENT_FREQ") != Some(120.into())
    }

    fn film(&mut self) -> bool {
        let smooth = MOTION
            .iter()
            .any(|place| self.setting(place).is_some_and(|level| level != 0));
        let sixty = self.display("PANEL_FREQ") == Some(60.into());
        let sdr = self.format() == Some(SDR);
        let fast = self.display("CONTENT_FREQ") == Some(120.into());
        !(sixty && (smooth || self.is(GAME, "On") || sdr && self.full_chroma())
            || fast && self.input().starts_with("hdmi")
            || self.dvi())
    }

    /// The owner's PIN protects the factory reset, and the picture settings
    /// while a picture mode of the owner's is locked.
    pub fn pin(&mut self, entry: &Entry) -> Result<(), Refusal> {
        let place = entry.place();
        let chosen = self.value("pin/is_pin_default") == Some(0.into());
        if place == LOCK && !chosen {
            return Err(Refusal::REQUIRES_NEW_SYSTEM_PIN);
        }
        if !chosen || truth(self.value("pin/is_pin_confirmed")) {
            return Ok(());
        }
        let picture = place.starts_with("picture/")
            && !matches!(
                place,
                "picture/picture_mode" | "picture/picture_mode_edit/save_picture_mode"
            )
            && !place.starts_with("picture/color_calibration/calibration_tests/")
            && !place.starts_with("picture/color_calibration/lut_");
        let own = picture
            && (self.picture_mode() == Some(PictureMode::Own) || self.color_temperature_changed());
        if place == "system/reset_and_admin/factory_reset" || own && self.is(LOCK, "On") {
            return Err(Refusal::REQUIRES_SYSTEM_PIN);
        }
        Ok(())
    }

    fn color_temperature_changed(&mut self) -> bool {
        let now = self.setting("picture/more_picture/color_temperature");
        now.is_some_and(|now| now.as_str().is_some_and(|word| word.ends_with('*')))
    }

    fn wireless(&mut self, place: &str) -> bool {
        let wifi = table().words("network_types", self.language())[1];
        self.setting(place) == Some(wifi.into())
    }
}

/// The label in the language of the TV's menus. The one of the picture mode also
/// names the format of the picture on the screen.
pub fn label<T: Tv>(facts: &mut Facts<T>, entry: &Entry) -> String {
    let label = entry.label[facts.language()];
    let format = (entry.place() == "picture/picture_mode").then(|| facts.format());
    let found = FORMATS
        .iter()
        .find(|(number, _)| format == Some(Some(*number)));
    found.map_or(label.to_owned(), |(_, name)| format!("{label} {name}"))
}

pub fn state<T: Tv>(facts: &mut Facts<T>, entry: &Entry) -> State {
    let mut state = State {
        enabled: !entry.disabled,
        hidden: entry.hidden,
    };
    let place = entry.place();
    match place {
        // Automatic brightness sets the backlight itself. Four things switch it off.
        "picture/backlight" => {
            state.enabled = facts.is("picture/auto_brightness_control", "Off");
        }
        "picture/auto_brightness_control" => {
            state.enabled = !(facts.is("picture/more_picture/clear_action", "On")
                || facts.format().is_some_and(|format| format != SDR)
                || facts.full_chroma()
                || facts.demo());
        }
        "picture/sharpness" => state.show(!(facts.full_chroma() || facts.dvi())),
        "picture/more_picture/black_detail" => {
            state.show(
                !(facts.full_chroma() || facts.dvi() || truth(facts.display("HAS_PC_TIMING"))),
            );
        }
        "picture/more_picture/reduce_judder" | "picture/more_picture/reduce_motion_blur" => {
            state.show(!facts.is(GAME, "On"));
        }
        "picture/more_picture/reduce_signal_noise" | "picture/more_picture/reduce_block_noise" => {
            state.show(!(facts.is(GAME, "On") || facts.full_chroma()));
        }
        // On HDMI-5 every choice works at any time, so nothing locks or hides it there.
        GAME if facts.input() != "hdmi5" => {
            state.show(!facts.full_chroma());
            // If it is off, it can always be turned on again.
            if state.enabled && facts.is(GAME, "On") {
                state.enabled = !facts.needs_low_latency();
            }
        }
        "picture/more_picture/film_mode" => state.show(facts.film()),
        // HDR video brings its own color space.
        "picture/more_picture/color_space" => {
            let own = facts
                .format()
                .is_some_and(|format| (1..=3).contains(&format));
            state.enabled = facts.input().starts_with("hdmi") && !own;
        }
        "picture/picture_mode_edit/save_picture_mode" => {
            state.enabled = facts.picture_mode() != Some(PictureMode::Own);
        }
        "picture/picture_mode_edit/reset_picture_mode" => {
            state.enabled = facts.picture_mode() == Some(PictureMode::Changed);
        }
        "picture/picture_mode_edit/delete_picture_mode" => {
            state.enabled = facts.picture_mode() == Some(PictureMode::Own) && !facts.is(LOCK, "On");
        }
        LOCK => state.enabled = facts.picture_mode() == Some(PictureMode::Own),
        "picture/color_calibration/color_tuner" => {
            let computer = truth(facts.display("HAS_PC_TIMING"));
            state.show(!(computer && facts.input().starts_with("hdmi")));
        }
        "picture/color_calibration/reset_color_tuner" => {
            state.enabled = facts.color_temperature_changed();
        }
        "picture/color_calibration/calibration_tests" => {
            state.enabled = !matches!(facts.input().as_str(), "cast" | "usb");
        }
        "audio/equalizer" => state.enabled = !facts.is("audio/surround_sound", "On"),
        "audio/delete_audio_mode" => {
            let presets = table().words("audio_presets", facts.language());
            let now = facts.setting("audio/equalizer/audio_mode");
            state.enabled = now.is_some_and(|now| !presets.iter().any(|word| now == **word));
        }
        "audio/digital_audio_out" => {
            state.enabled =
                facts.field("system/audioInfo", "IS_TRANSCODE_ENABLE") != Some(false.into());
        }
        "network/current_ssid_name" => state.enabled = facts.wireless("network/connection_type"),
        "system/system_information/network_information/ssid"
        | "system/system_information/network_information/security_type" => {
            state.enabled =
                facts.wireless("system/system_information/network_information/connection_type");
        }
        "timers/auto_power_off_timer" | "system/reset_and_admin/power_indicator" => {
            state.enabled = !facts.demo();
        }
        // Captions come with a picture that the TV decodes itself.
        "closed_captions" => {
            let input = facts.input();
            let composite = truth(facts.value("system/is_composite"));
            state.enabled = !(input.starts_with("hdmi") || input == "comp" && !composite);
        }
        "system/local_time_settings/timezone"
        | "system/local_time_settings/daylight_savings_time" => {
            state.show(facts.is("system/local_time_settings/automatic_time", "Disabled"));
        }
        "system/reset_and_admin/smart_interactivity" => {
            let accepted = facts.setting("cast/tos_accepted");
            let accepted = accepted.is_some_and(|word| {
                word.as_str()
                    .is_some_and(|w| w.eq_ignore_ascii_case("true"))
            });
            state.show(accepted && facts.is("system/local_time_settings/country", "USA"));
        }
        "system/mobile_devices/delete_paired_device" => {
            let phones = facts.setting("system/mobile_devices/paired_devices");
            state.enabled =
                phones.is_some_and(|list| list.as_array().is_some_and(|list| !list.is_empty()));
        }
        _ if place.starts_with("devices/") => match entry.name() {
            "picture_size" | "picture_position" => state.show(facts.adjustable(entry)),
            // Only the four older ports tie this to the selected input.
            "hdmi_color" if entry.input() != Some("hdmi5") => {
                state.show(entry.input() == Some(facts.input().as_str()));
            }
            _ => {}
        },
        // A program that is not on this TV has no version.
        _ if place.starts_with("system/system_information/tv_information/")
            && place.ends_with("_version") =>
        {
            if matches!(
                entry.name(),
                "chromium_version" | "viziondk_version" | "appletv_version" | "airplay_version"
            ) {
                let version = facts.value(&entry.path);
                let known = version
                    .is_some_and(|v| v.as_str().is_some_and(|v| !v.is_empty() && v != "0.0.0"));
                state.show(known);
            }
        }
        _ => {}
    }
    state
}

/// Refuse a value that breaks the picture. A client may not have looked at `ENABLED`, or
/// asks for it on purpose, so a locked entry alone does not prevent this.
pub fn allowed<T: Tv>(facts: &mut Facts<T>, entry: &Entry, value: &Value) -> Result<(), Refusal> {
    let off = entry.place() == GAME && value.as_str() != facts.word(GAME, "On");
    if off && facts.needs_low_latency() {
        return Err(Refusal::READ_ONLY_ERROR);
    }
    Ok(())
}

/// The change that makes a broken picture whole again, if it is broken now.
pub fn remedy<T: Tv>(facts: &mut Facts<T>) -> Option<(&'static Entry, Value)> {
    if facts.is(GAME, "On") || !facts.needs_low_latency() {
        return None;
    }
    let entry = table().find(&format!("{ROOT}/{GAME}"))?;
    Some((entry, facts.word(GAME, "On")?.into()))
}
