// SPDX-License-Identifier: GPL-2.0-or-later
//! What somebody types on a phone, as a second virtual keyboard in the compositor. Its keymap
//! is our own. Each character is a key of its own there, so a text arrives as it is, whatever
//! layout the person has chosen for the keyboard at the TV. The other keys have the names of
//! `lumo_line::typing::KEYS`, so Ctrl+Z is Ctrl+Z on every layout too.
//!
//! The compositor tells the programs about another keymap when the two keyboards take turns,
//! and a key held on the one is no modifier for the other. A new character makes a new keymap,
//! which every program with the focus has to read, so the common ones are there from the
//! start. Nothing here logs or keeps a text, only which characters the keymap has.
use crate::keymap::Keymap;
use crate::wire::{KEYBOARD_MANAGER, SEAT, Wire};
use lumo_line::typing::{KEYS, MODIFIERS, Stroke, Typed};
use std::fmt::Write;
use std::io::Result;
use std::path::{Path, PathBuf};

/// The first key with a character. Linux has no names for most of these numbers, and none
/// that a program would take for Enter or Escape. Keys end at 768 in all of our messages.
const FIRST: u32 = 512;
const ROOM: usize = 256;

pub(crate) struct Typing {
    keyboard: u32,
    keymap: Keymap,
    chars: Vec<char>,
    dir: PathBuf,
}

impl Typing {
    pub fn new(wire: &mut Wire, dir: &Path) -> Result<Self> {
        let keyboard = wire.id()?;
        wire.send(KEYBOARD_MANAGER, 0, &[SEAT, keyboard])?;
        let chars = common();
        Ok(Self {
            keyboard,
            keymap: Keymap::read(wire, keyboard, dir, &text(&chars))?,
            chars,
            dir: dir.into(),
        })
    }

    pub fn typed(&mut self, wire: &Wire, time: u32, typed: Typed) -> Result<()> {
        match typed {
            Typed::Char(char) => {
                let at = self.place(wire, char)?;
                self.tap(wire, time, FIRST + at as u32)
            }
            Typed::Stroke(stroke) => self.stroke(wire, time, stroke),
        }
    }

    fn stroke(&mut self, wire: &Wire, time: u32, stroke: Stroke) -> Result<()> {
        let held = MODIFIERS
            .iter()
            .filter(|(_, bit, _)| stroke.mods() & bit != 0);
        for &(.., code) in held.clone() {
            self.key(wire, time, code.into(), true)?;
        }
        self.tap(wire, time, stroke.code().into())?;
        for &(.., code) in held.rev() {
            self.key(wire, time, code.into(), false)?;
        }
        Ok(())
    }

    fn tap(&mut self, wire: &Wire, time: u32, code: u32) -> Result<()> {
        self.key(wire, time, code, true)?;
        self.key(wire, time, code, false)
    }

    fn key(&mut self, wire: &Wire, time: u32, code: u32, is_down: bool) -> Result<()> {
        wire.send(self.keyboard, 1, &[time, code, is_down.into()])?;
        self.keymap
            .update(wire, self.keyboard, code, is_down.into())
    }

    /// Where the keymap has this character, after a new keymap if necessary. No key is down
    /// then, because each one comes with its release.
    fn place(&mut self, wire: &Wire, char: char) -> Result<usize> {
        if let Some(at) = self.chars.iter().position(|&known| known == char) {
            return Ok(at);
        }
        if self.chars.len() == ROOM {
            self.chars = common();
        }
        self.chars.push(char);
        self.keymap = Keymap::read(wire, self.keyboard, &self.dir, &text(&self.chars))?;
        Ok(self.chars.len() - 1)
    }
}

/// The printable part of Latin-1, which most of Western Europe writes with.
fn common() -> Vec<char> {
    (' '..='~').chain('\u{a0}'..='\u{ff}').collect()
}

/// The names of a key's characters or its function in a keymap, without and with Shift.
fn symbols(name: &str) -> String {
    const SHIFTED: [&str; 10] = [
        "parenright",
        "exclam",
        "at",
        "numbersign",
        "dollar",
        "percent",
        "asciicircum",
        "ampersand",
        "asterisk",
        "parenleft",
    ];
    let own = match name {
        "ESC" => "Escape",
        "TAB" => "Tab, ISO_Left_Tab",
        "ENTER" => "Return",
        "BACKSPACE" => "BackSpace",
        "DELETE" => "Delete",
        "INSERT" => "Insert",
        "HOME" => "Home",
        "END" => "End",
        "PAGE_UP" => "Prior",
        "PAGE_DOWN" => "Next",
        "UP" => "Up",
        "DOWN" => "Down",
        "LEFT" => "Left",
        "RIGHT" => "Right",
        "SPACE" => "space",
        "SUPER" => "Super_L",
        "MINUS" => "minus, underscore",
        "EQUAL" => "equal, plus",
        _ => match (name.len(), name.as_bytes()[0]) {
            (1, digit @ b'0'..=b'9') => {
                return format!("{name}, {}", SHIFTED[usize::from(digit - b'0')]);
            }
            (1, _) => return format!("{}, {name}", name.to_ascii_lowercase()),
            // The function keys have the same names there.
            _ => name,
        },
    };
    own.into()
}

