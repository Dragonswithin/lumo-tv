// SPDX-License-Identifier: GPL-2.0-or-later
//! The public keys that can use Lumo's own login: the lines of its `authorized_keys`.
//!
//! What comes from a computer goes through `sort_out`, which takes all of it or nothing. The
//! file on the TV goes through `list`, which leaves out what is damaged, as the server does.
use std::io::{Error, ErrorKind, Result};

/// The kinds of keys that the server knows, and what the menu calls them.
const KINDS: [(&str, &str); 5] = [
    ("ssh-ed25519", "Ed25519"),
    ("ssh-rsa", "RSA"),
    ("ecdsa-sha2-nistp256", "ECDSA"),
    ("ecdsa-sha2-nistp384", "ECDSA"),
    ("ecdsa-sha2-nistp521", "ECDSA"),
];
/// Enough letters from the end of a key that no two keys have the same ones.
const ID: usize = 24;
/// Enough for a person who compares it with the file on a computer.
const END: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    kind: usize,
    code: String,
    /// What the computer has written behind the key, mostly its user and its name.
    remark: String,
}

impl Key {
    /// Options before a key could run a program, so a line with any is no key here.
    fn read(line: &str) -> Option<Self> {
        let (kind, rest) = line.trim().split_once(char::is_whitespace)?;
        let rest = rest.trim_start();
        let (code, remark) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let is_code = |c: char| c.is_ascii_alphanumeric() || "+/=".contains(c);
        let is_key = code.starts_with("AAAA") && code.chars().all(is_code);
        is_key.then_some(Self {
            kind: KINDS.iter().position(|(name, _)| *name == kind)?,
            code: code.into(),
            remark: remark.trim().into(),
        })
    }

    fn last(&self, count: usize) -> &str {
        &self.code[self.code.len().saturating_sub(count)..]
    }

    pub fn id(&self) -> &str {
        self.last(ID)
    }

    pub fn end(&self) -> &str {
        self.last(END)
    }

    pub fn kind(&self) -> &'static str {
        KINDS[self.kind].1
    }

    pub fn name(&self) -> &str {
        match self.remark.as_str() {
            "" => "Key Without a Name",
            remark => remark,
        }
    }

    fn line(&self) -> String {
        let line = format!("{} {} {}", KINDS[self.kind].0, self.code, self.remark);
        line.trim_end().to_owned() + "\n"
    }
}

/// All keys in a file of the TV.
pub fn list(text: &str) -> Vec<Key> {
    text.lines().filter_map(Key::read).collect()
}

/// The keys that a computer has sent. The server skips a line that it does not know, and then
/// nobody would notice before they need it. So one bad line is an error.
pub fn sort_out(text: &str) -> Result<Vec<Key>> {
    let lines = text.lines().map(str::trim);
    let lines = lines.filter(|line| !line.is_empty() && !line.starts_with('#'));
    let keys: Option<Vec<_>> = lines.map(Key::read).collect();
    let why = match keys {
        Some(keys) if !keys.is_empty() => return Ok(keys),
        Some(_) => "There is no key",
        None => "One line is not a public key that the login knows",
    };
    Err(Error::new(ErrorKind::InvalidData, why))
}

/// The keys of both. A key that is there already gets its new name.
pub fn join(mut keys: Vec<Key>, new: Vec<Key>) -> Vec<Key> {
    for key in new {
        match keys.iter_mut().find(|known| known.code == key.code) {
            Some(known) => *known = key,
            None => keys.push(key),
        }
    }
    keys
}

pub fn text(keys: &[Key]) -> String {
    keys.iter().map(Key::line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB owner@desk";

    #[test]
    fn keys_come_through_without_the_rest() {
        let sent = format!("# mine\n\n  {KEY}  \r\nssh-rsa AAAAB3+/=\n");
        let keys = sort_out(&sent).unwrap();
        assert_eq!(text(&keys), format!("{KEY}\nssh-rsa AAAAB3+/=\n"));
        assert_eq!(list(&text(&keys)), keys);
        let words = |key: &Key| [key.name(), key.kind(), key.end()].map(ToOwned::to_owned);
        assert_eq!(words(&keys[0]), ["owner@desk", "Ed25519", "E5AAAAIB"]);
        assert_eq!(words(&keys[1]), ["Key Without a Name", "RSA", "AAAB3+/="]);
    }

    #[test]
    fn a_line_that_is_no_key_stops_everything() {
        assert!(sort_out("\n# only a remark\n").is_err());
        for bad in [
            "ssh-ed25519",
            "ssh-ed25519 ",
            "ssh-dss AAAAB3",
            "ssh-ed25519 secret",
            "command=\"reboot\" ssh-ed25519 AAAAC3",
            "-----BEGIN OPENSSH PRIVATE KEY-----",
        ] {
            assert!(sort_out(bad).is_err(), "{bad}");
            assert!(sort_out(&format!("{KEY}\n{bad}")).is_err(), "{bad}");
            // The good keys of a damaged file still count.
            assert_eq!(list(&format!("{bad}\n{KEY}")).len(), 1, "{bad}");
        }
    }

    #[test]
    fn a_key_is_there_only_once() {
        let known = list(&format!("{KEY}\nssh-rsa AAAAB3 other\n"));
        let new = list("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB owner@laptop\nssh-rsa AAAAB4\n");
        let names: Vec<_> = join(known, new)
            .iter()
            .map(|key| key.name().to_owned())
            .collect();
        assert_eq!(names, ["owner@laptop", "other", "Key Without a Name"]);
    }
}
