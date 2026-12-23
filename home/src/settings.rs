// SPDX-License-Identifier: GPL-2.0-or-later
//! The TV's settings as a paired phone lists and changes them.
//!
//! `answer` turns one `/menu_native/` request into its reply. Names, ranges and
//! choices come from Lumo's own table (settings/table.rs), values from the TV
//! through `Tv`, and settings/rules.rs tells which entries can be changed at the
//! moment. A new value has to pass settings/check.rs. Nothing is kept between
//! requests, so an answer always describes values that were read for it.
//!
//! A change names the reading it is based on, by its number (`HASHVAL`). It is
//! only passed on while a fresh reading still has that number, and the reply
//! has the number of a new reading. A change to the value that the TV shows already
//! is passed on as well, because what it shows can be out of date. Numbers of folders
//! say nothing about their contents. A failed reading marks its own entry and leaves
//! the others alone.
//!
//! One change is refused because it breaks the picture of a PC. `keep_picture` is for the
//! case that a new picture mode or the TV's own menu has brought the TV into the same state.
//!
//! The interface also has a request to give an entry its first value (`RESET`).
//! It is refused here. The TV's own library damages memory that it shares with
//! the TV's interface when it carries out that call, and after two more changes
//! no manager works until the TV starts again. Known clients do not send it.
//!
//! This module does no I/O and does not know who is asking. The caller must have
//! checked the phone's pairing, and must not log bodies or replies.
mod check;
mod rules;
mod table;

use crate::status::Refusal;
use crate::tv::{INPUTS, Reading, Reply, Tv};
use check::check;
use rules::{Facts, State, allowed, label, remedy, state};
use serde_json::{Map, Value, json};
use table::{ACTION, Entry, Kind, ROOT, table};

const PREFIX: &str = "/menu_native/";
/// The TV's number for the type of a truth value.
const BOOLEAN: u8 = 2;
/// Entries that the TV changes only along with others. Their listing does not say so.
const KEPT_BY_THE_TV: [&str; 4] = [
    "devices/current_inputs",
    "network/hidden_network_info/",
    "network/manual_setup_info/",
    "system/mobile_devices/paired_devices",
];

/// A live entry as this request found it.
struct Live {
    reading: Result<Reading, Refusal>,
    state: State,
    label: String,
}

struct Options {
    flat: bool,
    help: bool,
    hash_only: bool,
}

/// Answer a request, or return `None` if its path is not about settings.
pub fn answer(tv: &mut impl Tv, method: &str, uri: &str, body: &[u8]) -> Option<Reply> {
    let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
    let (tree, place) = path.strip_prefix(PREFIX)?.split_once('/')?;
    // Only the root may end with a slash, like in the original interface.
    let root = place.strip_suffix('/').filter(|&name| name == ROOT);
    let entry = table().find(root.unwrap_or(place));
    let live = match tree {
        "dynamic" => Some(true),
        "static" => Some(false),
        _ => None,
    };
    let mut reply = Map::new();
    let outcome = match (entry.zip(live), method) {
        (Some((entry, live)), "GET") => {
            let mut facts = Facts::new(tv);
            Options::parse(query).map(|options| list(&mut facts, entry, live, &options, &mut reply))
        }
        (Some((entry, true)), "PUT") => match serde_json::from_slice(body) {
            Ok(body) => change(tv, entry, &body, &mut reply),
            Err(_) => return Some(Reply::unreadable(path)),
        },
        (_, "GET" | "PUT") => Err(Refusal::URI_NOT_FOUND),
        _ => Err(Refusal::NOT_SUPPORTED),
    };
    Some(Reply::new(path, outcome, reply))
}

/// The names of the TV's own picture modes, in the language of its menus.
pub(crate) fn picture_modes(tv: &mut impl Tv) -> &'static [&'static str] {
    let language = Facts::new(tv).language();
    table().words("picture_presets", language)
}

