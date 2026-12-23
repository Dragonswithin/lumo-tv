// SPDX-License-Identifier: GPL-2.0-or-later
//! Which phones may control the TV.
//!
//! There are two lists. The original manager's own one is read at each start and
//! never written, so phones from before Lumo stay paired, and the way back to the
//! original finds its file unchanged. Lumo's list has the phones that paired with
//! Lumo, and the marks of keys from the original's list that no longer count, because
//! the phone was removed or has paired again.
//!
//! Lumo never saves a key, only its SHA-256. A key has 256 random bits, so that is
//! enough to recognize it and no help in finding it. Comparing two of these needs no
//! special care either: what a wrong key's comparison takes says nothing about a key.
//!
//! If Lumo's list is damaged or was changed by someone else, nobody is paired. The
//! original's list does not count then, because nobody knows which of its phones the
//! owner has removed. The owner pairs again with the PIN on the screen.
use crate::file::{Folder, random};
use crate::pickle;
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::rc::Rc;

const FILE: &str = "phones.json";
/// As many as the original manager keeps.
pub const MOST: usize = 30;

/// The SHA-256 of a key, saved as 64 digits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
struct Mark([u8; 32]);

impl Mark {
    fn of(key: &str) -> Self {
        let hash = digest(&SHA256, key.as_bytes());
        Self(hash.as_ref().try_into().expect("32 bytes"))
    }
}

/// Bytes as digits, two for each.
fn digits(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

impl From<Mark> for String {
    fn from(mark: Mark) -> Self {
        digits(&mark.0)
    }
}

impl TryFrom<String> for Mark {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        const WRONG: &str = "not a SHA-256";
        let mut mark = [0; 32];
        if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(WRONG);
        }
        for (at, byte) in mark.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[2 * at..2 * at + 2], 16).map_err(|_| WRONG)?;
        }
        Ok(Self(mark))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phone {
    /// The name that the phone's program gave itself when it paired.
    pub id: String,
    /// The name for people.
    pub name: String,
    key: Mark,
}

/// Lumo's own list, as it is on the card.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    phones: Vec<Phone>,
    /// Keys of the original's list that no longer count.
    removed: Vec<Mark>,
    /// Whether the original's list counts at all.
    original: bool,
}

pub struct Phones {
    folder: Rc<Folder>,
    /// Phones of the original's list that still count.
    before: Vec<Phone>,
    saved: Saved,
}

/// What the owner should know about the lists, for the TV's log.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trouble {
    /// Lumo's list is damaged, so every phone has to pair again.
    Damaged,
    /// The original's list cannot be read, so its phones have to pair again.
    Unreadable,
}

impl Phones {
    /// Read both lists. `original` is the file of the original manager.
    pub fn read(folder: Rc<Folder>, original: &Path) -> (Self, Option<Trouble>) {
        let empty = |original| Saved {
            phones: Vec::new(),
            removed: Vec::new(),
            original,
        };
        let known = folder.read(FILE).ok().map(|text| match text {
            Some(text) => serde_json::from_slice(&text).ok(),
            None => Some(empty(true)),
        });
        let known = known.flatten();
        let mut trouble = known.is_none().then_some(Trouble::Damaged);
        let mut saved = known.unwrap_or_else(|| empty(false));
        let mut before = Vec::new();
        if saved.original {
            match fs::read(original) {
                Ok(data) => match pickle::phones(&data) {
                    Ok(records) => before = records,
                    Err(pickle::Unreadable) => trouble = Some(Trouble::Unreadable),
                },
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(_) => trouble = Some(Trouble::Unreadable),
            }
        }
        let before = before.into_iter().map(|record| Phone {
            key: Mark::of(&record.key),
            id: record.id,
            name: record.name,
        });
        let (gone, before): (Vec<_>, Vec<_>) =
            before.partition(|phone| saved.removed.contains(&phone.key));
        // The original may have dropped a phone itself. Its mark is of no use then.
        if trouble.is_none() {
            saved.removed = gone.into_iter().map(|phone| phone.key).collect();
        }
        (
            Self {
                folder,
                before,
                saved,
            },
            trouble,
        )
    }

    pub fn list(&self) -> impl Iterator<Item = &Phone> {
        self.before.iter().chain(&self.saved.phones)
    }

    /// The phone that has this key.
    pub fn find(&self, key: &str) -> Option<&Phone> {
        let mark = Mark::of(key);
        self.list().find(|phone| phone.key == mark)
    }

    /// Whether a phone could pair now. One that is known already takes no new place.
    pub fn room(&self, id: &str) -> bool {
        self.list().filter(|phone| phone.id != id).count() < MOST
    }

    /// Give a phone a new key and forget its earlier one. The key is only here and
    /// on the phone. If it cannot be saved, nothing changes.
    pub fn add(&mut self, id: &str, name: &str) -> io::Result<String> {
        let mut bytes = [0; 32];
        random(&mut bytes)?;
        let key = digits(&bytes);
        let phone = Phone {
            id: id.to_owned(),
            name: name.to_owned(),
            key: Mark::of(&key),
        };
        self.change(id, Some(phone))?;
        Ok(key)
    }

    /// Returns whether there was such a phone.
    pub fn remove(&mut self, id: &str) -> io::Result<bool> {
        let known = self.list().any(|phone| phone.id == id);
        if known {
            self.change(id, None)?;
        }
        Ok(known)
    }

    fn change(&mut self, id: &str, new: Option<Phone>) -> io::Result<()> {
        let mut saved = self.saved.clone();
        saved.phones.retain(|phone| phone.id != id);
        saved.phones.extend(new);
        let gone = self.before.iter().filter(|phone| phone.id == id);
        saved.removed.extend(gone.map(|phone| phone.key.clone()));
        self.folder.write(FILE, &serde_json::to_vec(&saved)?)?;
        self.before.retain(|phone| phone.id != id);
        self.saved = saved;
        Ok(())
    }
}
