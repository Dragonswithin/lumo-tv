// SPDX-License-Identifier: GPL-2.0-or-later
//! The fixed part of the TV's settings: the entries that the interface knows, and the
//! names, ranges and choices that a phone sees.
//!
//! m60-d1.txt has a line for each entry and explains its form at the top. Phones find an
//! entry by its name and send a choice back letter by letter, so the words have to stay as
//! they are. The table is read once. A mistake in it ends the program at the first use,
//! which every test of the settings would show.
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

pub const ROOT: &str = "tv_settings";
pub const ACTION: &str = "T_ACTION_V1";

static TABLE: LazyLock<Table> =
    LazyLock::new(|| Table::read(include_str!("m60-d1.txt")).expect("settings/m60-d1.txt"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Has entries of its own. The word is its type on the wire.
    Folder(&'static str),
    Number {
        low: i64,
        high: i64,
    },
    /// A number that can go both ways from 0, with names for both ends if there are any.
    Scale {
        low: i64,
        high: i64,
        ends: Option<(&'static str, &'static str)>,
    },
    /// One word of a fixed list, by its place in `Table::lists`.
    List(usize),
    /// One word of a list that can become longer. If the TV does not tell its words, they
    /// are at this place in `Table::lists`.
    Open(Option<usize>),
    /// Something to start. The word is the type of the value that it needs.
    Action(&'static str),
    /// Any other value, by its type on the wire.
    Plain(&'static str),
}

#[derive(Debug)]
pub struct Entry {
    /// Complete, like `tv_settings/audio/volume`.
    pub path: String,
    pub label: &'static str,
    pub kind: Kind,
    pub readonly: bool,
    pub disabled: bool,
    pub hidden: bool,
    /// Whether it is also hidden while something else keeps it from working.
    pub vanishes: bool,
    /// A folder that answers, although no other folder lists it.
    pub unlisted: bool,
    /// The places of the entries directly below, in the order of the file.
    below: Vec<usize>,
}

pub struct Table {
    entries: Vec<Entry>,
    lists: Vec<(&'static str, Vec<&'static str>)>,
}

/// The table of the M60-D1.
pub fn table() -> &'static Table {
    &TABLE
}

fn range(text: &str) -> Option<(i64, i64)> {
    let (low, high) = text.split_once("..")?;
    let (low, high) = (low.parse().ok()?, high.parse().ok()?);
    (low < high).then_some((low, high))
}

impl Table {
    fn read(text: &'static str) -> Option<Self> {
        let mut table = Self {
            entries: vec![Entry::new(
                ROOT.into(),
                "Display Settings",
                Kind::Folder("T_MENU_V1"),
            )],
            lists: Vec::new(),
        };
        // The places of the folders around the present line.
        let mut around = vec![0];
        for line in text.lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(list) = line.strip_prefix("list ") {
                let (name, words) = list.split_once(" = ")?;
                table.lists.push((name, words.split('/').collect()));
                continue;
            }
            let body = line.trim_start_matches(' ');
            around.truncate((line.len() - body.len()) / 2 + 1);
            let &folder = around.last()?;
            let entry = table.entry(&table.entries[folder].path, body)?;
            if table.find(&entry.path).is_some() {
                return None;
            }
            let place = table.entries.len();
            if matches!(entry.kind, Kind::Folder(_)) {
                around.push(place);
            }
            table.entries[folder].below.push(place);
            table.entries.push(entry);
        }
        Some(table)
    }

    /// The entry of one line.
    fn entry(&self, folder: &str, line: &'static str) -> Option<Entry> {
        let (name, rest) = line.split_once(" \"")?;
        let (label, rest) = rest.split_once('"')?;
        let mut words = rest.split_whitespace().peekable();
        let kind = match words.next()? {
            "menu" => Kind::Folder("T_MENU_V1"),
            "matrix" => Kind::Folder("T_MATRIX_V1"),
            "header" => Kind::Folder("T_HEADER_V1"),
            "row" => Kind::Folder("T_ROW_V1"),
            "open" => {
                let list = words.peek().and_then(|name| self.list(name));
                words.next_if(|_| list.is_some());
                Kind::Open(list)
            }
            "action" => Kind::Action(words.next_if(|w| w.starts_with("T_")).unwrap_or(ACTION)),
            "list" => Kind::List(self.list(words.next()?)?),
            "scale" => {
                let (low, high) = range(words.next()?)?;
                let ends = words.next_if(|w| w.contains('/'));
                let ends = ends.and_then(|word| word.split_once('/'));
                Kind::Scale { low, high, ends }
            }
            wire if wire.starts_with("T_") => Kind::Plain(wire),
            numbers => {
                let (low, high) = range(numbers)?;
                Kind::Number { low, high }
            }
        };
        let mut entry = Entry::new(format!("{folder}/{name}"), label, kind);
        for word in words {
            match word {
                "readonly" => entry.readonly = true,
                "disabled" => entry.disabled = true,
                "hidden" => entry.hidden = true,
                "vanishes" => entry.vanishes = true,
                "unlisted" => entry.unlisted = true,
                _ => return None,
            }
        }
        Some(entry)
    }

    fn list(&self, wanted: &str) -> Option<usize> {
        self.lists.iter().position(|(name, _)| *name == wanted)
    }

    pub fn find(&self, path: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.path == path)
    }

    pub fn below(&self, folder: &Entry) -> impl Iterator<Item = &Entry> {
        folder.below.iter().map(|&place| &self.entries[place])
    }

    /// The words of an entry with a list, unless only the TV knows them.
    pub fn words(&self, entry: &Entry) -> &[&'static str] {
        match entry.kind {
            Kind::List(place) | Kind::Open(Some(place)) => &self.lists[place].1,
            _ => &[],
        }
    }

    /// The picture modes that every M60-D1 has.
    pub fn picture_modes(&self) -> &[&'static str] {
        let mut lists = self.lists.iter();
        let list = lists.find(|(name, _)| *name == "picture_presets");
        list.map_or(&[], |(_, words)| words)
    }

    /// Everything about an entry that does not depend on its value.
    pub fn describe(&self, entry: &Entry) -> Map<String, Value> {
        let mut item = Map::new();
        let mut add = |name: &str, value: Value| item.insert(name.into(), value);
        add("CNAME", entry.name().into());
        add("NAME", entry.label.into());
        add("TYPE", entry.wire().into());
        match entry.kind {
            Kind::Number { low, high } | Kind::Scale { low, high, .. } => {
                add("MINIMUM", low.into());
                add("MAXIMUM", high.into());
                add("INCREMENT", 1.into());
            }
            Kind::List(_) => {
                add("ELEMENTS", json!(self.words(entry)));
            }
            Kind::Action(value) if value != ACTION => {
                add("VALUE", value.into());
            }
            _ => {}
        }
        if let Kind::Scale { ends, .. } = entry.kind {
            add("CENTER", 0.into());
            if let Some((down, up)) = ends {
                add("DECMARKER", down.into());
                add("INCMARKER", up.into());
            }
        }
        if let Some(input) = entry.input().filter(|_| entry.wire() == "T_DEVICE_V1") {
            add("SURI", format!("/state/devices/name_input/{input}").into());
        }
        item
    }
}

impl Entry {
    fn new(path: String, label: &'static str, kind: Kind) -> Self {
        Self {
            path,
            label,
            kind,
            readonly: false,
            disabled: false,
            hidden: false,
            vanishes: false,
            unlisted: false,
            below: Vec::new(),
        }
    }

    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or_default()
    }

    /// The folder of the entry. The root is its own.
    pub fn folder(&self) -> &str {
        self.path
            .rsplit_once('/')
            .map_or(ROOT, |(folder, _)| folder)
    }

    /// The path below `tv_settings/`, as the programs of Lumo name a setting.
    pub fn place(&self) -> &str {
        self.path.split_once('/').map_or("", |(_, place)| place)
    }

    /// The input that an entry of the input settings is about.
    pub fn input(&self) -> Option<&str> {
        let place = self.place().strip_prefix("devices/")?;
        let place = place.strip_prefix("name_input/").unwrap_or(place);
        place.split('/').next()
    }

    pub fn wire(&self) -> &'static str {
        match self.kind {
            Kind::Folder(wire) | Kind::Plain(wire) => wire,
            Kind::Number { .. } => "T_VALUE_V1",
            Kind::Scale { .. } => "T_VALUE_ABS_V1",
            Kind::List(_) => "T_LIST_V1",
            Kind::Open(_) => "T_LIST_X_V1",
            Kind::Action(_) => ACTION,
        }
    }
}