/// Turn Game Low Latency on if the picture on the screen is broken without it. Whoever
/// notices a new picture mode has to call this, because each mode has its own value for it,
/// and also whoever notices that someone uses the TV's own menu, which knows no `allowed`.
pub fn keep_picture(tv: &mut impl Tv) -> Result<(), Refusal> {
    match remedy(&mut Facts::new(tv)) {
        Some((entry, on)) => store(tv, entry, &on, &[]),
        None => Ok(()),
    }
}

/// The interface writes truth values as words.
fn word(yes: bool) -> &'static str {
    if yes { "TRUE" } else { "FALSE" }
}

impl Options {
    fn parse(query: &str) -> Result<Self, Refusal> {
        let mut found = Self {
            flat: true,
            help: false,
            hash_only: false,
        };
        for part in query.split('&') {
            let (name, value) = part.split_once('=').unwrap_or((part, ""));
            let option = match name {
                "FLAT" => &mut found.flat,
                "HELPTEXT" => &mut found.help,
                "HASHONLY" => &mut found.hash_only,
                _ => continue,
            };
            *option = match value {
                "TRUE" => true,
                "FALSE" => false,
                _ => return Err(Refusal::INVALID_PARAMETER),
            };
        }
        Ok(found)
    }

    fn describe(&self) -> Value {
        json!({"FLAT": word(self.flat), "HELPTEXT": word(self.help), "HASHONLY": word(self.hash_only)})
    }
}

/// 32-bit FNV-1a, which the interface uses for its numbers. It goes by letters
/// and not by bytes, which matters for words like Español.
fn number(text: &str) -> u32 {
    text.chars().fold(0x811C_9DC5, |hash, letter| {
        (hash ^ u32::from(letter)).wrapping_mul(0x0100_0193)
    })
}

/// The numbers of a folder and of all folders around it.
fn around(folder: &str) -> Value {
    let whole = std::iter::successors(Some(folder), |path| Some(path.rsplit_once('/')?.0));
    whole.map(number).collect()
}

/// A listing of one folder, or a single entry.
fn list<T: Tv>(
    facts: &mut Facts<T>,
    entry: &Entry,
    live: bool,
    options: &Options,
    reply: &mut Map<String, Value>,
) {
    let folder = matches!(entry.kind, Kind::Folder(_));
    if folder {
        let mut head = table().describe(entry, facts.language());
        for name in ["CNAME", "NAME", "TYPE", "GROUP"] {
            if let Some(value) = head.remove(name) {
                reply.insert(name.to_owned(), value);
            }
        }
    }
    let mut add = |name: &str, value: Value| reply.insert(name.to_owned(), value);
    add("PARAMETERS", options.describe());
    if live {
        let nearest = entry.path.rsplit_once('/').filter(|_| !folder);
        add(
            "HASHLIST",
            around(nearest.map_or(&entry.path, |(path, _)| path)),
        );
    } else {
        // The fixed listing only changes with the language.
        add(
            "HASHVAL",
            number(&format!("{ROOT}{}", facts.language())).into(),
        );
        if options.hash_only {
            return;
        }
    }
    if folder && !state(facts, entry).enabled {
        add("ENABLED", word(false).into());
    }
    let items = if folder {
        below(facts, entry, live, options)
    } else {
        json!([item(facts, entry, live, options)])
    };
    add("ITEMS", items);
}

fn below<T: Tv>(facts: &mut Facts<T>, folder: &Entry, live: bool, options: &Options) -> Value {
    let entries = table().below(folder);
    entries
        .map(|entry| item(facts, entry, live, options))
        .collect()
}

fn item<T: Tv>(facts: &mut Facts<T>, entry: &Entry, live: bool, options: &Options) -> Value {
    let language = facts.language();
    let mut item = table().describe(entry, language);
    if options.help {
        item.insert("HELPTEXT".to_owned(), "".into());
    }
    if live {
        item.retain(|name, _| matches!(name.as_str(), "CNAME" | "TYPE" | "HELPTEXT"));
        Live::read(facts, entry).describe(entry, language, options, &mut item);
    }
    if matches!(entry.kind, Kind::Folder(_)) && !options.flat {
        item.insert("ITEMS".to_owned(), below(facts, entry, live, options));
    }
    item.into()
}

