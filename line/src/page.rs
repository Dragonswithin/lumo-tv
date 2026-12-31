// SPDX-License-Identifier: GPL-2.0-or-later
//! A page that a program brings along for the menu of the TV.
//!
//! The base draws the menu and knows the keys. What is on such a page only its program
//! knows: which radio networks there are, or which phones are paired. So the base asks the
//! program again and again while the page is on the screen, and tells it what a person has
//! done there. Nothing is announced beforehand, so either of the two can start again at any
//! time.
//!
//! These are the orders of the base, see `Order`:
//!
//! - `{"order":"page","page":"wifi"}` asks for a page. The first one has an empty name.
//! - `{"order":"choose","page":"wifi","row":"on","value":true}` says that a person has
//!   chosen a row. The `value` is what a switch has to become or the text that somebody has
//!   typed, and it is missing for an action.
//!
//! The answer to the first one is a line for the page and then one for each row:
//!
//! - `{"page":"wifi","title":"Wi-Fi","about":"","summary":"Home"}`, see `Page`.
//! - `{"row":"ID","title":"...","help":"...","obstacle":"..."}` with one of these, see
//!   `Value`: `"fact":"text"`, `"opens":"ID"` with a `"summary"`, `"switch":true`,
//!   `"chosen":true` with a `"note"`, `"asks":"title"` with `"text"`, `"shortest"`,
//!   `"longest"` and `"secret"`, `"leaves":true`, `"photo":"NAME"` with `"number"` and `"count"`, or
//!   nothing for an action. An optional `"art"` names a picture, supplied by `player::art`.
//!   An optional `"progress"` is the percentage of a title already played, from 1 to 99.
//!
//! The second one ends when the program has taken it. If the effect takes longer, the page
//! shows it. `{"go":"ID"}` before the end names the page that has to be on the screen now,
//! and a reason for `failed` is a sentence for the person.
//!
//! Whoever reads a page trusts nothing: texts are cut, and rows without the right form are
//! left out.
use crate::json::{self, Value as Json};
use std::collections::HashSet;
use std::fmt;

/// The Network page with live counters. The empty page still serves the System summary.
/// Base appends a visit number so reopening the page starts a new count.
/// A program that does not know it yet answers `failed`, and Base takes the empty page then.
pub const NETWORK_DROPS: &str = "drops ";

/// A whole library is one list: up to the 5,000 entries of `lumo-player` and a few rows around
/// them. The reader of an answer has to take this many, see `client`.
const MOST_ROWS: usize = 5104;
/// In letters. The menu has no room for more.
pub(crate) const LONGEST_TITLE: usize = 64;
const LONGEST_HELP: usize = 240;
/// The reason of a refusal comes over the picture for a few seconds.
pub(crate) const LONGEST_WHY: usize = 80;
/// The limits for a text that somebody has to type.
const LONGEST_TEXT: usize = 128;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub title: String,
    /// What the page is about, below its title. May be empty.
    pub about: String,
    /// The state in a word or two, for the row that opens the page. May be empty.
    pub summary: String,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// By this name the program knows the row again. No other row of the page has it.
    pub id: String,
    pub title: String,
    /// A sentence or two about it. May be empty.
    pub help: String,
    /// Why it has no effect at the moment, or nothing.
    pub obstacle: String,
    pub value: Value,
    /// The name of its picture, or nothing.
    pub art: String,
    /// How far into an unfinished title, when known. Older pages omit it.
    pub progress: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// Something to read.
    Fact(String),
    /// Opens the page with this name.
    Page {
        id: String,
        summary: String,
    },
    Switch(bool),
    /// One of several values, of which one is chosen. To choose it is an action.
    Pick {
        chosen: bool,
        note: String,
    },
    /// Asks for a text.
    Text(Question),
    /// Something that the program does.
    Action,
    /// Goes back to the page before and changes nothing.
    Leave,
    /// Shows a picture on the whole screen. The program hears nothing of that.
    Photo(Photo),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Photo {
    /// It names the same picture as `Row::art`, only larger.
    pub name: String,
    /// Which one it is, from one on, and how many there are. A page can have a part of them.
    pub number: usize,
    pub count: usize,
}

