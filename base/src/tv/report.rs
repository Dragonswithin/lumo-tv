// SPDX-License-Identifier: GPL-2.0-or-later
//! The TV in words, for programs that cannot see it, such as an assistant.
//!
//! `{"order":"settings"}` describes everything that a person can set in the menu. For each
//! there are:
//!
//! - `path` and `value`, as `set` in `talk` takes them.
//! - `title` and `pages`: how the menu names it, and the pages that lead there.
//! - `help`: what it does. `obstacle` says why it has no effect at the moment.
//! - `choices`, or `lowest` and `highest`, or `longest` for a name: what it can be.
//! - `usual`: the value that it has after a reset. Names have none.
//! - `scope`: what has a value of its own, one of `TV`, `input`, `picture mode` and `audio
//!   mode`.
//! - `owner` is there if only a person can change it.
//!
//! `{"order":"screen"}` describes what is on the screen at the moment:
//!
//! - `on` and `lit`: whether the TV is on, and whether its screen is.
//! - `input`: the chosen one with its `id`, `name`, `picture` and `sound`. The last two are the
//!   form of what arrives, or null.
//! - `volume`, `choice` of an input, `notice` and `menu`, or null for what is not there.
//!   The `focus` of the menu is the number of a row, or null for its title, where OK goes
//!   back. `opening` is there while the next page waits for its program. The `clock` is
//!   empty if the TV does not know the time.
//! - `keyboard`: what the TV wants to have typed. A secret text stays here. The `focus` is
//!   `Title`, where OK leaves, `Text`, or what is on the key.
//! - `pairing`: whether the number for a new phone is there. The number stays here, because
//!   it proves that somebody sees the screen.
//! - `mark`: a word that is a different one as soon as a key means something else. Whoever
//!   sends it along with a key as `seen` can be sure to press it on this screen.
use super::Tv;
use super::talk::{TV_NAME, id, name_path, path_for};
use crate::keyboard::{Cap, Focus, Keyboard};
use crate::menu::Menu;
use crate::menu::index::{Listed, What, list};
use crate::screen::scene;
use crate::settings::{Kind, LONGEST_NAME, Scope};
use crate::view::{self, Row};
use lumo_line::json::Value;
use std::hash::{DefaultHasher, Hash, Hasher};

