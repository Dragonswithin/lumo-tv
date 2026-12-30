// SPDX-License-Identifier: GPL-2.0-or-later
//! Library choices are independent of the pairing list and assistant access.
//! A missing, truncated or unrecognised file grants nothing. Old releases
//! can still change their own records without accidentally granting access.
use super::{
    Folder, MOST, Phone, Phones, Result, Rights, SHA256, Storage, Value, digest, hex, read,
};
use std::collections::BTreeMap;

const FILE: &str = "library.json";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Access {
    #[default]
    Off,
    Once,
    Twice,
    Allowed,
}

impl Phone {
    /// A row in the private TV menu follows a particular pairing. Reusing
    /// the same name or device ID after pairing again doesn't inherit it.
    pub(crate) fn alias(&self) -> String {
        hex(&digest(&SHA256, &self.sum).as_ref()[..16])
    }

    pub(crate) fn display_name(&self) -> String {
        let name: String = self
            .name
            .chars()
            .filter(|c| {
                !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
            .take(32)
            .collect();
        if name.trim().is_empty() {
            "Controller".into()
        } else {
            name
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Permissions(BTreeMap<String, Access>);

impl Permissions {
    pub(super) fn open(folder: &Folder) -> Self {
        folder
            .read(FILE)
            .ok()
            .flatten()
            .and_then(|s| Self::parse(&s))
            .unwrap_or_default()
    }

    fn parse(text: &str) -> Option<Self> {
        serde_json::from_str::<serde_json::Value>(text).ok()?;
        let mut out = BTreeMap::new();
        for (alias, value) in read(text)? {
            if alias.len() != 32
                || !alias
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                return None;
            }
            let Value::Text(word) = value else {
                return None;
            };
            let flag = match word.as_str() {
                "allowed" => Access::Allowed,
                "once" => Access::Once,
                "twice" => Access::Twice,
                _ => return None,
            };
            if out.insert(alias, flag).is_some() || out.len() > MOST {
                return None;
            }
        }
        Some(Self(out))
    }

    fn save(&self, folder: &Folder) -> Result<()> {
        let pairs: BTreeMap<_, _> = self
            .0
            .iter()
            .filter_map(|(a, p)| {
                Some((
                    a,
                    match p {
                        Access::Off => return None,
                        Access::Allowed => "allowed",
                        Access::Once => "once",
                        Access::Twice => "twice",
                    },
                ))
            })
            .collect();
        folder.write(FILE, &serde_json::to_string(&pairs)?)
    }

    pub(super) fn forget_absent(&mut self, list: &[Phone]) {
        self.0.retain(|a, _| {
            list.iter()
                .any(|p| p.rights == Rights::Control && p.alias() == *a)
        });
    }
}

impl Phones {
    pub(crate) fn library_access(&self, alias: &str) -> Access {
        if !matches!(self.storage, Storage::Ready) {
            return Access::Off;
        }
        self.library.0.get(alias).copied().unwrap_or_default()
    }

    /// Only the private page socket takes these decisions. None is a
    /// deliberate Not Now, never a timeout or an interrupted question.
    pub(crate) fn set_library(&mut self, alias: &str, choice: Option<bool>) -> Result<bool> {
        if !matches!(self.storage, Storage::Ready)
            || !self
                .list
                .iter()
                .any(|p| p.rights == Rights::Control && p.alias() == alias)
        {
            return Ok(false);
        }
        let access = match (choice, self.library_access(alias)) {
            (Some(true), _) => Access::Allowed,
            (Some(false), _) => Access::Off,
            (None, Access::Off) => Access::Once,
            (None, Access::Once) => Access::Twice,
            (None, _) => return Ok(false),
        };
        let mut pending = self.library.clone();
        pending.forget_absent(&self.list);
        pending.0.insert(alias.into(), access);
        pending.save(&self.folder)?;
        self.library = pending;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phones::tests::phones;
    use crate::store::tests::Scratch;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn settings_follow_only_one_pairing_and_never_change_the_records() {
        let s = Scratch::new("library-permission");
        let mut p = phones(&s);
        let key = p.add("phone", "One").unwrap();
        let assistant = p.add_assistant("mcp", "Two").unwrap();
        let prior = s.folder().read("phones.json").unwrap();
        let id = p.find(&key).unwrap().alias();
        let other = p.find(&assistant).unwrap().alias();
        assert!(!p.set_library(&other, Some(true)).unwrap());
        assert_eq!(p.library_access(&id), Access::Off);
        for expected in [Access::Once, Access::Twice] {
            assert!(p.set_library(&id, None).unwrap());
            p = phones(&s);
            assert_eq!(p.library_access(&id), expected);
        }
        assert!(!p.set_library(&id, None).unwrap());
        assert!(p.set_library(&id, Some(true)).unwrap());
        assert_eq!(phones(&s).library_access(&id), Access::Allowed);
        assert_eq!(s.folder().read("phones.json").unwrap(), prior);
        assert_eq!(
            s.path().join(FILE).metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(p.set_library(&id, Some(false)).unwrap());
        assert_eq!(phones(&s).library_access(&id), Access::Off);
        p.set_library(&id, Some(true)).unwrap();
        let new_key = p.add("phone", "One").unwrap();
        let new_id = p.find(&new_key).unwrap().alias();
        assert_ne!(id, new_id);
        assert!(p.find(&key).is_none());
        assert_eq!(phones(&s).library_access(&new_id), Access::Off);
        assert!(!p.set_library(&id, Some(true)).unwrap());
    }

    #[test]
    fn damage_closes_the_library_and_preserves_every_pairing() {
        let s = Scratch::new("library-closed");
        let mut p = phones(&s);
        let key = p.add("client", "test").unwrap();
        let alias = p.find(&key).unwrap().alias();
        let pair = format!("\"{alias}\":\"allowed\"");
        for text in [
            "{".to_owned(),
            format!("{{{pair},\"bad\":42}}"),
            format!("{{{pair},{pair}}}"),
            format!("{{{pair}"),
            format!("{{\"{alias}\":true}}"),
        ] {
            s.folder().write(FILE, &text).unwrap();
            let p = phones(&s);
            assert!(p.find(&key).is_some());
            assert_eq!(p.library_access(&alias), Access::Off);
        }
    }
}
