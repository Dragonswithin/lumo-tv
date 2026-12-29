// SPDX-License-Identifier: GPL-2.0-or-later
//! The time zones in the menu.
//!
//! There are too many for one list, so a person chooses first a part of the world and then
//! one of its zones. Each zone shows the time that it is there now. That is how people see
//! whether they have found the right one.
//!
//! The settings of the clock are in `settings::time`. The page that sets it by hand is in
//! `date`, and all others are in `pages`.
use super::pages::{Entry, Place};
use crate::clock::zones::{self, PARTS};
use crate::language;
use crate::settings::Setting;
use crate::settings::time::TIME_ZONE;
use crate::tv::Tv;
use std::borrow::Cow;

/// The rows with the parts of the world. The last row is for a TV without a clock.
pub(super) fn parts(tv: &Tv) -> Vec<Entry> {
    let parts = (0..PARTS.len()).map(Place::Zones).map(Entry::Open);
    parts
        .chain([Entry::Value(&TIME_ZONE, tv.input(), 0)])
        .collect()
}

/// The rows with the zones of one part.
pub(super) fn zones(part: usize, tv: &Tv) -> Vec<Entry> {
    let row = |value| Entry::Value(&TIME_ZONE, tv.input(), value);
    PARTS[part].values().map(row).collect()
}

/// What the row of a part says: whether the chosen zone is there. Its name would be too
/// long.
pub(super) fn part_summary(part: usize, tv: &Tv) -> &'static str {
    let is_there = PARTS[part].values().contains(&tv.value(&TIME_ZONE));
    if is_there {
        language::say("Chosen")
    } else {
        ""
    }
}

/// What a value says beside its name: a time zone the time there. All others say nothing.
pub(super) fn note(setting: &Setting, value: i16, tv: &Tv) -> String {
    let zone = zones::find(value).filter(|_| *setting == TIME_ZONE);
    zone.map_or_else(String::new, |zone| tv.time_in(zone))
}

/// What a value of the time zone means.
pub(super) fn about_zone(value: i16) -> Cow<'static, str> {
    match zones::find(value) {
        Some(zone) => zone.about().into(),
        None => language::say("Without a time zone, the TV shows no clock.").into(),
    }
}