impl Live {
    fn read<T: Tv>(facts: &mut Facts<T>, entry: &Entry) -> Self {
        Self {
            reading: value(facts, entry),
            state: state(facts, entry),
            label: label(facts, entry),
        }
    }

    /// The number of this reading. It changes with the value, the choices of an
    /// open list, and whether the entry can be used. An action counts by its type.
    fn number(&self, entry: &Entry) -> Option<u32> {
        let enabled = if self.state.enabled { "True" } else { "False" };
        let reading = self.reading.as_ref().ok()?;
        let value = match (entry.kind, &reading.value) {
            (Kind::Folder(_), _) => return Some(number(&entry.path)),
            (Kind::Action(_), _) => ACTION.to_owned(),
            (_, Value::Null) => return None,
            (_, Value::String(text)) => text.clone(),
            (_, other) => other.to_string(),
        };
        // The TV also names the choices of some fixed lists. Those do not count.
        let choices = match entry.kind {
            Kind::Open => reading.choices.concat(),
            _ => String::new(),
        };
        Some(number(&format!("{}{choices}{value}{enabled}", entry.path)))
    }

    fn describe(
        &self,
        entry: &Entry,
        language: usize,
        options: &Options,
        item: &mut Map<String, Value>,
    ) {
        let mut add = |name: &str, value: Value| item.insert(name.to_owned(), value);
        add("NAME", self.label.as_str().into());
        if let Err(refusal) = &self.reading {
            add("STATUS", refusal.words());
        }
        if let Some(number) = self.number(entry) {
            add("HASHVAL", number.into());
        }
        if options.hash_only {
            return;
        }
        if let Ok(reading) = &self.reading
            && !matches!(entry.kind, Kind::Folder(_))
        {
            add("VALUE", reading.value.clone());
            let words = table().choices(entry, language).unwrap_or_default();
            if let Some(at) = words.iter().position(|word| reading.value == *word) {
                add("INDEX", at.into());
            }
            if entry.kind == Kind::Open {
                add("ELEMENTS", json!(reading.choices));
            }
        }
        for (name, applies) in [("READONLY", entry.readonly), ("HIDDEN", self.state.hidden)] {
            if applies {
                add(name, word(true).into());
            }
        }
        if !self.state.enabled {
            add("ENABLED", word(false).into());
        }
    }
}

/// Read an entry's value. Three kinds are not values of the TV on their own, and
/// a PIN stays with the TV.
fn value<T: Tv>(facts: &mut Facts<T>, entry: &Entry) -> Result<Reading, Refusal> {
    match (entry.kind, entry.name()) {
        (Kind::Folder(_), _) => Ok(Reading::default()),
        (Kind::Action(kind), _) => Ok(Value::from(kind).into()),
        (Kind::Plain("T_PIN_V1"), _) => Ok(Value::from("").into()),
        (_, "current_inputs") => facts.read(INPUTS),
        (Kind::List(_), "hide_input") => {
            let language = facts.language();
            let words = table().choices(entry, language).unwrap_or_default();
            let inputs = facts.read(INPUTS)?.value;
            let mut rows = inputs.as_array().into_iter().flatten();
            let input = rows
                .find(|row| row["CNAME"].as_str() == entry.input())
                .ok_or(Refusal::FAILURE)?;
            Ok(Value::from(words[usize::from(input["VISIBLE"] == false)]).into())
        }
        _ => facts.read(&entry.path),
    }
}

/// The words that an entry can have now, in the language of the TV's menus.
fn choices<T: Tv>(facts: &mut Facts<T>, entry: &Entry) -> Vec<String> {
    if entry.kind == Kind::Open {
        let reading = facts.read(&entry.path);
        return reading.map(|r| r.choices).unwrap_or_default();
    }
    let words = table().choices(entry, facts.language()).unwrap_or_default();
    words.iter().map(|&word| word.to_owned()).collect()
}

