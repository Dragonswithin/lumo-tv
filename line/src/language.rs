// SPDX-License-Identifier: GPL-2.0-or-later
//! The languages of the TV, and the words for them.
//!
//! All programs write their texts in English. That is also what phones, assistants and the
//! logs get. Only the program that draws the screen asks here for another language, so the
//! other programs need not know which one a person has chosen.
//!
//! `words/menu.txt` has every text with its translations. `words/places.txt` has the names of
//! the time zones apart from them, because a radio network or a device can have the name of a
//! place, and that name has to stay as it is. A text without a translation stays in English.
//!
//! In both files, an entry is three lines: English, Spanish and French. Entries stand apart
//! with an empty line, `#` begins a remark, and `=` stands for the English text. In a text,
//! `{}` stands for anything, such as a name, and `{=}` for something that is an entry itself.
//! A translation has them in the same order. A space before a sign, as in `Pourquoi ?`, is the
//! one that no line breaks at (U+00A0).
//!
//! The files are a part of the program that asks. They are only read once somebody needs
//! another language than English.
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    Spanish,
    French,
}

/// The translations of one text, in the order of the file.
type Words = [&'static str; 2];

struct Table {
    whole: HashMap<&'static str, Words>,
    /// Those with places for something else.
    open: Vec<(&'static str, Words)>,
}

static MENU: LazyLock<Table> = LazyLock::new(|| Table::read(include_str!("../words/menu.txt")));
static PLACES: LazyLock<Table> = LazyLock::new(|| Table::read(include_str!("../words/places.txt")));

impl Language {
    pub const ALL: [Self; 3] = [Self::English, Self::Spanish, Self::French];

    /// How the people who speak it call it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Spanish => "Español",
            Self::French => "Français",
        }
    }

    fn pick(self, words: &Words) -> Option<&'static str> {
        match self {
            Self::English => None,
            Self::Spanish => Some(words[0]),
            Self::French => Some(words[1]),
        }
    }

    /// The translation of a text that is always the same.
    pub fn say(self, english: &'static str) -> &'static str {
        self.find(&MENU, english).unwrap_or(english)
    }

    /// The translation of any text of the TV.
    pub fn tell(self, english: &str) -> Cow<'_, str> {
        match self.translate(english) {
            Some(text) => text,
            None => Cow::Borrowed(english),
        }
    }

    /// The name of a time zone, or of the places in it.
    pub fn place(self, english: &'static str) -> &'static str {
        self.find(&PLACES, english).unwrap_or(english)
    }

    /// `None` if there is no translation. English never has one.
    pub fn translate(self, english: &str) -> Option<Cow<'static, str>> {
        if self == Self::English {
            return None;
        }
        if let Some(text) = self.find(&MENU, english) {
            return Some(Cow::Borrowed(text));
        }
        let mut open = MENU.open.iter();
        open.find_map(|(pattern, words)| {
            let parts = self.fill(pattern, english)?;
            Some(join(self.pick(words)?, &parts).into())
        })
    }

    fn find(self, table: &Table, english: &str) -> Option<&'static str> {
        if self == Self::English {
            return None;
        }
        table.whole.get(english).and_then(|words| self.pick(words))
    }

    /// What a text has in the open places of a pattern, already translated if it has to be.
    fn fill<'a>(self, pattern: &str, text: &'a str) -> Option<Vec<Cow<'a, str>>> {
        let Some((start, is_entry, rest)) = open(pattern) else {
            return (pattern == text).then(Vec::new);
        };
        let text = text.strip_prefix(start)?;
        // Any end could be the right one, for example if a name has a colon, too.
        let next = open(rest).map_or(rest, |(next, ..)| next);
        let ends = text.char_indices().map(|(end, _)| end).skip(1);
        ends.chain([text.len()]).find_map(|end| {
            let (part, after) = text
                .split_at_checked(end)
                .filter(|(part, _)| !part.is_empty())?;
            if !after.starts_with(next) {
                return None;
            }
            let mut parts = self.fill(rest, after)?;
            let part = match is_entry {
                true => Cow::Borrowed(self.find(&MENU, part)?),
                false => Cow::Borrowed(part),
            };
            parts.insert(0, part);
            Some(parts)
        })
    }
}

/// The text before the first open place, whether an entry has to be there, and the rest.
fn open(pattern: &str) -> Option<(&str, bool, &str)> {
    let (start, rest) = pattern.split_once('{')?;
    let (kind, rest) = rest.split_once('}')?;
    Some((start, kind == "=", rest))
}

fn join(pattern: &str, parts: &[Cow<str>]) -> String {
    let (mut text, mut rest) = (String::new(), pattern);
    let mut parts = parts.iter();
    while let Some((start, _, after)) = open(rest) {
        text += start;
        text += parts.next().map_or("", |part| part);
        rest = after;
    }
    text + rest
}

impl Table {
    fn read(file: &'static str) -> Self {
        let (mut whole, mut open) = (HashMap::new(), Vec::new());
        for [english, spanish, french] in entries(file) {
            let own = |text| if text == "=" { english } else { text };
            let words = [own(spanish), own(french)];
            match english.contains('{') {
                true => open.push((english, words)),
                false => {
                    whole.insert(english, words);
                }
            }
        }
        Self { whole, open }
    }
}

/// Entries without three lines are left out. There are none, which a test proves.
fn entries(file: &'static str) -> impl Iterator<Item = [&'static str; 3]> {
    file.split("\n\n").filter_map(|entry| {
        let mut lines = entry.lines().filter(|line| !line.starts_with('#'));
        let entry = [lines.next()?, lines.next()?, lines.next()?];
        lines.next().is_none().then_some(entry)
    })
}

