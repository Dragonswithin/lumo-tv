// SPDX-License-Identifier: GPL-2.0-or-later
//! Everything that a person can set in the menu, as one list, for programs that cannot see
//! its pages. `tv::report` brings the list into the form that they read.
use super::pages::{Entry, Place};
use crate::input::Input;
use crate::settings::Setting;
use crate::settings::time::TIME_ZONE;
use crate::tv::Tv;

/// A row of the menu that has a value.
#[derive(Debug)]
pub struct Listed {
    pub what: What,
    /// The titles of the pages that lead there from the first one.
    pub pages: Vec<String>,
    pub title: String,
    pub help: String,
    /// Why it has no effect at the moment.
    pub obstacle: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Setting(&'static Setting, Input),
    InputName(Input),
    TvName,
}

/// Go through all pages. The first one repeats what people need most. That is listed for the
/// other page, which has everything that goes with it.
pub fn list(tv: &Tv) -> Vec<Listed> {
    let mut list = Vec::new();
    collect(Place::Main, &mut Vec::new(), tv, &mut list);
    list
}

fn collect(place: Place, pages: &mut Vec<String>, tv: &Tv, list: &mut Vec<Listed>) {
    for entry in place.entries(tv) {
        let what = match entry {
            // Two steps for the eyes, but one value.
            Entry::Open(Place::Parts) => What::Setting(&TIME_ZONE, tv.input()),
            Entry::Open(place) => {
                pages.push(place.title(tv));
                collect(place, pages, tv, list);
                pages.pop();
                continue;
            }
            Entry::Setting(setting, input) => What::Setting(setting, input),
            Entry::InputName(input) => What::InputName(input),
            Entry::TvName => What::TvName,
            _ => continue,
        };
        // With the arrows of the menu, a setting can do more than with its value alone. This
        // is for those who set the value.
        let (help, obstacle) = match entry {
            Entry::Setting(setting, _) => (setting.help.into(), tv.obstacle(setting)),
            _ => (entry.purpose(tv).into(), None),
        };
        list.retain(|known| known.what != what);
        list.push(Listed {
            what,
            pages: pages.clone(),
            title: entry.row(tv).title,
            help,
            obstacle,
        });
    }
}
