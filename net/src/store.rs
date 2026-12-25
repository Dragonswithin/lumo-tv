// SPDX-License-Identifier: GPL-2.0-or-later
//! What the program remembers: the known radio networks and whether the radio is on.
//!
//! The file has one JSON object in each line. Only the owner of the program can read it.
//! It holds the key of each network and never a passphrase. A key is useful only for
//! that one network, while people use a passphrase in other places, too.
use crate::file::replace;
use crate::secret::{Master, master};
use lumo_line::json::{self, Value, hex, read_hex, read_name, show_name};
use std::fmt;
use std::io::{Error, ErrorKind, Result};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

/// How many letters a passphrase has.
pub const PASSPHRASE: RangeInclusive<usize> = 8..=63;

const FILE: &str = "network.json";
/// More networks than anybody uses.
const MOST: usize = 32;

/// A network that the TV may join.
#[derive(Clone, PartialEq, Eq)]
pub struct Known {
    pub name: Vec<u8>,
    /// `None` for an open network.
    pub key: Option<Master>,
    /// The network does not announce its name, so the TV has to ask for it.
    pub hidden: bool,
}

impl fmt::Debug for Known {
    /// Keys are never printed.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Known({})", show_name(&self.name))
    }
}

/// Can this be the passphrase of a network? The standard only allows printable ASCII.
pub fn is_passphrase(text: &str) -> bool {
    PASSPHRASE.contains(&text.len()) && text.bytes().all(|c| (32..127).contains(&c))
}

impl Known {
    /// A network with what somebody has typed. An empty passphrase stands for none.
    pub fn new(name: Vec<u8>, passphrase: &str, hidden: bool) -> Result<Self> {
        let wrong = |text| Err(Error::new(ErrorKind::InvalidInput, text));
        if name.is_empty() || name.len() > 32 {
            return wrong("a name has 1 to 32 bytes");
        }
        let key = match passphrase.len() {
            0 => None,
            _ if is_passphrase(passphrase) => Some(master(passphrase.as_bytes(), &name)),
            // Instead of a passphrase, the key itself.
            64 => match read_hex(passphrase).and_then(|key| key.try_into().ok()) {
                Some(key) => Some(key),
                None => return wrong("a key has 64 hexadecimal digits"),
            },
            _ => return wrong("a passphrase has 8 to 63 letters, digits or signs"),
        };
        Ok(Self { name, key, hidden })
    }

    fn read(fields: &[(String, Value)]) -> Option<Self> {
        let field = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, v)| v);
        let Some(Value::Text(name)) = field("name") else {
            return None;
        };
        Some(Self {
            name: read_name(name)?,
            key: match field("key") {
                Some(Value::Text(key)) => Some(read_hex(key)?.try_into().ok()?),
                _ => None,
            },
            hidden: field("hidden") == Some(&true.into()),
        })
    }

    fn write(&self) -> Value {
        Value::Object(vec![
            ("name", show_name(&self.name).into()),
            ("key", self.key.map(|key| hex(&key)).into()),
            ("hidden", self.hidden.into()),
        ])
    }
}

pub struct Store {
    path: PathBuf,
    /// The network that somebody has added last comes first.
    networks: Vec<Known>,
    radio: bool,
}

impl Store {
    /// Read the file in `folder`. Without one, nothing is known and the radio is on.
    /// Lines that make no sense are left out.
    pub fn open(folder: &Path) -> Self {
        let path = folder.join(FILE);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let lines: Vec<_> = text.lines().filter_map(json::read).collect();
        let off = [("radio".to_owned(), Value::Flag(false))];
        Self {
            path,
            networks: lines.iter().filter_map(|line| Known::read(line)).collect(),
            radio: !lines.iter().any(|line| line[..] == off),
        }
    }

    /// Whether there is a file already. It stays after the last network was forgotten.
    pub fn is_used(&self) -> bool {
        self.path.exists()
    }