/// The letters that fit into a row of the menu together with its value.
#[cfg(feature = "dice")]
const LINE: usize = 28;

/// For the tests of the programs with pages: which texts of a page have no translation, and
/// which rows are too long. The `names` in it are not from the program. `lumo-base` tests
/// whether the menu has room for all help.
#[cfg(feature = "dice")]
pub fn faults(page: &crate::page::Page, names: &[impl AsRef<str>]) -> Vec<String> {
    use crate::page::{LONGEST_TITLE, Value};
    let mut faults = Vec::new();
    let is_name = |text: &str| {
        // The menu cuts a long one.
        let is_cut = text.chars().count() == LONGEST_TITLE;
        let mut names = names.iter().map(AsRef::as_ref);
        names.any(|name| name == text || is_cut && name.starts_with(text))
            || !text.contains(char::is_alphabetic)
    };
    for language in [Language::Spanish, Language::French] {
        let mut tell = |text: &str| -> String {
            let words = language.translate(text).filter(|_| !is_name(text));
            if words.is_none() && !is_name(text) {
                faults.push(format!("{language:?}: {text}"));
            }
            words.map_or_else(|| text.into(), Cow::into_owned)
        };
        let mut long = Vec::new();
        for text in [&page.title, &page.about, &page.summary] {
            tell(text);
        }
        for row in &page.rows {
            tell(&row.help);
            tell(&row.obstacle);
            let title = tell(&row.title);
            let value = match &row.value {
                Value::Fact(text) | Value::Pick { note: text, .. } => tell(text),
                Value::Page { summary, .. } => tell(summary),
                Value::Text(question) => {
                    tell(&question.title);
                    String::new()
                }
                Value::Switch(_) | Value::Action | Value::Leave | Value::Photo(_) => String::new(),
            };
            let is_own = !is_name(&row.title);
            if is_own && title.chars().chain(value.chars()).count() > LINE {
                long.push(format!("too long: {title} | {value}"));
            }
        }
        faults.append(&mut long);
    }
    faults
}

#[cfg(test)]
mod tests {
    use super::*;
    use Language::{English, French, Spanish};

    const FILES: [&str; 2] = [
        include_str!("../words/menu.txt"),
        include_str!("../words/places.txt"),
    ];

    /// The open places of a text, in their order.
    fn places(text: &str) -> Vec<bool> {
        let (mut places, mut rest) = (Vec::new(), text);
        while let Some((_, kind, after)) = open(rest) {
            places.push(kind);
            rest = after;
        }
        places
    }

    #[test]
    fn every_entry_is_whole_and_there_once() {
        for file in FILES {
            let mut seen = Vec::new();
            for entry in file.split("\n\n") {
                let lines: Vec<_> = entry.lines().filter(|l| !l.starts_with('#')).collect();
                if lines.iter().all(|line| line.is_empty()) {
                    continue;
                }
                let [english, words @ ..] = &lines[..] else {
                    panic!("{entry}");
                };
                assert_eq!(words.len(), 2, "{entry}");
                assert!(!seen.contains(english), "twice: {english}");
                seen.push(*english);
                for text in &lines {
                    assert_eq!(text.trim(), *text, "{text}");
                    assert!(!text.is_empty() && !text.contains("  "), "{entry}");
                }
                for words in words.iter().filter(|words| **words != "=") {
                    assert_eq!(places(words), places(english), "{words}");
                    for broken in [" ?", " !", " :", " ;", " %"] {
                        assert!(!words.contains(broken), "a line can break there: {words}");
                    }
                    // A sentence stays one, and a word stays a word.
                    let ends = |text: &str| text.ends_with(['.', ':']);
                    assert_eq!(ends(words), ends(english), "{words}");
                    assert_eq!(words.ends_with('?'), english.ends_with('?'), "{words}");
                }
            }
            assert!(seen.len() > 100);
        }
    }

    #[test]
    fn a_text_gets_the_words_of_the_language() {
        assert_eq!(English.tell("Picture"), "Picture");
        assert_eq!(English.translate("Picture"), None);
        assert_eq!(Spanish.tell("Picture"), "Imagen");
        assert_eq!(French.say("Picture"), "Image");
        // What nobody has translated stays as it is.
        assert_eq!(French.tell("Living Room"), "Living Room");
        assert_eq!(French.translate("Living Room"), None);
        assert_eq!(Spanish.tell(""), "");
    }

    #[test]
    fn a_name_in_a_text_stays_as_it_is() {
        let told = Spanish.tell("Wrong Password: the TV cannot join Picture");
        assert!(told.starts_with("Contraseña incorrecta: "), "{told}");
        assert!(told.ends_with(" Picture"), "{told}");
        // A name can have the signs of the text itself.
        let told = French.tell("Home: my net: Connected");
        assert_eq!(told, "Home: my net\u{a0}: Connecté");
        assert_eq!(Spanish.tell("Home: Nothing Known"), "Home: Nothing Known");
        let told = Spanish.tell("Moves red towards magenta or yellow.");
        assert_eq!(told, "Mueve el rojo hacia el magenta o el amarillo.");
    }

    #[test]
    fn a_place_is_no_word_of_the_menu() {
        assert_eq!(Spanish.place("Hawaii"), "Hawái");
        assert_eq!(Spanish.tell("Hawaii"), "Hawaii");
        assert_eq!(English.place("Hawaii"), "Hawaii");
    }
}
