// SPDX-License-Identifier: GPL-2.0-or-later
//! What somebody types on a phone for the optional desktop. Phone Control reads it from
//! `/lumo/keyboard` (docs/phone-api.md) and gives Base one `Batch` in one field of a line.
//! Base passes each character and each key on to `lumo-desktop` as `Typed`.
//!
//! A key has the number that Linux gives it on an American keyboard, whatever layout the
//! desktop uses. `Stroke::new` is the only way to make one, so no program can pass on a
//! combination that ends the desktop. Nothing here has Debug, because typed text must never
//! get into a message.
use std::fmt::Write;

/// Events in one batch.
pub const LIMIT: usize = 32;
/// Characters in one text.
pub const LONGEST_TEXT: usize = 256;

pub const CTRL: u8 = 1;
pub const ALT: u8 = 2;
pub const SHIFT: u8 = 4;
pub const SUPER: u8 = 8;
/// Name, bit and key number.
pub const MODIFIERS: [(&str, u8, u16); 4] = [
    ("CTRL", CTRL, 29),
    ("ALT", ALT, 56),
    ("SHIFT", SHIFT, 42),
    ("SUPER", SUPER, 125),
];

const BACKSPACE: u16 = 14;
const HOME: u16 = 102;
const SUPER_KEY: u16 = 125;
/// All that a phone can press. The first `PLAIN` ones also go without Ctrl, Alt or Super. The
/// others would only write a character, and that comes as text.
pub const KEYS: [(&str, u16); 66] = [
    ("ESC", 1),
    ("TAB", 15),
    ("ENTER", 28),
    ("BACKSPACE", BACKSPACE),
    ("DELETE", 111),
    ("INSERT", 110),
    ("HOME", HOME),
    ("END", 107),
    ("PAGE_UP", 104),
    ("PAGE_DOWN", 109),
    ("UP", 103),
    ("DOWN", 108),
    ("LEFT", 105),
    ("RIGHT", 106),
    ("SPACE", 57),
    ("SUPER", SUPER_KEY),
    ("F1", 59),
    ("F2", 60),
    ("F3", 61),
    ("F4", 62),
    ("F5", 63),
    ("F6", 64),
    ("F7", 65),
    ("F8", 66),
    ("F9", 67),
    ("F10", 68),
    ("F11", 87),
    ("F12", 88),
    ("A", 30),
    ("B", 48),
    ("C", 46),
    ("D", 32),
    ("E", 18),
    ("F", 33),
    ("G", 34),
    ("H", 35),
    ("I", 23),
    ("J", 36),
    ("K", 37),
    ("L", 38),
    ("M", 50),
    ("N", 49),
    ("O", 24),
    ("P", 25),
    ("Q", 16),
    ("R", 19),
    ("S", 31),
    ("T", 20),
    ("U", 22),
    ("V", 47),
    ("W", 17),
    ("X", 45),
    ("Y", 21),
    ("Z", 44),
    ("0", 11),
    ("1", 2),
    ("2", 3),
    ("3", 4),
    ("4", 5),
    ("5", 6),
    ("6", 7),
    ("7", 8),
    ("8", 9),
    ("9", 10),
    ("MINUS", 12),
    ("EQUAL", 13),
];
const PLAIN: usize = 28;

/// One press and release of a key, with the modifiers held around it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stroke {
    code: u16,
    mods: u8,
}

impl Stroke {
    /// None for an unknown key, for one that only writes a character, and for what would end
    /// or leave the desktop: Ctrl+Alt with a function key, Backspace or Home.
    pub fn new(code: u16, mods: u8) -> Option<Self> {
        let at = KEYS.iter().position(|&(_, known)| known == code)?;
        let leaves = matches!(code, BACKSPACE | HOME | 59..=68 | 87 | 88);
        if mods > CTRL | ALT | SHIFT | SUPER
            || at >= PLAIN && mods & (CTRL | ALT | SUPER) == 0
            || leaves && mods & (CTRL | ALT) == CTRL | ALT
        {
            return None;
        }
        // The key doesn't hold itself.
        let own = if code == SUPER_KEY { SUPER } else { 0 };
        let mods = mods & !own;
        Some(Self { code, mods })
    }

    pub fn named(key: &str, mods: u8) -> Option<Self> {
        let (_, code) = KEYS.iter().find(|(name, _)| *name == key)?;
        Self::new(*code, mods)
    }

    pub fn code(self) -> u16 {
        self.code
    }

    pub fn mods(self) -> u8 {
        self.mods
    }
}

/// One step of a batch on its way into the desktop.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Typed {
    /// Never a control character.
    Char(char),
    Stroke(Stroke),
}

