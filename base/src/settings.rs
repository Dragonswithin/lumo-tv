// SPDX-License-Identifier: GPL-2.0-or-later
//! What a person can set, and what is set.
//!
//! A `Setting` describes one of them. Its `path` and the words for its values are those of
//! the TV's network interface, because Lumo Remote and Home Assistant look settings up by
//! them. The menu and the file use the same words, so that one name always means the same
//! thing. `picture` has the settings of the picture, `sound` those of the sound, `time`
//! those of the clock and `general` all others. The few that only Lumo has are below `lumo/`, where the interface
//! has nothing. Whoever shows or changes a setting works with these descriptions. A value
//! is always a number then: a level, 0 or 1 for a switch, or the place of a choice.
//!
//! `Settings` holds everything that Lumo remembers, as lines of the form `name = value`.
//! `store` keeps them in a file. A setting has a line only while its value is not the
//! usual one. So a value that nobody has touched follows the next version of Lumo, and a
//! reset only removes lines. Lines that this version does not know stay as they are.
//!
//! What belongs to a picture mode, and the modes that people save, is in `modes`. The
//! settings for tuning single colors are in `calibration`.
//!
//! An HDR picture has its own values for all settings of a picture mode, because they mean
//! something else there. `for_hdr` says which ones count at the moment. Everybody who reads
//! or changes a setting gets those, so nobody else has to know.
use crate::input::{Input, Path};
use crate::look::{Look, Looks};
use crate::tone::Tone;
use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

pub mod calibration;
pub mod cast;
pub mod general;
pub mod modes;
pub mod picture;
pub mod sound;
pub mod time;

/// The longest name that a person can give to an input or a picture mode, in letters.
/// Lumo Remote has the same limit.
pub const LONGEST_NAME: usize = 24;
/// The name of a TV that nobody has named.
pub const TV_NAME: &str = "Lumo TV";
/// The line with the name of the TV.
const TV_NAME_LINE: &str = "cast_name";

const SWITCH: &[&str] = &["Off", "On"];

pub struct Setting {
    /// Its place below `tv_settings/` in the TV's network interface. A `*` stands for the
    /// input.
    pub path: &'static str,
    pub title: &'static str,
    /// What it does, in a sentence or two.
    pub help: &'static str,
    pub kind: Kind,
    pub scope: Scope,
    usual: Usual,
}

/// The values that a setting can have.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    /// Off or On.
    Switch,
    /// Every number from the first to the second.
    Level(i16, i16),
    /// One of these words.
    Choice(&'static [&'static str]),
    /// One of the picture modes, see `Settings::choices`.
    Mode,
}

/// How many values of a setting there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// One for each picture mode, see `modes`.
    Mode,
    /// One for each input.
    Input,
    /// One for each audio mode, see `sound`.
    AudioMode,
    /// One for the TV.
    Tv,
}

/// The value of a setting that nobody has changed.
#[derive(Clone, Copy)]
enum Usual {
    Value(i16),
    /// The one of the picture mode, and how to put another one into a `Look`.
    Look(fn(&Look) -> i16, fn(&mut Look, i16)),
    /// The same for the sound. The bands have the values of the audio mode.
    Tone(fn(&Tone) -> i16, fn(&mut Tone, i16)),
}

impl Setting {
    /// The name in the file: what comes after the input, or else the last part. The names
    /// of colors come many times, so these begin with the groups that they are in.
    pub fn name(&self) -> &'static str {
        // Every line of the menu asks for names. Looking for one letter is much cheaper than
        // looking for a word.
        let mut last = None;
        for (at, _) in self.path.rmatch_indices('/') {
            let (before, name) = self.path.split_at(at + 1);
            if before.ends_with("*/") || before.ends_with("color_calibration/") {
                return name;
            }
            last.get_or_insert(name);
        }
        last.unwrap_or(self.path)
    }

    /// Whether this input has the setting.
    pub fn is_for(&self, input: Input) -> bool {
        if *self == general::FULL_COLOR {
            return input.has_full_color();
        }
        // Chromecast has a name of its own and always fills the screen. Who does not want it can
        // turn it off.
        if input == Input::CAST && self.path.contains('*') {
            return false;
        }
        // On HDMI-5, a setting without an input in its path says why it does nothing.
        !(picture::SIZE.contains(&self) && self.path.contains('*'))
            || input.path() != Path::Converter
    }
}

