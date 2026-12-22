// SPDX-License-Identifier: GPL-2.0-or-later
//! The fixed part of the TV's settings: which entries exist, and the names,
//! ranges and choices that a phone sees.
//!
//! m60-d1.txt describes the M60-D1 with one line for each entry and explains its
//! format at the top. Its words are part of the SmartCast interface: phones look
//! entries up by name and send choices back letter by letter, in the language of
//! the TV's menus. The table is read once. A mistake in it ends the program at
//! the first use, which tests/settings.rs would show first.
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

pub const ROOT: &str = "tv_settings";
const ROOT_LABEL: Words = [
    "Display Settings",
    "Preferencias de Pantalla",
    "Paramètres L'écran",
];
/// English, Spanish and French, in the order of the TV's own language setting.
pub const LANGUAGES: usize = 3;
pub const ACTION: &str = "T_ACTION_V1";
/// The same word or words in each language.
pub type Words = [&'static str; LANGUAGES];

static TABLE: LazyLock<Table> =
    LazyLock::new(|| Table::parse(include_str!("m60-d1.txt")).expect("settings/m60-d1.txt"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Has entries of its own. The word is its type on the wire.
    Folder(&'static str),
    Number {
        low: i64,
        high: i64,
    },
    /// A number that can go both ways from 0, with names for both ends if any.
    Scale {
        low: i64,
        high: i64,
        ends: Option<(&'static str, &'static str)>,
    },
    /// One choice of a fixed list, by its position in `Table::lists`.
    List(usize),
    /// One choice of a list that only the TV knows.
    Open,
    /// Something to start. The word is the type of the value it needs.
    Action(&'static str),
    /// Any other value, by its type on the wire.
    Plain(&'static str),
}

#[derive(Debug)]
pub struct Entry {
    /// Complete, like `tv_settings/audio/volume`. The TV uses the same path.
    pub path: String,
    pub label: Words,
    pub kind: Kind,
    /// The TV's own grouping of entries. Empty for the few without one.
    pub group: &'static str,
    pub readonly: bool,
    pub disabled: bool,
    pub hidden: bool,
    /// Positions of the entries directly below, in the order of the file.
    pub below: Vec<usize>,
}

pub struct List {
    name: &'static str,
    words: [Vec<&'static str>; LANGUAGES],
}

pub struct Table {
    entries: Vec<Entry>,
    lists: Vec<List>,
}

/// The table of the M60-D1.
pub fn table() -> &'static Table {
    &TABLE
}

/// `one | uno | un`. One part is enough if the languages agree.
fn languages(text: &'static str) -> Option<Words> {
    let parts: Vec<_> = text.split(" | ").collect();
    match parts[..] {
        [same] => Some([same; LANGUAGES]),
        _ => parts.try_into().ok(),
    }
}

fn range(text: &str) -> Option<(i64, i64)> {
    let (low, high) = text.split_once("..")?;
    let (low, high) = (low.parse().ok()?, high.parse().ok()?);
    (low < high).then_some((low, high))
}

impl Table {
    pub fn parse(text: &'static str) -> Option<Self> {
        let root = Entry {
            path: ROOT.to_owned(),
            label: ROOT_LABEL,
            kind: Kind::Folder("T_MENU_V1"),
            group: "",
            readonly: false,
            disabled: false,
            hidden: false,
            below: Vec::new(),
        };
        let mut table = Self {
            entries: vec![root],
            lists: Vec::new(),
        };
        // The folders around the current line, each with the group for its entries.
        let mut around = vec![(0, "")];
        for line in text.lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(list) = line.strip_prefix("list ") {
                table.lists.push(List::parse(list)?);
                continue;
            }
            let body = line.trim_start_matches(' ');
            let depth = (line.len() - body.len()) / 2;
            around.truncate(depth + 1);
            let &(folder, group) = around.get(depth)?;
            let (entry, inner) = table.entry(&table.entries[folder].path, group, body)?;
            if table.find(&entry.path).is_some() {
                return None;
            }
            let place = table.entries.len();
            if matches!(entry.kind, Kind::Folder(_)) {
                around.push((place, inner));
            }
            table.entries[folder].below.push(place);
            table.entries.push(entry);
        }
        Some(table)
    }

    /// One line of the file, and the group for entries below it.
    fn entry(
        &self,
        folder: &str,
        group: &'static str,
        line: &'static str,
    ) -> Option<(Entry, &'static str)> {
        let (name, rest) = line.split_once(" \"")?;
        let (label, rest) = rest.split_once('"')?;
        let mut words = rest.split_whitespace().peekable();
        let kind = match words.next()? {
            "menu" => Kind::Folder("T_MENU_V1"),
            "matrix" => Kind::Folder("T_MATRIX_V1"),
            "header" => Kind::Folder("T_HEADER_V1"),
            "row" => Kind::Folder("T_ROW_V1"),
            "open" => Kind::Open,
            "action" => Kind::Action(words.next_if(|w| w.starts_with("T_")).unwrap_or(ACTION)),
            "list" => {
                let wanted = words.next()?;
                Kind::List(self.lists.iter().position(|list| list.name == wanted)?)
            }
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
        let mut entry = Entry {
            path: format!("{folder}/{name}"),
            label: languages(label)?,
            kind,
            group,
            readonly: false,
            disabled: false,
            hidden: false,
            below: Vec::new(),
        };
        let mut inner = group;
        for word in words {
            match word {
                "readonly" => entry.readonly = true,
                "disabled" => entry.disabled = true,
                "hidden" => entry.hidden = true,
                "[-]" => entry.group = "",
                _ => {
                    let name = word.strip_prefix('[')?.strip_suffix(']')?;
                    if let Some(name) = name.strip_prefix('>') {
                        inner = name;
                    } else {
                        (entry.group, inner) = (name, name);
                    }
                }
            }
        }
        Some((entry, inner))
    }

    pub fn find(&self, path: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.path == path)
    }

    pub fn below(&self, folder: &Entry) -> impl Iterator<Item = &Entry> {
        folder.below.iter().map(|&place| &self.entries[place])
    }

    /// The choices of an entry with a fixed list, as the TV's menus spell them.
    pub fn choices(&self, entry: &Entry, language: usize) -> Option<&[&'static str]> {
        let Kind::List(place) = entry.kind else {
            return None;
        };
        Some(&self.lists[place].words[language])
    }

    /// A list by its name in the file, for lists that no single entry owns.
    pub fn words(&self, name: &str, language: usize) -> &[&'static str] {
        let list = self.lists.iter().find(|list| list.name == name);
        &list.expect("a list of m60-d1.txt").words[language]
    }

    /// Everything about an entry that does not depend on its value.
    pub fn describe(&self, entry: &Entry, language: usize) -> Map<String, Value> {
        let mut item = Map::new();
        let mut add = |name: &str, value: Value| item.insert(name.to_owned(), value);
        add("CNAME", entry.name().into());
        add("NAME", entry.label[language].into());
        add("TYPE", entry.wire().into());
        if !entry.group.is_empty() {
            add("GROUP", entry.group.into());
        }
        if let Kind::Number { low, high } | Kind::Scale { low, high, .. } = entry.kind {
            add("MINIMUM", low.into());
            add("MAXIMUM", high.into());
            add("INCREMENT", 1.into());
        }
        if let Kind::Scale { ends, .. } = entry.kind {
            add("CENTER", 0.into());
            if let Some((down, up)) = ends {
                add("DECMARKER", down.into());
                add("INCMARKER", up.into());
            }
        }
        if let Some(words) = self.choices(entry, language) {
            add("ELEMENTS", json!(words));
        }
        if let Kind::Action(value) = entry.kind
            && value != ACTION
        {
            add("VALUE", value.into());
        }
        if let Some(input) = entry.input().filter(|_| entry.wire() == "T_DEVICE_V1") {
            add("SURI", format!("/state/devices/name_input/{input}").into());
        }
        item
    }
}

impl List {
    /// `name = one/two | uno/dos | un/deux`
    fn parse(line: &'static str) -> Option<Self> {
        let (name, words) = line.split_once(" = ")?;
        let words = languages(words)?.map(|part| part.split('/').collect::<Vec<_>>());
        let size = words[0].len();
        (size > 1 && words.iter().all(|part| part.len() == size)).then_some(Self { name, words })
    }
}

impl Entry {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or_default()
    }

    /// The path below `tv_settings/`, as the rules name entries.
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
            Kind::Open => "T_LIST_X_V1",
            Kind::Action(_) => ACTION,
        }
    }
}
