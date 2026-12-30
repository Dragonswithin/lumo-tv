// SPDX-License-Identifier: GPL-2.0-or-later
//! Everything that can be set, as phones list and change it.
//!
//! `table` has the names, ranges and choices, and `values` has what this TV has for them at
//! the moment. A phone finds an entry below one of two folders: `static` tells what can be
//! set, and `dynamic` tells how it is set. Changes go to the second one.
//!
//! Each reading has a number (`HASHVAL`). A change has to name the one that it is based on,
//! and it only counts as long as a new reading has the same number. So nobody changes
//! something that has become different in the meantime.
pub mod check;
pub mod table;
pub mod values;

use crate::api::Interface;
use crate::inputs;
use crate::network::{self, Network};
use crate::reply::{Delivery, Fields, Pending, Refusal, Reply};
use crate::state::State;
use check::check;
use lumo_line::player;
use ring::digest::{SHA256, digest};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use table::{Entry, Kind, ROOT, table};
use values::{DELETE_MODE, MODE, Now, REMOVE_PHONE, RESET_MODE, Reading};

const PREFIX: &str = "/menu_native/";
const CURRENT_INPUT: &str = "devices/current_input";
/// Entries that nobody can change, although their description does not say so.
const FIXED: [&str; 3] = [
    "devices/current_inputs",
    "network/manual_setup_info/",
    "system/mobile_devices/paired_devices",
];

/// An entry, and whether the request is about its present value.
#[derive(Clone, Copy)]
pub struct Place {
    entry: &'static Entry,
    is_live: bool,
}

impl Place {
    pub fn find(path: &str) -> Option<Self> {
        let (tree, place) = path.strip_prefix(PREFIX)?.split_once('/')?;
        // Only the root may end with a slash.
        let root = place.strip_suffix('/').filter(|name| *name == ROOT);
        Some(Self {
            entry: table().find(root.unwrap_or(place))?,
            is_live: match tree {
                "dynamic" => true,
                "static" => false,
                _ => return None,
            },
        })
    }
}

/// The interface has words for true and false.
pub fn word(yes: bool) -> &'static str {
    if yes { "TRUE" } else { "FALSE" }
}

struct Options {
    /// Leave out what is in the folders below.
    is_flat: bool,
    has_help: bool,
    /// Only tell the numbers.
    is_short: bool,
}

impl Options {
    fn read(query: &str) -> Result<Self, Refusal> {
        let mut options = Self {
            is_flat: true,
            has_help: false,
            is_short: false,
        };
        for part in query.split('&') {
            let (name, value) = part.split_once('=').unwrap_or((part, ""));
            let option = match name {
                "FLAT" => &mut options.is_flat,
                "HELPTEXT" => &mut options.has_help,
                "HASHONLY" => &mut options.is_short,
                _ => continue,
            };
            *option = match value {
                "TRUE" => true,
                "FALSE" => false,
                _ => return Err(Refusal::INVALID_PARAMETER),
            };
        }
        Ok(options)
    }
}

/// A number for these facts. If one of them changes, it is another one, except by a chance
/// of one in four billion.
fn number(facts: Value) -> u32 {
    let sum = digest(&SHA256, facts.to_string().as_bytes());
    let start = sum.as_ref().first_chunk().copied();
    u32::from_be_bytes(start.unwrap_or_default())
}

/// Describe an entry, or everything in a folder.
pub fn list(now: &Now, place: Place, query: &str) -> Result<Fields, Refusal> {
    let Place { entry, is_live } = place;
    let reading = now.read(entry).ok_or(Refusal::URI_NOT_FOUND)?;
    let options = Options::read(query)?;
    let is_folder = matches!(entry.kind, Kind::Folder(_));
    let mut fields = Fields::new();
    if is_folder {
        fields = table().describe(entry);
    }
    if !is_live {
        // These words are English whatever language the screen has, so nothing here ever changes.
        fields.insert("HASHVAL".into(), number(ROOT.into()).into());
        if options.is_short {
            return Ok(fields);
        }
    }
    let items = if is_folder {
        below(now, place, &options)
    } else {
        vec![item(now, place, &reading, &options)]
    };
    fields.insert("ITEMS".into(), items.into());
    Ok(fields)
}

fn below(now: &Now, folder: Place, options: &Options) -> Vec<Value> {
    let entries = table().below(folder.entry).filter(|entry| !entry.unlisted);
    let items = entries.filter_map(|entry| {
        let place = Place { entry, ..folder };
        Some(item(now, place, &now.read(entry)?, options))
    });
    let mut items: Vec<_> = items.collect();
    // Home Assistant reads the names folder, while the Android handset
    // uses current_inputs. A software source has no HDMI settings page.
    if folder.entry.place() == "devices/name_input" {
        items.extend(inputs::program_entries(
            &now.tv,
            folder.is_live,
            options.is_short,
        ));
    }
    items
}