/// What the keyboard on the screen asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub title: String,
    /// The text to begin with.
    pub text: String,
    /// How many letters it needs and how many it can have.
    pub shortest: usize,
    pub longest: usize,
    /// Nobody else should read it.
    pub secret: bool,
}

impl Row {
    pub fn new(id: &str, title: &str, value: Value) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            help: String::new(),
            obstacle: String::new(),
            value,
            art: String::new(),
            progress: None,
        }
    }

    pub fn with_help(self, help: &str) -> Self {
        Self {
            help: help.into(),
            ..self
        }
    }

    pub fn with_art(self, art: Option<&str>) -> Self {
        Self {
            art: art.unwrap_or_default().into(),
            ..self
        }
    }

    pub fn with_progress(self, progress: Option<u8>) -> Self {
        Self {
            progress: progress.filter(|p| (1..=99).contains(p)),
            ..self
        }
    }

    fn line(&self) -> String {
        let mut fields = vec![
            ("row", self.id.as_str().into()),
            ("title", self.title.as_str().into()),
            ("help", self.help.as_str().into()),
            ("obstacle", self.obstacle.as_str().into()),
        ];
        match &self.value {
            Value::Fact(text) => fields.push(("fact", text.as_str().into())),
            Value::Page { id, summary } => {
                fields.push(("opens", id.as_str().into()));
                fields.push(("summary", summary.as_str().into()));
            }
            Value::Switch(on) => fields.push(("switch", (*on).into())),
            Value::Pick { chosen, note } => {
                fields.push(("chosen", (*chosen).into()));
                fields.push(("note", note.as_str().into()));
            }
            Value::Text(question) => fields.extend([
                ("asks", question.title.as_str().into()),
                ("text", question.text.as_str().into()),
                ("shortest", (question.shortest as i64).into()),
                ("longest", (question.longest as i64).into()),
                ("secret", question.secret.into()),
            ]),
            Value::Action => {}
            Value::Leave => fields.push(("leaves", true.into())),
            Value::Photo(photo) => fields.extend([
                ("photo", photo.name.as_str().into()),
                ("number", (photo.number as i64).into()),
                ("count", (photo.count as i64).into()),
            ]),
        }
        if !self.art.is_empty() {
            fields.push(("art", self.art.as_str().into()));
        }
        if let Some(percent @ 1..=99) = self.progress {
            fields.push(("progress", i64::from(percent).into()));
        }
        Json::Object(fields).to_string()
    }

    fn read(fields: &Fields) -> Option<Self> {
        let count = |name| match fields.get(name) {
            Some(Json::Number(count)) => usize::try_from(*count).ok(),
            _ => None,
        };
        let value = if let Some(fact) = fields.text("fact") {
            Value::Fact(clean(fact, LONGEST_TITLE))
        } else if let Some(id) = fields.text("opens") {
            Value::Page {
                id: id.into(),
                summary: fields.clean("summary", LONGEST_TITLE),
            }
        } else if let Some(Json::Flag(on)) = fields.get("switch") {
            Value::Switch(*on)
        } else if let Some(Json::Flag(chosen)) = fields.get("chosen") {
            Value::Pick {
                chosen: *chosen,
                note: fields.clean("note", LONGEST_TITLE),
            }
        } else if let Some(title) = fields.text("asks") {
            let longest = count("longest")?.min(LONGEST_TEXT);
            Value::Text(Question {
                title: clean(title, LONGEST_TITLE),
                text: fields.clean("text", longest),
                shortest: count("shortest").filter(|shortest| *shortest <= longest)?,
                longest,
                secret: fields.get("secret") == Some(&true.into()),
            })
        } else if fields.get("leaves") == Some(&true.into()) {
            Value::Leave
        } else if let Some(name) = fields.text("photo") {
            let (number, count) = (count("number")?, count("count")?);
            let is_right = crate::hub::valid(name) && (1..=count).contains(&number);
            is_right.then_some(())?;
            Value::Photo(Photo {
                name: name.into(),
                number,
                count,
            })
        } else {
            Value::Action
        };
        Some(Self {
            id: fields.text("row")?.into(),
            title: fields.clean("title", LONGEST_TITLE),
            help: fields.clean("help", LONGEST_HELP),
            obstacle: fields.clean("obstacle", LONGEST_HELP),
            value,
            art: art(fields),
            progress: count("progress")
                .filter(|n| (1..=99).contains(n))
                .map(|n| n as u8),
        })
    }
}