    pub fn networks(&self) -> &[Known] {
        &self.networks
    }

    pub fn radio(&self) -> bool {
        self.radio
    }

    pub fn set_radio(&mut self, on: bool) -> Result<()> {
        self.radio = on;
        self.save()
    }

    /// Remember a network, before all others.
    pub fn add(&mut self, network: Known) -> Result<()> {
        self.networks.retain(|known| known.name != network.name);
        self.networks.insert(0, network);
        self.networks.truncate(MOST);
        self.save()
    }

    /// Forget a network. The answer is whether it was known.
    pub fn remove(&mut self, name: &[u8]) -> Result<bool> {
        let before = self.networks.len();
        self.networks.retain(|known| known.name != name);
        if self.networks.len() == before {
            return Ok(false);
        }
        self.save().map(|()| true)
    }

    fn save(&self) -> Result<()> {
        let mut text = format!("{}\n", Value::Object(vec![("radio", self.radio.into())]));
        for network in &self.networks {
            text += &format!("{}\n", network.write());
        }
        replace(&self.path, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::OWNER_ONLY;
    use crate::file::tests::Folder;
    use std::os::unix::fs::PermissionsExt;

    fn known(name: &[u8], passphrase: &str) -> Known {
        Known::new(name.to_vec(), passphrase, false).unwrap()
    }

    #[test]
    fn networks_are_still_there_after_a_restart() {
        let folder = Folder::new("store");
        let mut store = Store::open(&folder.0);
        assert!(store.networks().is_empty() && store.radio());
        store.add(known(b"Home", "a phrase for the lab")).unwrap();
        store.add(known(b"\xffodd\n", "")).unwrap();
        store.add(known(b"Home", "another phrase")).unwrap();
        store.set_radio(false).unwrap();

        let mut store = Store::open(&folder.0);
        let list = [known(b"Home", "another phrase"), known(b"\xffodd\n", "")];
        assert!(store.networks() == list && !store.radio());
        assert!(store.remove(b"Home").unwrap());
        assert!(!store.remove(b"Home").unwrap());
        assert_eq!(Store::open(&folder.0).networks(), &list[1..]);
    }

    #[test]
    fn only_the_owner_can_read_the_file_and_no_passphrase_is_in_it() {
        let folder = Folder::new("rights");
        let mut store = Store::open(&folder.0);
        store.add(known(b"Home", "a phrase for the lab")).unwrap();
        let path = folder.0.join(FILE);
        let rights = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(rights & 0o777, OWNER_ONLY);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("Home") && !text.contains("phrase"));
    }

    #[test]
    fn damaged_lines_are_left_out() {
        let folder = Folder::new("damaged");
        std::fs::create_dir_all(&folder.0).unwrap();
        let text = "{\"name\":\"A\",\"key\":\"12\"}\nx\n{\"name\":\"B\"}\n{\"radio\":true}\n{\"na";
        std::fs::write(folder.0.join(FILE), text).unwrap();
        let store = Store::open(&folder.0);
        assert_eq!(store.networks(), [known(b"B", "")]);
        assert!(store.radio());
    }

    #[test]
    fn what_somebody_types_is_checked() {
        let new = |name: &[u8], phrase: &str| Known::new(name.to_vec(), phrase, false);
        assert!(new(b"", "12345678").is_err());
        assert!(new(&[65; 33], "12345678").is_err());
        assert!(new(b"Home", "1234567").is_err());
        assert!(new(b"Home", "with an ümlaut").is_err());
        assert!(new(b"Home", &"g".repeat(64)).is_err());
        assert_eq!(new(b"Home", &"0a".repeat(32)).unwrap().key, Some([10; 32]));
        assert_eq!(new(b"Home", "").unwrap().key, None);
        let error = new(b"Home", "short").unwrap_err().to_string();
        assert!(!error.contains("short"));
    }
}