fn item(now: &Now, place: Place, reading: &Reading, options: &Options) -> Value {
    let entry = place.entry;
    let mut item = table().describe(entry);
    if place.is_live {
        item.retain(|name, _| ["CNAME", "NAME", "TYPE"].contains(&name.as_str()));
        reading.describe(entry, options, &mut item);
    }
    if options.has_help {
        item.insert("HELPTEXT".into(), "".into());
    }
    if matches!(entry.kind, Kind::Folder(_)) && !options.is_flat {
        item.insert("ITEMS".into(), below(now, place, options).into());
    }
    item.into()
}

impl Reading {
    /// What a change is based on: the value, what it can be, and whether it can be changed.
    fn number(&self, entry: &Entry) -> u32 {
        let value = match (entry.kind, &self.value) {
            // A radio network has another signal every time. Only its name counts.
            (Kind::Plain("T_AP_V1" | "T_APS_V1"), Value::Array(rows)) => {
                rows.iter().map(|row| row["NAME"].clone()).collect()
            }
            (_, value) => value.clone(),
        };
        if let Some(movie) = &self.movie {
            number(json!([
                entry.path,
                value,
                self.choices,
                self.enabled,
                movie
            ]))
        } else {
            number(json!([entry.path, value, self.choices, self.enabled]))
        }
    }

    fn describe(&self, entry: &Entry, options: &Options, item: &mut Fields) {
        let mut add = |name: &str, value: Value| item.insert(name.into(), value);
        add("HASHVAL", self.number(entry).into());
        if options.is_short {
            return;
        }
        if !matches!(entry.kind, Kind::Folder(_)) {
            add("VALUE", self.value.clone());
        }
        if let Kind::Open(_) = entry.kind {
            add("ELEMENTS", json!(self.choices));
        } else if let Some(place) = self.choices.iter().position(|word| self.value == **word) {
            add("INDEX", place.into());
        }
        for (name, applies) in [("READONLY", entry.readonly), ("HIDDEN", self.hidden)] {
            if applies {
                add(name, word(true).into());
            }
        }
        if !self.enabled {
            add("ENABLED", word(false).into());
        }
    }
}

/// The value that a change asks for. Instead of a word, a list also takes its place.
fn wanted(body: &Value, words: &[String]) -> Result<Value, Refusal> {
    if !body["VALUE"].is_null() {
        return Ok(body["VALUE"].clone());
    }
    let place = body.get("INDEX").ok_or(Refusal::INVALID_PARAMETER)?;
    if words.is_empty() {
        return Err(Refusal::NOT_SUPPORTED);
    }
    let place = place.as_u64().and_then(|place| usize::try_from(place).ok());
    let word = place.and_then(|place| words.get(place));
    Ok(word.ok_or(Refusal::OUT_OF_RANGE)?.as_str().into())
}

/// What the base has to do for a change.
fn order(tv: &State, entry: &Entry, value: &Value) -> Result<Value, Refusal> {
    let place = entry.place();
    let set = |path: &str, value: &Value| json!({"order": "set", "path": path, "value": value});
    Ok(match (entry.kind, place) {
        (Kind::Action(_), _) => {
            let plain = |mode: &str| mode.trim_end_matches('*').to_owned();
            // The base only does this to the present mode. The phone says which one it means.
            let is_present = value.as_str().map(plain) == tv.word(MODE).map(plain);
            if matches!(place, RESET_MODE | DELETE_MODE) && !is_present {
                return Err(Refusal::INVALID_PARAMETER);
            }
            json!({"order": "do", "path": place, "value": value})
        }
        (_, player::CAPTIONS) => {
            let movie = tv.caption_movie().ok_or(Refusal::URI_NOT_FOUND)?;
            let mut request = set(place, value);
            request["movie"] = movie.into();
            request["from"] = tv.word(place).ok_or(Refusal::FAILURE)?.into();
            request
        }
        (_, CURRENT_INPUT) => {
            let input = inputs::find(tv, value.as_str().unwrap_or_default());
            set(place, &input.ok_or(Refusal::INVALID_PARAMETER)?.into())
        }
        (Kind::Plain("T_DEVICE_V1"), _) => {
            let input = entry.input().unwrap_or_default();
            set(&format!("devices/{input}/name_input"), &value["NAME"])
        }
        _ => set(place, value),
    })
}

fn changed(fields: &mut Fields, entry: &Entry, after: &Reading) {
    let item = json!({"NAME": entry.label, "HASHVAL": after.number(entry)});
    fields.insert("ITEMS".into(), json!([item]));
}

pub(crate) struct CaptionChange {
    place: Place,
    movie: String,
    value: Value,
    pub next: Instant,
    until: Instant,
}