/// The name of a picture. Another one than the base could ask for is as good as none.
pub(crate) fn art(fields: &Fields) -> String {
    let name = fields.text("art").filter(|name| crate::hub::valid(name));
    name.unwrap_or_default().into()
}

impl Page {
    /// The lines of an answer, without its end.
    pub fn lines(&self, id: &str) -> Vec<String> {
        let page = Json::Object(vec![
            ("page", id.into()),
            ("title", self.title.as_str().into()),
            ("about", self.about.as_str().into()),
            ("summary", self.summary.as_str().into()),
        ]);
        let rows = self.rows.iter().map(Row::line);
        std::iter::once(page.to_string()).chain(rows).collect()
    }

    /// Find the page with this name in an answer. Lines about other things may be in it.
    pub fn read(lines: &[String], id: &str) -> Option<Self> {
        let mut page = None;
        // A list can have thousands of rows. Each name counts once.
        let mut known = HashSet::new();
        for line in lines {
            let Some(fields) = Fields::read(line) else {
                continue;
            };
            if fields.text("page") == Some(id) {
                page = Some(Self {
                    title: fields.clean("title", LONGEST_TITLE),
                    about: fields.clean("about", LONGEST_TITLE),
                    summary: fields.clean("summary", LONGEST_TITLE),
                    rows: Vec::new(),
                });
                known.clear();
            }
            let Some(page) = &mut page else { continue };
            let row = Row::read(&fields).filter(|_| page.rows.len() < MOST_ROWS);
            page.rows
                .extend(row.filter(|row| known.insert(row.id.clone())));
        }
        page
    }
}

/// What the base wants from a program that has pages.
#[derive(Clone, PartialEq, Eq)]
pub enum Order {
    /// Show this page.
    Page(String),
    /// Somebody has chosen this row of this page.
    Choose {
        page: String,
        row: String,
        choice: Choice,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub enum Choice {
    Action,
    /// What a switch has to become.
    Switch(bool),
    /// What somebody has typed.
    Text(String),
}

impl Order {
    /// `None` if the line is no order about a page.
    pub fn read(line: &str) -> Option<Self> {
        let fields = Fields::read(line)?;
        let text = |name| fields.text(name).unwrap_or_default().to_owned();
        match fields.text("order")? {
            "page" => Some(Self::Page(text("page"))),
            "choose" => Some(Self::Choose {
                page: text("page"),
                row: fields.text("row")?.into(),
                choice: match fields.get("value") {
                    None | Some(Json::Nothing) => Choice::Action,
                    Some(Json::Flag(on)) => Choice::Switch(*on),
                    Some(Json::Text(text)) => Choice::Text(text.clone()),
                    Some(_) => return None,
                },
            }),
            _ => None,
        }
    }

    pub fn line(&self) -> String {
        let fields = match self {
            Self::Page(page) => vec![("order", "page".into()), ("page", page.as_str().into())],
            Self::Choose { page, row, choice } => vec![
                ("order", "choose".into()),
                ("page", page.as_str().into()),
                ("row", row.as_str().into()),
                (
                    "value",
                    match choice {
                        Choice::Action => Json::Nothing,
                        Choice::Switch(on) => (*on).into(),
                        Choice::Text(text) => text.as_str().into(),
                    },
                ),
            ],
        };
        Json::Object(fields).to_string()
    }

    /// The word that the end of the answer repeats.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Page(_) => "page",
            Self::Choose { .. } => "choose",
        }
    }