/// The keymap as text. Its types and its modifiers come from the layouts that libxkbcommon
/// brings, so programs find Alt and Super under the names that they look for.
fn text(chars: &[char]) -> String {
    let (mut codes, mut keys) = (String::new(), String::new());
    let mut add = |code: u32, symbols: &str| {
        let _ = writeln!(codes, "<K{code}> = {};", code + 8);
        let _ = writeln!(keys, "key <K{code}> {{ [ {symbols} ] }};");
    };
    for (name, code) in KEYS {
        add(code.into(), &symbols(name));
    }
    add(29, "Control_L");
    add(42, "Shift_L");
    add(56, "Alt_L");
    for (at, char) in (FIRST..).zip(chars) {
        add(at, &format!("U{:04X}", u32::from(*char)));
    }
    let last = FIRST + 8 + ROOM as u32;
    format!(
        "xkb_keymap {{\n\
         xkb_keycodes \"phone\" {{ minimum = 8; maximum = {last};\n{codes}}};\n\
         xkb_types \"phone\" {{ include \"complete\" }};\n\
         xkb_compat \"phone\" {{ include \"complete\" }};\n\
         xkb_symbols \"phone\" {{\n{keys}\
         modifier_map Shift {{ <K42> }};\n\
         modifier_map Control {{ <K29> }};\n\
         modifier_map Mod1 {{ <K56> }};\n\
         modifier_map Mod4 {{ <K125> }};\n\
         }};\n}};\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::{xkb_state_key_get_one_sym, xkb_state_key_get_utf32};
    use crate::wire::test_pair;
    use lumo_line::typing::{ALT, CTRL, SHIFT, SUPER};
    use std::io::Read;
    use std::os::unix::net::UnixStream;

    /// Every request for this keyboard as its number and its values, without descriptors.
    fn sent(peer: &mut UnixStream) -> Vec<(u16, Vec<u32>)> {
        peer.set_nonblocking(true).unwrap();
        let mut bytes = Vec::new();
        let _ = peer.read_to_end(&mut bytes);
        let mut words = bytes
            .as_chunks()
            .0
            .iter()
            .map(|word| u32::from_ne_bytes(*word));
        let mut all = Vec::new();
        while let Some(object) = words.next() {
            let head = words.next().unwrap();
            let values = words.by_ref().take((head >> 16) as usize / 4 - 2).collect();
            if object != KEYBOARD_MANAGER {
                all.push((head as u16, values));
            }
        }
        all
    }

    fn typing() -> (Typing, Wire, UnixStream) {
        let (mut wire, mut peer) = test_pair().unwrap();
        let typing = Typing::new(&mut wire, &std::env::temp_dir()).unwrap();
        let first = sent(&mut peer);
        assert!(first.len() == 1 && first[0].0 == 0, "one keymap");
        (typing, wire, peer)
    }

    fn char_at(typing: &Typing, code: u32) -> Option<char> {
        // SAFETY: `typing` owns this live state.
        char::from_u32(unsafe { xkb_state_key_get_utf32(typing.keymap.state(), code + 8) })
    }

    #[test]
    fn each_character_is_a_key_that_gives_exactly_this_character() {
        let (mut typing, wire, mut peer) = typing();
        for char in "aZ ~\"\\ß€я漢🌍".chars() {
            let is_common = (char as u32) < 0x100;
            typing.typed(&wire, 5, Typed::Char(char)).unwrap();
            let mut all = sent(&mut peer);
            if !is_common {
                assert_eq!(all.remove(0).0, 0, "a new keymap comes first");
            }
            let [(1, down), (1, up)] = all.as_slice() else {
                panic!("a press and a release, and no modifier")
            };
            assert_eq!((down[0], down[2], up[2]), (5, 1, 0));
            assert!(down[1] == up[1] && (FIRST..768).contains(&down[1]));
            assert_eq!(char_at(&typing, down[1]), Some(char));
            // It is there from now on.
            typing.typed(&wire, 6, Typed::Char(char)).unwrap();
            assert_eq!(sent(&mut peer).len(), 2);
        }
    }

    #[test]
    fn a_full_keymap_starts_again_with_the_common_ones() {
        let (mut typing, wire, mut peer) = typing();
        let many = ('\u{4e00}'..).take(ROOM - common().len());
        for char in many.chain(['я', 'é']) {
            typing.typed(&wire, 0, Typed::Char(char)).unwrap();
            let code = sent(&mut peer).last().unwrap().1[1];
            assert_eq!(char_at(&typing, code), Some(char));
        }
        assert_eq!(typing.chars.len(), common().len() + 1);
    }

    #[test]
    fn a_key_comes_between_its_modifiers_and_leaves_none_down() {
        let (mut typing, wire, mut peer) = typing();
        for (key, mods, held) in [
            ("C", CTRL, 4),
            ("F4", ALT, 8),
            ("TAB", SHIFT, 1),
            ("SUPER", 0, 0),
            ("9", CTRL | ALT | SHIFT | SUPER, 1 | 4 | 8 | 64),
        ] {
            let stroke = Stroke::named(key, mods).unwrap();
            typing.typed(&wire, 0, Typed::Stroke(stroke)).unwrap();
            let (mut now, mut pressed, mut down) = (0, None, 0);
            for (kind, values) in sent(&mut peer) {
                match kind {
                    1 if values[1] == u32::from(stroke.code()) && values[2] == 1 => {
                        pressed = Some(now);
                        down += 1;
                    }
                    1 if values[2] == 1 => down += 1,
                    1 => down -= 1,
                    2 => now = values[0],
                    _ => panic!("no other request"),
                }
            }
            assert_eq!((pressed, now, down), (Some(held), 0, 0), "{key}");
        }
    }

    #[test]
    fn every_key_of_a_phone_has_a_symbol() {
        let (typing, ..) = typing();
        for (name, code) in KEYS {
            // SAFETY: `typing` owns this live state.
            let symbol =
                unsafe { xkb_state_key_get_one_sym(typing.keymap.state(), u32::from(code) + 8) };
            assert_ne!(symbol, 0, "{name}");
            let only = char_at(&typing, code.into()).filter(|_| name.len() == 1);
            let expected = name.to_ascii_lowercase().chars().next();
            assert!(only.is_none() || only == expected, "{name}");
        }
    }
}