type Fields = Vec<(&'static str, Value)>;

impl Tv {
    /// Everything that a person can set, for the order `settings`.
    pub(super) fn describe_settings(&self) -> Value {
        let describe = |listed| Value::Object(self.describe(listed));
        Value::List(list(self).into_iter().map(describe).collect())
    }

    fn describe(&self, listed: Listed) -> Fields {
        let settings = self.settings();
        let name = |name: Option<&str>| name.unwrap_or_default().into();
        let (path, value, mut fields) = match listed.what {
            What::TvName => (TV_NAME.into(), name(Some(settings.tv_name())), named("TV")),
            What::InputName(input) => {
                let value = name(settings.input_name(input));
                (name_path(input), value, named("input"))
            }
            What::Setting(setting, input) => {
                let word = |value| self.word_for(setting, input, value);
                let mut fields = match setting.kind {
                    Kind::Level(lowest, highest) => {
                        vec![("lowest", word(lowest)), ("highest", word(highest))]
                    }
                    _ => vec![("choices", words(settings.choices(setting, input)))],
                };
                let scope = match setting.scope {
                    Scope::Tv => "TV",
                    Scope::Input => "input",
                    Scope::Mode => "picture mode",
                    Scope::AudioMode => "audio mode",
                };
                fields.push(("usual", word(settings.usual(setting, input))));
                fields.push(("scope", scope.into()));
                if self.parts().contains(&setting) {
                    fields.push(("owner", true.into()));
                }
                let value = word(self.value_of(setting, input));
                (path_for(setting.path, input), value, fields)
            }
        };
        let mut all = vec![
            ("path", path.into()),
            ("title", listed.title.into()),
            ("pages", words(listed.pages)),
            ("help", listed.help.into()),
            ("value", value),
        ];
        all.append(&mut fields);
        if let Some(obstacle) = listed.obstacle {
            all.push(("obstacle", obstacle.into()));
        }
        all
    }

    /// What a person can see, for the order `screen`.
    pub(super) fn describe_screen(&self) -> Value {
        let scene = scene(self, false);
        let signal = self.signal().map(|signal| signal.to_string());
        let sound = self.sound().map(|sound| sound.format.title());
        let input = Value::Object(vec![
            ("id", id(self.input()).into()),
            ("name", self.name_of(self.input()).into()),
            ("picture", signal.into()),
            ("sound", sound.into()),
        ]);
        let volume = scene.volume.map(|volume| {
            Value::Object(vec![
                ("level", i64::from(volume.level).into()),
                ("muted", volume.muted.into()),
            ])
        });
        let choice = scene.choice.map(|choice| {
            let sockets = choice.sockets.iter().map(|socket| id(socket.input));
            Value::Object(vec![
                ("inputs", words(sockets.collect())),
                ("focus", choice.focus.map_or("menu".into(), id).into()),
            ])
        });
        let menu = self.menu().filter(|_| !self.is_asleep());
        Value::Object(vec![
            ("mark", self.mark().into()),
            ("on", (!self.is_asleep()).into()),
            ("lit", self.is_lit().into()),
            ("input", input),
            ("volume", volume.unwrap_or(Value::Nothing)),
            ("choice", choice.unwrap_or(Value::Nothing)),
            ("notice", scene.notice.into()),
            ("pairing", scene.pin.is_some().into()),
            (
                "menu",
                menu.map_or(Value::Nothing, |menu| menu_page(menu, self)),
            ),
            ("keyboard", self.keyboard().map_or(Value::Nothing, keyboard)),
        ])
    }

    /// Everything that decides what a key does, as one word.
    pub(super) fn mark(&self) -> String {
        let mut hash = DefaultHasher::new();
        (self.is_asleep(), self.is_lit(), self.input().number()).hash(&mut hash);
        let focus = self.choice().map(|choice| choice.focus.map(id));
        focus.hash(&mut hash);
        if let Some(menu) = self.menu() {
            let page = menu.page(self);
            let row = page.row().map(|row| &row.title);
            (menu.titles(self), page.focus, row, page.alone).hash(&mut hash);
        }
        let keyboard = self.keyboard();
        let keyboard = keyboard.map(|keyboard| (keyboard.title(), focused(keyboard)));
        keyboard.hash(&mut hash);
        format!("{:08x}", hash.finish() as u32)
    }

    fn is_lit(&self) -> bool {
        !self.is_asleep() && !self.listening
    }
}

fn words(words: Vec<String>) -> Value {
    Value::List(words.into_iter().map(Value::from).collect())
}

/// What a name can be.
fn named(scope: &str) -> Fields {
    let longest = LONGEST_NAME as i64;
    vec![("longest", longest.into()), ("scope", scope.into())]
}

fn menu_page(menu: &Menu, tv: &Tv) -> Value {
    let page = menu.page(tv);
    let is_for_owner = menu.rows_for_owner(tv);
    let rows = page.rows.iter().zip(is_for_owner);
    let row = |(row, is_for_owner): (&Row, bool)| {
        let mut fields = row_fields(row);
        if is_for_owner {
            fields.push(("owner", true.into()));
        }
        Value::Object(fields)
    };
    let mut fields = vec![
        ("pages", words(menu.titles(tv))),
        ("about", page.about.into()),
        ("clock", page.clock.into()),
        ("rows", Value::List(rows.map(row).collect())),
        ("focus", page.focus.map(|row| row as i64).into()),
        ("help", page.help.into()),
    ];
    if menu.is_opening() {
        fields.push(("opening", true.into()));
    }
    Value::Object(fields)
}

fn row_fields(row: &Row) -> Fields {
    let level = |level: i16| Value::Number(level.into());
    let mut fields = vec![("title", row.title.as_str().into())];
    match &row.value {
        view::Value::Page(summary) => {
            fields.extend([("kind", "page".into()), ("value", summary.as_str().into())]);
        }
        view::Value::Switch(on) => {
            let word = if *on { "On" } else { "Off" };
            fields.extend([("kind", "switch".into()), ("value", word.into())]);
        }
        view::Value::Level {
            value,
            lowest,
            highest,
        } => fields.extend([
            ("kind", "level".into()),
            ("value", level(*value)),
            ("lowest", level(*lowest)),
            ("highest", level(*highest)),
        ]),
        view::Value::Choice { name, .. } => {
            fields.extend([("kind", "choice".into()), ("value", name.as_str().into())]);
        }
        view::Value::Pick { chosen, note } => {
            fields.extend([("kind", "value".into()), ("chosen", (*chosen).into())]);
            if !note.is_empty() {
                fields.push(("value", note.as_str().into()));
            }
        }
        view::Value::Action => fields.push(("kind", "action".into())),
        view::Value::Fact(text) => {
            fields.extend([("kind", "fact".into()), ("value", text.as_str().into())]);
        }
    }
    if !row.works {
        fields.push(("works", false.into()));
    }
    fields
}

fn keyboard(keyboard: &Keyboard) -> Value {
    let text = (!keyboard.is_secret()).then(|| String::from_iter(keyboard.text()));
    let length = keyboard.length();
    Value::Object(vec![
        ("title", keyboard.title().into()),
        ("text", text.into()),
        ("secret", keyboard.is_secret().into()),
        ("shortest", (*length.start() as i64).into()),
        ("longest", (*length.end() as i64).into()),
        ("focus", focused(keyboard).into()),
    ])
}

/// What OK is for on the keyboard.
fn focused(keyboard: &Keyboard) -> String {
    let word = match keyboard.focus() {
        Focus::Title => "Title",
        Focus::Text => "Text",
        Focus::Key(number) => match keyboard.keys()[number].cap {
            Cap::Letter(letter) => return letter.into(),
            Cap::Delete => "Delete",
            Cap::Shift => "Shift",
            Cap::Signs => "Signs",
            Cap::Show => "Show",
            Cap::Done => "Done",
        },
    };
    word.into()
}

#[cfg(test)]
mod tests;