    /// The whole answer: these lines and the end, or why nothing has happened.
    pub fn answer(&self, outcome: Result<Vec<String>, &str>) -> Vec<String> {
        let word = self.word().into();
        let (mut lines, end) = match outcome {
            Ok(lines) => (lines, vec![("done", word)]),
            Err(why) => (Vec::new(), vec![("failed", word), ("why", why.into())]),
        };
        lines.push(Json::Object(end).to_string());
        lines
    }
}

/// Only the word, because the text can be a password.
impl fmt::Debug for Order {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.word())
    }
}

/// The line that sends a person to another page.
pub fn go(page: &str) -> String {
    Json::Object(vec![("go", page.into())]).to_string()
}

/// How a program has answered an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The page that has to be on the screen now, if it is another one.
    pub go: Option<String>,
    /// Why nothing has happened, for the person.
    pub why: Option<String>,
}

impl Answer {
    pub fn read(lines: &[String]) -> Self {
        let lines: Vec<_> = lines.iter().filter_map(|line| Fields::read(line)).collect();
        let text = |name| lines.iter().rev().find_map(|fields| fields.text(name));
        let failed = lines.last().is_some_and(|end| end.get("failed").is_some());
        let why = text("why").map(|why| clean(why, LONGEST_WHY));
        Self {
            go: text("go").map(Into::into),
            why: failed.then(|| why.unwrap_or_default()),
        }
    }
}

/// One line, by the names of its values.
pub(crate) struct Fields(Vec<(String, Json)>);

impl Fields {
    pub fn read(line: &str) -> Option<Self> {
        json::read(line).map(Self)
    }