impl fmt::Debug for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.path)
    }
}

/// No two settings have the same path.
impl PartialEq for Setting {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
    }
}

/// All settings, those of the TV first.
pub fn all() -> impl Iterator<Item = &'static Setting> {
    general::ALL
        .into_iter()
        .chain(picture::all())
        .chain(sound::ALL)
        .chain(time::ALL)
        .chain(cast::ALL)
}

/// The values of all settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    lines: BTreeMap<String, String>,
    /// Whether the values for an HDR picture count now. This is not in the file.
    hdr: bool,
}

impl Settings {
    /// Lines without the right form are left out.
    pub fn read(text: &str) -> Self {
        let pair = |line: &str| -> Option<(String, String)> {
            let (name, value) = line.split_once('=')?;
            Some((name.trim().into(), value.trim().into()))
        };
        Self {
            lines: text.lines().filter_map(pair).collect(),
            hdr: false,
        }
    }

    /// Let the values for an HDR picture count from now on, or those for all others.
    pub fn for_hdr(&mut self, hdr: bool) {
        self.hdr = hdr;
    }

    /// Whether those for an HDR picture count now.
    pub fn are_for_hdr(&self) -> bool {
        self.hdr
    }

    pub fn text(&self) -> String {
        let line = |(name, value)| format!("{name} = {value}\n");
        self.lines.iter().map(line).collect()
    }

    /// The words for the values of a setting, in their order. A level has none.
    pub fn choices(&self, setting: &Setting, input: Input) -> Vec<String> {
        let words = match setting.kind {
            Kind::Level(..) => return Vec::new(),
            Kind::Mode => return self.modes(input),
            Kind::Switch => SWITCH,
            Kind::Choice(words) => words,
        };
        words.iter().map(|word| (*word).into()).collect()
    }

    /// The word for a value within the limits. A level is its own number.
    pub fn word(&self, setting: &Setting, input: Input, value: i16) -> String {
        let word = self.choices(setting, input).into_iter().nth(value as usize);
        word.unwrap_or_else(|| value.to_string())
    }

    /// The lowest and the highest value.
    pub fn limits(&self, setting: &Setting) -> (i16, i16) {
        match setting.kind {
            Kind::Switch => (0, 1),
            Kind::Level(lowest, highest) => (lowest, highest),
            Kind::Choice(words) => (0, words.len() as i16 - 1),
            Kind::Mode => (0, self.mode_count() as i16 - 1),
        }
    }

    /// The value of a setting. If there is one for each input, it is the one of `input`,
    /// and if there is one for each picture mode, it is the one of its present mode.
    pub fn value(&self, setting: &Setting, input: Input) -> i16 {
        if setting.kind.is_mode() {
            return self.mode_place(input);
        }
        let own = self.lines.get(&self.line(setting, input));
        own.and_then(|word| read(setting.kind, word))
            .unwrap_or_else(|| self.usual(setting, input))
    }

    /// Change a setting. A value outside of its limits becomes the nearest one inside.
    pub fn set(&mut self, setting: &Setting, input: Input, value: i16) {
        let (lowest, highest) = self.limits(setting);
        let value = value.clamp(lowest, highest);
        if setting.kind.is_mode() {
            return self.choose_mode(input, value as usize);
        }
        if setting.scope == Scope::AudioMode && value != self.value(setting, input) {
            self.leave_usual_audio_mode();
        }
        let line = self.line(setting, input);
        if value == self.usual(setting, input) {
            self.lines.remove(&line);
        } else {
            let word = self.word(setting, input, value);
            self.lines.insert(line, word);
        }
    }