impl Typed {
    pub fn char(number: u32) -> Option<Self> {
        let char = char::from_u32(number).filter(|char| !char.is_control())?;
        Some(Self::Char(char))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Event {
    Text(String),
    Stroke(Stroke),
}

impl Event {
    /// None for an empty or too long text and for one with a control character.
    pub fn text(text: &str) -> Option<Self> {
        let count = text.chars().count();
        ((1..=LONGEST_TEXT).contains(&count) && !text.chars().any(char::is_control))
            .then(|| Self::Text(text.into()))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Batch {
    pub visit: u32,
    /// From 1 on.
    pub seq: u64,
    pub events: Vec<Event>,
}

impl Batch {
    /// A text has its number of characters in front, because it can contain anything else.
    pub fn line(&self) -> String {
        let mut line = format!("{} {}", self.visit, self.seq);
        for event in &self.events {
            match event {
                Event::Text(text) => write!(line, " S {} {text}", text.chars().count()),
                Event::Stroke(stroke) => write!(line, " K {} {}", stroke.code, stroke.mods),
            }
            .unwrap();
        }
        line
    }

    /// All of it or nothing.
    pub fn read(line: &str) -> Option<Self> {
        let mut rest = line;
        let mut word = |count: Option<usize>| {
            let end = match count {
                // One more than there are characters is the end of the line.
                Some(count) => {
                    let mut ends = rest.char_indices().map(|(at, _)| at);
                    ends.nth(count)
                        .or_else(|| (rest.chars().count() == count).then_some(rest.len()))?
                }
                None => rest.find(' ').unwrap_or(rest.len()),
            };
            let (word, after) = rest.split_at(end);
            rest = match after.strip_prefix(' ') {
                // Nothing may follow the last word, not even a space.
                Some("") => return None,
                Some(more) => more,
                None if after.is_empty() => "",
                None => return None,
            };
            (!word.is_empty()).then_some((word, rest.is_empty()))
        };
        let visit = word(None)?.0.parse().ok()?;
        let (seq, mut is_last) = word(None)?;
        let seq = seq.parse().ok()?;
        if !(1..=i64::MAX as u64).contains(&seq) {
            return None;
        }
        let mut events = Vec::new();
        while !is_last {
            let kind = word(None)?.0;
            let number = word(None)?.0;
            let (event, end) = match kind {
                "S" => {
                    let (text, end) = word(Some(number.parse().ok()?))?;
                    (Event::text(text)?, end)
                }
                "K" => {
                    let (mods, end) = word(None)?;
                    let stroke = Stroke::new(number.parse().ok()?, mods.parse().ok()?)?;
                    (Event::Stroke(stroke), end)
                }
                _ => return None,
            };
            events.push(event);
            is_last = end;
        }
        (1..=LIMIT)
            .contains(&events.len())
            .then_some(Self { visit, seq, events })
    }

    /// Its characters and keys in their order.
    pub fn typed(&self) -> impl Iterator<Item = Typed> {
        self.events.iter().flat_map(|event| {
            let (text, stroke) = match event {
                Event::Text(text) => (text.as_str(), None),
                Event::Stroke(stroke) => ("", Some(Typed::Stroke(*stroke))),
            };
            text.chars().map(Typed::Char).chain(stroke)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(key: &str, mods: u8) -> Event {
        Event::Stroke(Stroke::named(key, mods).unwrap())
    }

    #[test]
    fn every_text_and_key_comes_back_from_its_line() {
        let events = [
            Event::text("Hello 🌍 K 1 0").unwrap(),
            stroke("TAB", SHIFT),
            Event::text(" ").unwrap(),
            Event::text("ends with a space ").unwrap(),
            stroke("C", CTRL),
            Event::text(&"é".repeat(LONGEST_TEXT)).unwrap(),
        ];
        for last in 1..=events.len() {
            let batch = Batch {
                visit: u32::MAX,
                seq: i64::MAX as u64,
                events: events[..last].to_vec(),
            };
            assert!(
                Batch::read(&batch.line()).is_some_and(|read| read == batch),
                "{last}"
            );
        }
        let batch = Batch::read("7 1 S 2 a  K 28 0").unwrap();
        let enter = Typed::Stroke(Stroke::new(28, 0).unwrap());
        assert!(
            batch
                .typed()
                .eq([Typed::Char('a'), Typed::Char(' '), enter])
        );
    }

    #[test]
    fn a_bad_part_refuses_the_whole_batch() {
        let many = format!("1 1{}", " K 28 0".repeat(LIMIT + 1));
        let long = format!(
            "1 1 S {} {}",
            LONGEST_TEXT + 1,
            "a".repeat(LONGEST_TEXT + 1)
        );
        for line in [
            "",
            "1",
            "1 1",
            "1 1 ",
            "1 0 K 28 0",
            "-1 1 K 28 0",
            "4294967296 1 K 28 0",
            "1 9223372036854775808 K 28 0",
            "1 1 K 28",
            "1 1 K 28 0 ",
            "1 1 K 28 16",
            "1 1 K 400 0",
            "1 1 K 30 0",
            "1 1 S 0 ",
            "1 1 S 3 ab",
            "1 1 S 1 ab",
            "1 1 S 2 a\n",
            "1 1 S 1 a X",
            "1 1 M 3 4",
            &many,
            &long,
        ] {
            assert!(Batch::read(line).is_none(), "{line}");
        }
    }

    #[test]
    fn only_what_stays_in_the_desktop_is_a_stroke() {
        for (at, (key, code)) in KEYS.into_iter().enumerate() {
            assert_eq!(Stroke::named(key, 0).is_some(), at < PLAIN, "{key}");
            assert_eq!(Stroke::named(key, SHIFT).is_some(), at < PLAIN, "{key}");
            for held in [CTRL, ALT, SUPER, CTRL | SHIFT] {
                assert!(
                    Stroke::named(key, held).is_some_and(|s| s.code() == code),
                    "{key}"
                );
            }
            let leaves =
                key.len() > 1 && key.starts_with('F') || matches!(key, "BACKSPACE" | "HOME");
            for more in [0, SHIFT, SUPER] {
                assert_eq!(
                    Stroke::named(key, CTRL | ALT | more).is_none(),
                    leaves,
                    "{key}"
                );
            }
            let same = KEYS
                .iter()
                .filter(|(name, number)| *name == key || *number == code);
            assert_eq!(same.count(), 1, "{key}");
        }
        assert!(Stroke::named("SUPER", SUPER | SHIFT).is_some_and(|s| s.mods() == SHIFT));
        assert!(Stroke::named("LEFTMETA", 0).is_none());
        assert!(Typed::char(0x1f30d) == Some(Typed::Char('🌍')));
        for number in [0, 10, 0x7f, 0x85, 0xd800, 0x11_0000] {
            assert!(Typed::char(number).is_none());
        }
    }
}
