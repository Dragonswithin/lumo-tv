// SPDX-License-Identifier: GPL-2.0-or-later
//! The versions of Lumo on the data partition, and how one takes the place of another.
//!
//! | Folder | What it is |
//! |---|---|
//! | `tree` | the version that the TV starts |
//! | `new` | the one that takes its place at the next start of Lumo |
//! | `former` | the one before `tree`. It comes back if `tree` fails again and again |
//! | `failed` | the one that was given up for it, until Lumo has said so |
//!
//! A folder is complete before it gets one of these names, and it never changes afterwards. A
//! name comes and goes in one step, so a power cut at any moment leaves a state that `settle`
//! can go on from.
//!
//! The running version lies over `/system`, and the kernel does not delete a folder that is in
//! use like that. So everything but `offer` happens while the TV starts, before one is.
use crate::{TREE, archive, cover};
use std::fs::{self, File, Permissions};
use std::io::{ErrorKind, Read, Result};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const NEW: &str = "new";
const FORMER: &str = "former";
const FAILED: &str = "failed";
/// In a version: its name, see `tree.sh`.
const NAME: &str = "etc/version";
/// A new version until it is complete.
const DRAFT: &str = "new.part";
/// An old version until it is deleted.
const GONE: &str = "gone.part";

/// Whether a new version waits for the next start of Lumo.
pub fn has_new(folder: &Path) -> bool {
    folder.join(NEW).is_dir()
}

/// Whether there is a version to go back to.
pub fn has_former(folder: &Path) -> bool {
    folder.join(FORMER).is_dir()
}

/// The version that the next start of Lumo has, as far as it is here.
pub fn latest(folder: &Path) -> PathBuf {
    folder.join(if has_new(folder) { NEW } else { TREE })
}

/// The name of the version that the TV starts, as far as it has one. After `go_back` this is the
/// former one.
pub fn name(folder: &Path) -> Option<String> {
    let text = fs::read_to_string(folder.join(TREE).join(NAME)).ok()?;
    let name = text.trim();
    (!name.is_empty()).then(|| name.into())
}

/// Read a new version from an archive, and have the next start of Lumo take it. The first one
/// comes the same way.
pub fn offer(folder: &Path, archive: &mut impl Read) -> Result<()> {
    let snapshot = archive::read(archive)?;
    let release = archive::Release::parse(&snapshot, archive::Layout::Reversible)?;
    stage(folder, &release, false)
}

/// A signed first installation cannot update an existing system or
/// replace an owner's pending work. An interrupted attempt can retry
/// the same complete signed tree before adding the startup line.
pub fn first(folder: &Path, release: &archive::Release<'_>) -> Result<()> {
    stage(folder, release, true)
}

fn stage(folder: &Path, release: &archive::Release<'_>, first: bool) -> Result<()> {
    let (draft, new) = (folder.join(DRAFT), folder.join(NEW));
    match fs::create_dir(folder) {
        // The login that this runs in can have any `umask`.
        Ok(()) => fs::set_permissions(folder, Permissions::from_mode(0o755))?,
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
        Err(_) => archive::check_folder(folder)?,
    }
    // Concurrent transfers must not remove a draft that is being
    // checked by the other connection.
    let dir = File::open(folder)?;
    dir.try_lock().map_err(std::io::Error::from)?;
    if first {
        let mut pending = fs::read_dir(folder)?;
        if let Some(entry) = pending.next() {
            let name = entry?.file_name();
            if pending.next().is_some() {
                return Err(std::io::Error::other("Lumo data already present"));
            }
            if name == NEW {
                release.compare(&new)?;
                cover::check(&new)?;
                return dir.sync_all();
            }
            if name != DRAFT {
                return Err(std::io::Error::other("Lumo data already present"));
            }
            release.check_draft(&draft)?;
            remove(&draft)?;
        }
    } else {
        remove(&draft)?;
    }
    let whole = release
        .unpack(&draft)
        .and_then(|()| cover::check(&draft))
        .and_then(|()| release.compare(&draft));
    if whole.is_err() {
        remove(&draft)?;
        return whole;
    }
    // SAFETY: The call takes nothing and gives nothing.
    unsafe { libc::sync() };
    if !first {
        discard(folder, NEW)?;
    }
    fs::rename(&draft, &new)?;
    keep(folder)
}