    pub fn get(&self, name: &str) -> Option<&Json> {
        let field = self.0.iter().find(|(known, _)| known == name);
        field.map(|(_, value)| value)
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Json::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn clean(&self, name: &str, longest: usize) -> String {
        clean(self.text(name).unwrap_or_default(), longest)
    }
}

/// A text without signs that nobody can see, and not longer than there is room for.
pub(crate) fn clean(text: &str, longest: usize) -> String {
    let letters = text.chars().filter(|letter| !letter.is_control());
    letters.take(longest).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wifi() -> Page {
        let password = Question {
            title: "Password for Home".into(),
            text: String::new(),
            shortest: 8,
            longest: 63,
            secret: true,
        };
        let home = Value::Page {
            id: "net Home".into(),
            summary: "Connected".into(),
        };
        let pick = |chosen| Value::Pick {
            chosen,
            note: "5 GHz".into(),
        };
        let photo = Value::Photo(Photo {
            name: "pi-0a".into(),
            number: 57,
            count: 300,
        });
        let mut blocked = Row::new("scan", "Search Again", Value::Action);
        blocked.obstacle = "The radio is off.".into();
        Page {
            title: "Wi-Fi".into(),
            about: "Lumo TV".into(),
            summary: "Home".into(),
            rows: vec![
                Row::new("on", "Wi-Fi", Value::Switch(true)).with_help("For a TV without a cable."),
                Row::new("home", "Home \"5G\"", home),
                Row::new("password", "Other Password", Value::Text(password)),
                Row::new("address", "Address", Value::Fact("192.0.2.7".into()))
                    .with_art(Some("0a1b.2")),
                Row::new("back", "Cancel", Value::Leave),
                Row::new("photo", "June 2", photo),
                Row::new("fast", "Fast", pick(true)),
                Row::new("slow", "Slow", pick(false)),
                blocked,
            ],
        }
    }

    #[test]
    fn a_page_arrives_as_it_was() {
        let page = wifi();
        let mut lines = page.lines("wifi");
        assert_eq!(lines.len(), 1 + page.rows.len());
        lines.push("{\"done\":\"page\"}".into());
        assert_eq!(Page::read(&lines, "wifi"), Some(page));
        assert_eq!(Page::read(&lines, ""), None, "it is another one");
        // The program may have said something else before.
        let greeting = "{\"state\":{\"used\":\"cable\"}}";
        lines.insert(0, greeting.into());
        assert_eq!(Page::read(&lines, "wifi"), Some(wifi()));
    }

    #[test]
    fn an_optional_percentage_never_changes_the_action() {
        let row = Row::new("resume", "Resume", Value::Action);
        let read = |s: &str| Row::read(&Fields::read(s).unwrap()).unwrap();
        assert!(!row.line().contains("progress"));
        for n in [1, 35, 99] {
            let card = row.clone().with_progress(Some(n));
            assert_eq!(read(&card.line()), card);
        }
        for bad in ["-1", "0", "100", "257", "null", "true", r#""50""#] {
            let s = format!(r#"{{"row":"resume","title":"Resume","progress":{bad}}}"#);
            assert_eq!(read(&s), row);
        }
    }

    #[test]
    fn a_program_out_of_order_cannot_spoil_the_menu() {
        let long = "x".repeat(1000);
        let mut lines = vec![
            r#"{"page":"","title":"A\u0007B"}"#.to_owned(),
            r#"{"row":"1","title":"One","asks":"Name","shortest":9,"longest":3}"#.into(),
            r#"{"row":"2","title":"Two","asks":"Name","longest":3}"#.into(),
            r#"{"title":"without a name"}"#.into(),
            r#"{"row":"4","title":"No name","photo":"A B","number":1,"count":1}"#.into(),
            r#"{"row":"5","title":"Too many","photo":"pi-1","number":2,"count":1}"#.into(),
            r#"{"row":"6","title":"No number","photo":"pi-1"}"#.into(),
            "nonsense".into(),
            format!(r#"{{"row":"3","title":"{long}","fact":"{long}","help":"{long}"}}"#),
            r#"{"row":"3","title":"the same again"}"#.into(),
        ];
        let page = Page::read(&lines, "").unwrap();
        assert_eq!(page.title, "AB");
        let [row] = &page.rows[..] else {
            panic!("{:?}", page.rows)
        };
        assert_eq!(row.title.len(), LONGEST_TITLE);
        assert_eq!(row.value, Value::Fact(long[..LONGEST_TITLE].into()));
        assert_eq!(row.help.len(), LONGEST_HELP);
        lines.extend((10..MOST_ROWS + 100).map(|id| format!(r#"{{"row":"{id}","title":"Row"}}"#)));
        assert_eq!(Page::read(&lines, "").unwrap().rows.len(), MOST_ROWS);
    }

    #[test]
    fn orders_arrive_as_they_were() {
        let choose = |choice| Order::Choose {
            page: "wifi".into(),
            row: "a \"b\"".into(),
            choice,
        };
        for order in [
            Order::Page(String::new()),
            Order::Page("wifi".into()),
            choose(Choice::Action),
            choose(Choice::Switch(false)),
            choose(Choice::Text("pass \\ \u{fc}".into())),
        ] {
            assert_eq!(Order::read(&order.line()), Some(order));
        }
        let password = choose(Choice::Text("secret".into()));
        assert_eq!(format!("{password:?}"), "choose");
        for line in [
            "{}",
            r#"{"order":"state"}"#,
            r#"{"order":"choose"}"#,
            r#"{"order":"choose","row":"on","value":1}"#,
        ] {
            assert!(Order::read(line).is_none(), "{line}");
        }
    }

    #[test]
    fn an_answer_says_what_comes_next() {
        let read = |lines: &[&str]| {
            let lines: Vec<_> = lines.iter().map(|&line| line.into()).collect();
            Answer::read(&lines)
        };
        let order = Order::Choose {
            page: String::new(),
            row: "on".into(),
            choice: Choice::Action,
        };
        let done = &order.answer(Ok(Vec::new()))[0];
        let nothing = Answer {
            go: None,
            why: None,
        };
        assert_eq!(read(&[done]), nothing);
        assert_eq!(read(&[&go(""), done]).go.as_deref(), Some(""));
        let failed = Answer::read(&order.answer(Err("It is too short.")));
        assert_eq!(failed.why.as_deref(), Some("It is too short."));
        assert_eq!(read(&["{\"failed\":\"choose\"}"]).why.as_deref(), Some(""));
    }
}