/// The value that a change asks for. A list also accepts the position of a word.
fn wanted<T: Tv>(facts: &mut Facts<T>, entry: &Entry, body: &Value) -> Result<Value, Refusal> {
    if let Some(value) = body.get("VALUE").filter(|value| !value.is_null()) {
        return Ok(value.clone());
    }
    let position = body.get("INDEX").ok_or(Refusal::INVALID_PARAMETER)?;
    let words = choices(facts, entry);
    if words.is_empty() {
        return Err(Refusal::NOT_SUPPORTED);
    }
    let position = position.as_u64().and_then(|at| usize::try_from(at).ok());
    let word = position.and_then(|at| words.get(at));
    Ok(word.ok_or(Refusal::OUT_OF_RANGE)?.as_str().into())
}

/// Give the TV a new value. It keeps the visibility of an input with its inputs.
fn store(
    tv: &mut impl Tv,
    entry: &Entry,
    value: &Value,
    choices: &[String],
) -> Result<(), Refusal> {
    if entry.name() != "hide_input" {
        return tv.write(&entry.path, entry.wire(), value);
    }
    let shown = choices.first().is_some_and(|visible| value == visible);
    let property =
        json!({"CNAME": entry.input(), "PROPERTY": "VISIBLE", "TYPE": BOOLEAN, "VALUE": shown});
    tv.write("system/input/visible", "T_INPUT_PROPERTY_V1", &property)
}

fn change<T: Tv>(
    tv: &mut T,
    entry: &Entry,
    body: &Value,
    reply: &mut Map<String, Value>,
) -> Result<(), Refusal> {
    let request = body["REQUEST"].as_str().unwrap_or_default();
    let hash = body.get("HASHVAL").ok_or(Refusal::INVALID_PARAMETER)?;
    match request {
        "MODIFY" | "ACTION" => {}
        "RESET" => return Err(Refusal::NOT_SUPPORTED),
        _ => return Err(Refusal::INVALID_PARAMETER),
    }
    let mut facts = Facts::new(tv);
    let value = wanted(&mut facts, entry, body)?;
    let understood = json!({"REQUEST": request, "VALUE": value, "HASHVAL": hash});
    reply.insert("PARAMETERS".to_owned(), understood);
    if matches!(entry.kind, Kind::Folder(_)) {
        return Err(Refusal::TYPE_ERROR);
    }
    facts.pin(entry)?;
    let before = Live::read(&mut facts, entry);
    before.reading.clone()?;
    if before.number(entry).map(Value::from).as_ref() != Some(hash) {
        return Err(Refusal::HASHVAL_ERROR);
    }
    let words = choices(&mut facts, entry);
    let mut kept = KEPT_BY_THE_TV.iter();
    match (request, entry.kind) {
        // An action has no value that a new reading could confirm.
        ("MODIFY" | "ACTION", Kind::Action(_)) => {
            check(entry, &value, &words)?;
            return store(tv, entry, &value, &words);
        }
        ("ACTION", _) => return Err(Refusal::INVALID_PARAMETER),
        _ if entry.readonly || kept.any(|place| entry.place().starts_with(place)) => {
            return Err(Refusal::READ_ONLY_ERROR);
        }
        _ => {
            check(entry, &value, &words)?;
            allowed(&mut facts, entry, &value)?;
            store(tv, entry, &value, &words)?;
        }
    }
    let mut facts = Facts::new(tv);
    let after = Live::read(&mut facts, entry);
    let item = json!({"NAME": after.label, "HASHVAL": after.number(entry)});
    reply.insert("ITEMS".to_owned(), json!([item]));
    let folder = entry
        .path
        .rsplit_once('/')
        .map_or(ROOT, |(folder, _)| folder);
    reply.insert("HASHLIST".to_owned(), around(folder));
    Ok(())
}