/// Put the new version into its place if there is one. The present one becomes the former one,
/// except if it has not worked lately and there is one before it.
pub fn settle(folder: &Path, present_works: bool) -> Result<()> {
    let (tree, new, former) = (folder.join(TREE), folder.join(NEW), folder.join(FORMER));
    if has_new(folder) {
        if !present_works && has_former(folder) {
            discard(folder, TREE)?;
        } else if tree.is_dir() {
            discard(folder, FORMER)?;
            fs::rename(&tree, &former)?;
        }
        fs::rename(&new, &tree)?;
    } else if has_former(folder) && !tree.is_dir() {
        fs::rename(&former, &tree)?;
    } else {
        return Ok(());
    }
    keep(folder)
}

/// Give the present version up for the former one. Call it only if there is one.
pub fn go_back(folder: &Path) -> Result<()> {
    let (tree, failed) = (folder.join(TREE), folder.join(FAILED));
    if tree.is_dir() {
        remove(&failed)?;
        fs::rename(&tree, &failed)?;
    }
    settle(folder, false)
}

/// Whether this version runs because a newer one has failed. The answer is only given once.
pub fn has_gone_back(folder: &Path) -> bool {
    let failed = folder.join(FAILED);
    failed.is_dir() && remove(&failed).is_ok()
}

/// Delete the version with this name if there is one. It loses the name first, because a power
/// cut can leave a part of the folder, and the TV must neither start that nor go back to it.
fn discard(folder: &Path, name: &str) -> Result<()> {
    let gone = folder.join(GONE);
    remove(&gone)?;
    match fs::rename(folder.join(name), &gone) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(()) => remove(&gone),
    }
}

/// Delete a folder that may be missing.
fn remove(folder: &Path) -> Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The new names are on the card when this returns.
fn keep(folder: &Path) -> Result<()> {
    File::open(folder)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Lumo's folder with some versions. Each is a folder with one file that says which one it
    /// is.
    struct Card(PathBuf);

    impl Card {
        fn new(name: &str, versions: &[(&str, &str)]) -> Self {
            let name = format!("lumo-start-versions-{name}-{}", std::process::id());
            let card = Self(std::env::temp_dir().join(name));
            fs::create_dir(&card.0).unwrap();
            for (folder, version) in versions {
                fs::create_dir(card.0.join(folder)).unwrap();
                fs::write(card.0.join(folder).join("version"), version).unwrap();
            }
            card
        }

        /// What is there: each folder with its version.
        fn has(&self) -> String {
            let version = |name| fs::read_to_string(self.0.join(name).join("version"));
            let text = |name| version(name).map(|version| format!("{name} {version}"));
            let names = [TREE, NEW, FORMER, FAILED];
            names
                .into_iter()
                .flat_map(text)
                .collect::<Vec<_>>()
                .join(", ")
        }
    }

    impl Drop for Card {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn a_new_version_takes_the_place_and_the_old_one_stays_in_reach() {
        let card = Card::new("new", &[(TREE, "2"), (NEW, "3"), (FORMER, "1")]);
        settle(&card.0, true).unwrap();
        assert_eq!(card.has(), "tree 3, former 2");
        settle(&card.0, true).unwrap();
        assert_eq!(card.has(), "tree 3, former 2");
        assert!(!has_gone_back(&card.0));
        go_back(&card.0).unwrap();
        assert_eq!(card.has(), "tree 2, failed 3");
        assert!(has_gone_back(&card.0) && !has_gone_back(&card.0));
        assert_eq!(card.has(), "tree 2");
    }

    #[test]
    fn the_first_version_needs_no_other() {
        let card = Card::new("first", &[(NEW, "1")]);
        settle(&card.0, true).unwrap();
        assert_eq!(card.has(), "tree 1");
    }

    #[test]
    fn a_version_that_does_not_work_never_takes_the_place_of_one_that_did() {
        let card = Card::new("bad", &[(TREE, "2"), (NEW, "3"), (FORMER, "1")]);
        settle(&card.0, false).unwrap();
        assert_eq!(card.has(), "tree 3, former 1");
        // If there is no other, even that one is better than none.
        let card = Card::new("only", &[(TREE, "2"), (NEW, "3")]);
        settle(&card.0, false).unwrap();
        assert_eq!(card.has(), "tree 3, former 2");
    }

    /// Every step is one change of the card, and the power can go away after each.
    #[test]
    fn a_power_cut_between_two_steps_loses_nothing() {
        let card = Card::new("cut", &[(NEW, "3"), (FORMER, "2")]);
        settle(&card.0, true).unwrap();
        assert_eq!(card.has(), "tree 3, former 2");
        let card = Card::new("cut-back", &[(FORMER, "2"), (FAILED, "3")]);
        settle(&card.0, true).unwrap();
        assert_eq!(card.has(), "tree 2, failed 3");
    }
}
