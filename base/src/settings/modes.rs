// SPDX-License-Identifier: GPL-2.0-or-later
//! The picture modes that a person can choose: the usual six, and the ones that they saved.
//!
//! A usual mode has values of its own for each input, and HDMI-5 begins with low latency. Once a person changes one of them,
//! its name gets a star, which is how the TV's network interface marks it, and `reset_mode`
//! brings the usual values back. A saved mode has a name and one set of values for all
//! inputs. It is made from a usual mode and stays one of its kind: a mode from Computer
//! still shows the full color of a computer.
//!
//! Lumo chooses the mode of an input that has `AUTOMATIC_MODE`, see `Mode::for_purpose`. The line of its
//! mode is `AUTOMATIC` then. Changes to the values count for the mode of that moment, as always, so they
//! come back with the next picture of the same purpose. An input without a line has the usual value of
//! `AUTOMATIC_MODE`, which is on. Every choice of a person has always written a line, also that of
//! Standard, so a mode that was chosen before Lumo could do this stays.
//!
//! In the file, the values of a usual mode are in lines like `hdmi1.Game.backlight`. A
//! saved mode has a number, and lines like `mode1.name`, `mode1.from` and
//! `mode1.backlight`. Those for an HDR picture are in `hdmi1.HDR.Game.backlight` and
//! `mode1.HDR.backlight`. The star and `reset_mode` are about the values that count at the
//! moment, and a saved mode takes both.
use super::{Scope, Settings, folder, picture, tidy};
use crate::input::{Input, Path};
use crate::look::{Level, Look, Mode};
use crate::signal::Purpose;
use std::ops::Bound;

/// The names of the usual modes, in the order of `Mode::ALL`.
pub const USUAL: [&str; Mode::ALL.len()] = [
    "Standard",
    "Calibrated",
    "Calibrated Dark",
    "Vivid",
    "Game",
    "Computer",
];
/// The line of an input whose mode Lumo chooses. A version that does not know this word shows the
/// input in Standard.
const AUTOMATIC: &str = "Automatic";
/// How many modes a person can save.
const MOST: usize = 20;
/// The part of a line that marks a value for an HDR picture.
const FOR_HDR: &str = "HDR";

/// Why a mode cannot be saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    NoName,
    /// A mode has this name already.
    Taken,
    /// `MOST` modes are saved.
    Full,
}

impl Settings {
    /// The usual mode that the present one is, or that it is made from.
    pub fn mode(&self, input: Input) -> Mode {
        let name = self.mode_line(input);
        let from = self.lines.get(&format!("{name}.from"));
        usual(from.map_or(name, String::as_str)).unwrap_or(Mode::Standard)
    }

    /// The usual values of the present mode.
    ///
    /// HDMI-5 is the socket for a computer, so its pictures come as early as possible in every
    /// usual mode. On a TV with 1080p at 120 Hz, a change was seen 6 ms after it had left the
    /// computer, and 39 ms without this. A saved mode has the same values at every input, so it
    /// only has this if somebody has chosen it, or has saved the mode at HDMI-5.
    ///
    /// A mode that Lumo has chosen follows the light in the room. Otherwise a film in the evening
    /// would be much brighter than the television before it. The light of Computer is low already.
    pub(super) fn usual_look(&self, input: Input) -> Look {
        let mode = self.mode(input);
        let look = if self.hdr {
            mode.hdr_look()
        } else {
            mode.look()
        };
        let is_quick = input.path() == Path::Converter && !self.is_saved_mode(input);
        let follows_room = !self.hdr && self.chooses_mode(input) && mode != Mode::Computer;
        Look {
            low_latency: look.low_latency || is_quick,
            auto_brightness: match follows_room {
                true => Level::Medium,
                false => look.auto_brightness,
            },
            ..look
        }
    }

    /// Whether Lumo chooses the mode of this input.
    pub fn chooses_mode(&self, input: Input) -> bool {
        match self.lines.get(&line(input)) {
            Some(word) => word == AUTOMATIC,
            None => self.usual(&picture::AUTOMATIC_MODE, input) != 0,
        }
    }

    /// Let Lumo choose it, or keep the one of this moment.
    pub(super) fn let_choose_mode(&mut self, input: Input, on: bool) {
        let word = if on { AUTOMATIC } else { self.mode_line(input) };
        self.lines.insert(line(input), word.to_owned());
    }

    /// What Lumo has chosen the present mode for, if it was Lumo and the picture shows it.
    pub fn chosen_for(&self, input: Input) -> Option<Purpose> {
        let is_known = self.chooses_mode(input) && self.purpose() != Purpose::Any;
        is_known.then(|| self.purpose())
    }

    /// The name of the present mode, with a star if it has been changed.
    pub fn mode_title(&self, input: Input) -> String {
        self.modes(input)
            .swap_remove(self.mode_place(input) as usize)
    }

    /// Whether the present mode is one that a person has saved.
    pub fn is_saved_mode(&self, input: Input) -> bool {
        self.saved(self.mode_line(input)).is_some()
    }

    /// Whether the present mode is a usual one with other values than usual.
    pub fn is_changed_mode(&self, input: Input) -> bool {
        !self.is_saved_mode(input) && self.has_lines(&format!("{}.", self.mode_folder(input)))
    }

    /// Give the present mode its usual values again. A saved one has none.
    pub fn reset_mode(&mut self, input: Input) {
        if !self.is_saved_mode(input) {
            self.forget(&format!("{}.", self.mode_folder(input)));
        }
    }

    /// Whether there is room for one more.
    pub fn can_save_mode(&self) -> bool {
        self.numbers().len() < MOST
    }