impl CaptionChange {
    /// Loading text may require a server request. Repeat the read only.
    pub(crate) fn confirm(
        mut self,
        interface: &mut Interface,
        now: Instant,
        path: &str,
    ) -> Delivery {
        let mut fields = Fields::new();
        let outcome = if now >= self.until {
            Err(Refusal::BUSY)
        } else {
            match interface.now(self.place) {
                Err(reason) => Err(reason),
                Ok(current) => match current.read(self.place.entry) {
                    Some(after) if after.movie.as_ref() != Some(&self.movie) => {
                        Err(Refusal::HASHVAL_ERROR)
                    }
                    Some(after) if after.value == self.value => {
                        changed(&mut fields, self.place.entry, &after);
                        Ok(())
                    }
                    None if current.tv.foreground() == Ok(Some(player::ID)) => {
                        self.next = self.until.min(now + Duration::from_millis(75));
                        return Delivery::Later(Pending::Captions(self));
                    }
                    _ => Err(Refusal::FAILURE),
                },
            }
        };
        Delivery::Now(Reply::new(path, outcome, fields))
    }
}

impl Interface {
    /// Everything that an answer about this place needs.
    pub fn now(&mut self, place: Place) -> Result<Now<'_>, Refusal> {
        let needs_network = network::concerns(place.entry.place());
        Ok(Now {
            tv: State::ask(&mut *self.base)?,
            network: needs_network
                .then(|| Network::ask(&mut *self.net))
                .flatten(),
            phones: &self.phones,
            device: &self.device,
        })
    }

    /// Change an entry or start something, if the request is based on what is true now.
    pub(crate) fn change_setting(
        &mut self,
        place: Place,
        body: &Value,
        fields: &mut Fields,
        sent: Instant,
    ) -> Result<Option<CaptionChange>, Refusal> {
        let now = self.now(place)?;
        let entry = place.entry;
        let before = now.read(entry).filter(|_| place.is_live);
        let before = before.ok_or(Refusal::URI_NOT_FOUND)?;
        let request = body["REQUEST"].as_str().unwrap_or_default();
        let hash = body.get("HASHVAL").ok_or(Refusal::INVALID_PARAMETER)?;
        match request {
            "MODIFY" | "ACTION" => {}
            "RESET" => return Err(Refusal::NOT_SUPPORTED),
            _ => return Err(Refusal::INVALID_PARAMETER),
        }
        let value = wanted(body, &before.choices)?;
        if matches!(entry.kind, Kind::Folder(_)) {
            return Err(Refusal::TYPE_ERROR);
        }
        if *hash != before.number(entry) {
            return Err(Refusal::HASHVAL_ERROR);
        }
        let is_action = matches!(entry.kind, Kind::Action(_));
        if !is_action && request == "ACTION" {
            return Err(Refusal::INVALID_PARAMETER);
        }
        if entry.readonly || FIXED.iter().any(|fixed| entry.place().starts_with(fixed)) {
            return Err(Refusal::READ_ONLY_ERROR);
        }
        check(entry, &value, &before.choices)?;
        match (entry.place(), now) {
            (REMOVE_PHONE, _) => {
                return self
                    .remove_phone(value.as_str().unwrap_or_default())
                    .map(|_| None);
            }
            (
                place,
                Now {
                    network: Some(network),
                    ..
                },
            ) => {
                self.change_network(&network, place, &value)?;
            }
            (_, Now { tv, .. }) => {
                let request = order(&tv, entry, &value)?;
                self.base.ask(&request)?;
                if let Some(movie) = before.movie {
                    return Ok(Some(CaptionChange {
                        place,
                        movie,
                        value,
                        next: sent,
                        until: sent + Duration::from_secs(4),
                    }));
                }
                if entry.place() == CURRENT_INPUT && request["value"] == lumo_line::hub::NAME {
                    inputs::confirm_hub(&mut *self.base)?;
                }
            }
        }
        if is_action {
            // There is no value that a new reading could show.
            return Ok(None);
        }
        let after = self.now(place)?.read(entry).ok_or(Refusal::URI_NOT_FOUND)?;
        changed(fields, entry, &after);
        Ok(None)
    }

    fn remove_phone(&mut self, id: &str) -> Result<(), Refusal> {
        if id.is_empty() {
            return Err(Refusal::INVALID_PARAMETER);
        }
        match self.phones.remove(id) {
            Ok(true) => {
                self.refresh_library();
                self.pairing.reconsider(&mut *self.base, &self.phones);
                Ok(())
            }
            Ok(false) => Err(Refusal::OUT_OF_RANGE),
            Err(_) => Err(Refusal::FAILURE),
        }
    }
}

#[cfg(test)]
pub(crate) mod original;
#[cfg(test)]
mod tests;