    /// Whether a setting has another value than usual.
    pub fn is_changed(&self, setting: &Setting, input: Input) -> bool {
        self.lines.contains_key(&self.line(setting, input))
    }

    /// The time that a timer is set to, or `None` for never.
    pub fn time(&self, timer: &Setting) -> Option<Duration> {
        // A timer has no value for each input. Its words begin with the minutes.
        let input = Input::ALL[0];
        let word = self.word(timer, input, self.value(timer, input));
        let minutes: u64 = word.split(' ').next()?.parse().ok()?;
        Some(Duration::from_secs(60 * minutes))
    }

    /// How the picture of an input has to look, for both kinds of a picture.
    pub fn looks(&self, input: Input) -> Looks {
        let look = |hdr| {
            let lines = self.lines.clone();
            Self { lines, hdr }.look(input)
        };
        Looks {
            usual: look(false),
            hdr: look(true),
        }
    }

    fn look(&self, input: Input) -> Look {
        let mut look = self.usual_look(input);
        for setting in picture::all() {
            if let Usual::Look(_, set) = setting.usual {
                set(&mut look, self.value(setting, input));
            }
        }
        look
    }

    /// The name of the TV for the home network.
    pub fn tv_name(&self) -> &str {
        self.lines.get(TV_NAME_LINE).map_or(TV_NAME, String::as_str)
    }

    /// Name the TV. An empty name takes its old one away.
    pub fn name_tv(&mut self, name: &str) {
        self.put_name(TV_NAME_LINE.into(), name, TV_NAME);
    }

    /// The name that somebody gave to an input.
    pub fn input_name(&self, input: Input) -> Option<&str> {
        self.lines.get(&name_line(input)).map(String::as_str)
    }

    /// Name an input. An empty name takes its old one away.
    pub fn name_input(&mut self, input: Input, name: &str) {
        self.put_name(name_line(input), name, &input.to_string());
    }

    fn put_name(&mut self, line: String, name: &str, usual: &str) {
        let name = tidy(name);
        if name.is_empty() || name == usual {
            self.lines.remove(&line);
        } else {
            self.lines.insert(line, name);
        }
    }

    /// The name of the line for a setting.
    fn line(&self, setting: &Setting, input: Input) -> String {
        let name = setting.name();
        match setting.scope {
            Scope::Tv => name.into(),
            Scope::Input => format!("{}.{name}", folder(input)),
            Scope::AudioMode => format!("{}.{name}", self.audio_folder()),
            Scope::Mode => format!("{}.{name}", self.mode_folder(input)),
        }
    }

    /// The value that a setting has as long as nobody changes it.
    pub fn usual(&self, setting: &Setting, input: Input) -> i16 {
        match setting.usual {
            Usual::Value(value) => value,
            Usual::Look(get, _) => get(&self.usual_look(input)),
            Usual::Tone(get, _) => get(&self.usual_tone()),
        }
    }
}

impl Kind {
    fn is_mode(self) -> bool {
        matches!(self, Self::Mode)
    }
}

/// The value with this word.
fn read(kind: Kind, word: &str) -> Option<i16> {
    let words = match kind {
        Kind::Level(lowest, highest) => {
            let level = word.parse().ok();
            return level.filter(|level| (lowest..=highest).contains(level));
        }
        Kind::Switch => SWITCH,
        Kind::Choice(words) => words,
        Kind::Mode => return None,
    };
    let place = words.iter().position(|known| *known == word)?;
    Some(place as i16)
}

/// The first part of the lines for an input.
fn folder(input: Input) -> String {
    input.id()
}

fn name_line(input: Input) -> String {
    format!("{}.name_input", folder(input))
}

/// A name in the form that fits into a line and on the screen.
fn tidy(name: &str) -> String {
    let clean = name.trim().chars().filter(|letter| !letter.is_control());
    let name: String = clean.take(LONGEST_NAME).collect();
    name.trim().into()
}

#[cfg(test)]
mod tests;
