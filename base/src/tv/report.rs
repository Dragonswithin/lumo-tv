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
//!
//! `{"order":"screen"}` describes what is on the screen at the moment:
//!
//! - `on` and `lit`: whether the TV is on, and whether its screen is.
//! - `input`: the chosen one with its `id`, `name`, `picture` and `sound`. The last two are the
//!   form of what arrives, or null. Hub stays selected throughout an app.
//!   If a saved Hub is unavailable, the chooser has no selected ID or name.
//! - `volume`, `choice` of an input, `notice` and `menu`, or null for what is not there.
//!   The `focus` of the menu is the number of a row, or null for its title, where OK goes
//!   back. `opening` is there while the next page waits for its program. The `clock` is
//!   empty if the TV does not know the time.
//! - `keyboard`: what the TV wants to have typed. Secrets and text typed into Player stay here. The `focus` is
//!   `Title`, where OK leaves, `Text`, or what is on the key.
//! - `pairing`: whether the number for a new phone is there, or a first pairing over Bluetooth
//!   is open. The number, the code and the question stay here, because they prove that
//!   somebody sees the screen.
//! - `mark`: a word that is a different one as soon as a key means something else. Whoever
//!   sends it along with a key as `seen` can be sure to press it on this screen.
use super::Tv;
use super::talk::{TV_NAME, id, name_path, path_for};
use crate::input::Input;
use crate::keyboard::{Cap, Focus, Keyboard};
use crate::menu::Menu;
use crate::menu::index::{Listed, What, list};
use crate::screen::scene;
use crate::settings::{Kind, LONGEST_NAME, Scope};
use crate::view::{self, Row};
use lumo_line::hub;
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
        let input = if self.input() == Input::APP {
            let selected = self.hub_current();
            Value::Object(vec![
                ("id", selected.then_some(hub::ID).into()),
                ("name", selected.then_some(hub::NAME).into()),
                ("picture", Value::Nothing),
                ("sound", Value::Nothing),
            ])
        } else {
            Value::Object(vec![
                ("id", id(self.input()).into()),
                ("name", self.name_of(self.input()).into()),
                ("picture", self.about_picture().into()),
                (
                    "sound",
                    self.sound().map(|sound| sound.format.title()).into(),
                ),
            ])
        };
        let private = self.player_visit().is_some();
        let visit = scene.hub.map(|frame| {
            // The TV remote has no permission to browse the current
            // account. Keep navigation and focus, hide library names
            // and server row IDs even when Player has a local reader.
            let items: Vec<String> = frame
                .page
                .rows
                .iter()
                .enumerate()
                .map(|(i, row)| {
                    if private {
                        player_row(i, &row.id)
                    } else {
                        row.id.clone()
                    }
                })
                .collect();
            let focus = frame.focus.and_then(|i| items.get(i)).map(String::as_str);
            let title = if private {
                lumo_line::player::NAME.into()
            } else {
                frame.page.title
            };
            Value::Object(vec![
                ("page", title.into()),
                ("focus", focus.into()),
                ("items", words(items)),
                ("ready", self.hub_ready().into()),
            ])
        });
        let volume = scene.volume.map(|volume| {
            Value::Object(vec![
                ("level", i64::from(volume.level).into()),
                ("muted", volume.muted.into()),
            ])
        });
        let choice = scene.choice.map(|choice| {
            let sockets = choice.sockets.iter().map(|socket| id(socket.input));
            let sources = sockets.chain(self.cards_above().into_iter().map(|card| card.id()));
            Value::Object(vec![
                ("inputs", words(sources.collect())),
                ("focus", choice.focus.id().into()),
            ])
        });
        let private = self.menu().is_some_and(Menu::is_private);
        let menu = self.menu().filter(|_| !self.is_asleep() && !private);
        Value::Object(vec![
            ("mark", self.mark().into()),
            ("on", (!self.is_asleep()).into()),
            ("lit", self.is_lit().into()),
            ("input", input),
            ("hub", visit.unwrap_or(Value::Nothing)),
            ("volume", volume.unwrap_or(Value::Nothing)),
            ("choice", choice.unwrap_or(Value::Nothing)),
            ("notice", scene.notice.into()),
            ("pairing", self.shows_pairing(scene.pin.is_some()).into()),
            ("bluetooth", self.radio_counts()),
            (
                "menu",
                menu.map_or(Value::Nothing, |menu| menu_page(menu, self)),
            ),
            (
                "keyboard",
                self.keyboard()
                    .filter(|_| !private)
                    .map_or(Value::Nothing, |k| {
                        keyboard(k, self.player_keyboard().is_some())
                    }),
            ),
        ])
    }

    #[cfg_attr(
        not(feature = "bluetooth-setup"),
        expect(clippy::unused_self, reason = "the number is the only way then")
    )]
    fn shows_pairing(&self, number: bool) -> bool {
        #[cfg(feature = "bluetooth-setup")]
        let number = number || self.setup_open();
        number
    }

    /// Everything that decides what a key does, as one word.
    pub(super) fn mark(&self) -> String {
        let mut hash = DefaultHasher::new();
        (self.is_asleep(), self.is_lit(), self.input().number()).hash(&mut hash);
        let focus = self.choice().map(|choice| choice.focus.id());
        focus.hash(&mut hash);
        (
            self.has_hub(),
            self.hub_selected(),
            self.hub_unavailable(),
            self.hub_ready(),
            self.pin.is_some(),
        )
            .hash(&mut hash);
        if self.hub.is_some() {
            self.hub_ticket.hash(&mut hash);
        }
        if let Some(menu) = self.menu() {
            let page = menu.page(self);
            let row = page
                .row()
                .filter(|_| !menu.is_private())
                .map(|row| &row.title);
            (menu.titles(self), page.focus, row, page.alone).hash(&mut hash);
        }
        let keyboard = self
            .keyboard()
            .filter(|_| !self.menu().is_some_and(Menu::is_private));
        let keyboard = keyboard.map(|keyboard| (keyboard.title(), focused(keyboard)));
        keyboard.hash(&mut hash);
        format!("{:08x}", hash.finish() as u32)
    }

    /// Selection for a local display measurement. Skip text and row
    /// numbers behind a dialog, input chooser or keyboard.
    pub(super) fn focus(&self) -> Value {
        let lit = self.is_lit();
        let (page, row, opens) = if !lit {
            ("dark", None, None)
        } else if self.pin().is_some() || self.menu().is_some_and(Menu::is_private) {
            ("other", None, None)
        } else if self.keyboard().is_some() {
            ("keyboard", None, None)
        } else if self.choice().is_some() {
            ("chooser", None, None)
        } else if let Some(menu) = self.menu() {
            menu.position(self)
        } else {
            self.hub_position()
        };
        Value::Object(vec![
            ("page", page.into()),
            ("row", row.map(|i| i as i64).into()),
            ("opens", opens.into()),
            ("volume", (lit && self.shows_volume()).into()),
            ("notice", (lit && self.notice().is_some()).into()),
        ])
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
    let rows = page.rows.iter().map(|row| Value::Object(row_fields(row)));
    let mut fields = vec![
        ("pages", words(menu.titles(tv))),
        ("about", page.about.into()),
        ("clock", page.clock.into()),
        ("rows", Value::List(rows.collect())),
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

pub(super) fn player_row(index: usize, id: &str) -> String {
    match id {
        "address" | "discover" | "code" | "cancel" | "retry" | "refresh" | "search"
        | "settings" | "account" | "access" | "logout" | "off" | "read" | "control"
        | "connections" | "confirm" | "back" | "play" | "resume" | "subtitles" | "sound"
        | "begun" | "next" | "silent" | "source-jellyfin" | "source-immich" | "source-music"
        | "source-usb" | "pm-recent" | "pm-albums" | "pm-videos" | "pm-short" | "pm-day"
        | "pm-months" | "pm-people" | "pm-favorites" => id.into(),
        _ => format!("row.{index}"),
    }
}

fn keyboard(keyboard: &Keyboard, private: bool) -> Value {
    let text = (!private && !keyboard.is_secret() && !keyboard.local())
        .then(|| String::from_iter(keyboard.text()));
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
            Cap::Clear => "Clear",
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