    /// Save the values of the present mode under a new name and choose that mode. The
    /// present one stays as it is.
    pub fn save_mode(&mut self, input: Input, name: &str) -> Result<(), Refused> {
        let name = tidy(name);
        let plain = name.trim_end_matches('*').trim();
        if plain.is_empty() {
            return Err(Refused::NoName);
        }
        let known = self.modes(input);
        let mut known = known.iter().map(|known| known.trim_end_matches('*'));
        if known.any(|known| known.to_lowercase() == plain.to_lowercase()) {
            return Err(Refused::Taken);
        }
        let numbers = self.numbers();
        let free = (1..=MOST).find(|number| !numbers.contains(number));
        let new = format!("mode{}", free.ok_or(Refused::Full)?);
        let from = USUAL[self.mode(input) as usize];
        let present = self.clone();
        self.lines.insert(format!("{new}.name"), plain.into());
        self.lines.insert(format!("{new}.from"), from.into());
        self.lines.insert(line(input), new);
        for hdr in [!present.hdr, present.hdr] {
            let from = Self {
                hdr,
                ..present.clone()
            };
            self.hdr = hdr;
            for setting in picture::all().filter(|s| s.scope == Scope::Mode) {
                self.set(setting, input, from.value(setting, input));
            }
        }
        Ok(())
    }

    /// Delete the present mode if somebody has saved it. Its inputs get the usual mode
    /// that it was made from.
    pub fn delete_mode(&mut self, input: Input) {
        let name = self.mode_line(input).to_owned();
        if self.saved(&name).is_none() {
            return;
        }
        let from = USUAL[self.mode(input) as usize];
        for input in Input::ALL.into_iter().chain([Input::CAST, Input::APP]) {
            if self.mode_line(input) == name {
                self.lines.insert(line(input), from.into());
            }
        }
        self.forget(&format!("{name}."));
    }

    /// The names of all modes, as this input has them.
    pub(super) fn modes(&self, input: Input) -> Vec<String> {
        let usual = USUAL.iter().map(|name| {
            let changed = self.has_lines(&format!("{}.", self.usual_folder(input, name)));
            format!("{name}{}", if changed { "*" } else { "" })
        });
        let saved = self.numbers().into_iter();
        let saved = saved.filter_map(|number| self.saved(&format!("mode{number}")));
        usual.chain(saved.map(Into::into)).collect()
    }

    pub(super) fn mode_count(&self) -> usize {
        USUAL.len() + self.numbers().len()
    }

    /// The place of the present mode among all.
    pub(super) fn mode_place(&self, input: Input) -> i16 {
        let name = self.mode_line(input);
        let number = |name: &str| name.strip_prefix("mode")?.parse::<usize>().ok();
        let saved = || {
            let number = number(name)?;
            let place = self.numbers().iter().position(|known| *known == number)?;
            Some(USUAL.len() + place)
        };
        let place = usual(name).map(|mode| mode as usize).or_else(saved);
        place.unwrap_or(0) as i16
    }

    pub(super) fn choose_mode(&mut self, input: Input, place: usize) {
        let name = match USUAL.get(place) {
            Some(name) => (*name).into(),
            None => format!("mode{}", self.numbers()[place - USUAL.len()]),
        };
        self.lines.insert(line(input), name);
    }

    /// The first part of the lines for the values of the present mode.
    pub(super) fn mode_folder(&self, input: Input) -> String {
        let name = self.mode_line(input);
        match self.saved(name) {
            Some(_) if self.hdr => format!("{name}.{FOR_HDR}"),
            Some(_) => name.into(),
            None => self.usual_folder(input, USUAL[self.mode(input) as usize]),
        }
    }

    /// The same for a usual mode.
    fn usual_folder(&self, input: Input, mode: &str) -> String {
        let input = folder(input);
        if self.hdr {
            format!("{input}.{FOR_HDR}.{mode}")
        } else {
            format!("{input}.{mode}")
        }
    }

    /// The present mode as its line has it: a usual name, or `mode` with a number. If Lumo chooses it,
    /// the one for the present picture.
    fn mode_line(&self, input: Input) -> &str {
        if self.chooses_mode(input) {
            return USUAL[Mode::for_purpose(self.purpose()) as usize];
        }
        self.lines
            .get(&line(input))
            .map_or(USUAL[0], String::as_str)
    }

    /// The name of a saved mode, from its place in the file.
    fn saved(&self, mode: &str) -> Option<&str> {
        self.lines.get(&format!("{mode}.name")).map(String::as_str)
    }

    /// The numbers of all saved modes.
    fn numbers(&self) -> Vec<usize> {
        let named = |number: &usize| self.saved(&format!("mode{number}")).is_some();
        (1..=MOST).filter(named).collect()
    }

    /// Whether the name of any line begins like this.
    pub(super) fn has_lines(&self, start: &str) -> bool {
        let from = (Bound::Included(start), Bound::Unbounded);
        let first = self.lines.range::<str, _>(from).next();
        first.is_some_and(|(line, _)| line.starts_with(start))
    }

    /// Remove all lines whose names begin like this.
    pub(super) fn forget(&mut self, start: &str) {
        self.lines.retain(|line, _| !line.starts_with(start));
    }
}

fn usual(name: &str) -> Option<Mode> {
    let place = USUAL.iter().position(|known| *known == name)?;
    Some(Mode::ALL[place])
}

/// The name of the line for the mode of an input.
fn line(input: Input) -> String {
    format!("{}.{}", folder(input), picture::PICTURE_MODE.name())
}
