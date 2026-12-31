// SPDX-License-Identifier: GPL-2.0-or-later
//! What the pages of a streaming service keep in Lumo's engine from one visit to the next, above all
//! who is signed in: cookies and what a page stores. Each app has a folder of its own for it.
//!
//! `web/runtime/launch.c` gives this one folder to the network process of the visit, which has the
//! user `USER`. No other process of the visit sees it, and no visit sees the folder of another app.
//! They are all in `HOME`, which only root may enter. An update of the engine or of the streaming
//! apps does not touch them.
//!
//! The engine's own limit would be a share of the whole storage. So `service` asks `is_full` during
//! a visit and ends it, and the next visit starts with an empty folder.
use std::fs::{self, DirBuilder, File};
use std::io::{Error, ErrorKind, Result};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown};
use std::path::{Path, PathBuf};

/// Where they all are, see `lumo_line::streaming`.
pub(super) fn home() -> PathBuf {
    Path::new(lumo_line::streaming::FOLDER).join(lumo_line::streaming::LUMO_HOME)
}

/// The network process for websites, `WEBSITE_UID` in `web/runtime/ipc.h`.
pub(super) const USER: u32 = 26204;
/// In bytes on the storage. A page may have some 5 MB for its settings, and the signs of a sign-in are
/// a few kB. Only a page that stores its pictures or lists itself comes near this.
const MOST: u64 = 64 << 20;
/// More files than this count as full too, so that a look never takes long.
const MOST_FILES: usize = 4096;

pub(super) struct Kept {
    home: PathBuf,
    id: String,
}

impl Kept {
    /// `id` has to be a valid name of an app.
    pub(super) fn new(home: PathBuf, id: &str) -> Self {
        let id = id.to_owned();
        Self { home, id }
    }

    fn folder(&self) -> PathBuf {
        self.home.join(&self.id)
    }

    /// No app can have this name.
    fn leaving(&self) -> PathBuf {
        self.home.join(format!(".gone-{}", self.id))
    }

    /// Have the folder ready for a visit, empty if it was full.
    pub(super) fn prepare(&self, user: u32) -> Result<()> {
        // SAFETY: the call only reads the number of this process's user.
        let own = unsafe { libc::geteuid() };
        folder(&self.home, own)?;
        folder(&self.folder(), user)?;
        if !self.is_full() {
            return Ok(());
        }
        let id = &self.id;
        eprintln!("Lumo Web Engine: {id} had stored too much and starts anew");
        self.forget()?;
        folder(&self.folder(), user)
    }

    /// Whether the app has stored more than it may.
    pub(super) fn is_full(&self) -> bool {
        let (mut bytes, mut files) = (0, 0);
        let mut folders = vec![self.folder()];
        while let Some(folder) = folders.pop() {
            // What goes away meanwhile needs no room.
            for file in fs::read_dir(folder).into_iter().flatten().flatten() {
                let Ok(about) = file.metadata() else { continue };
                bytes += about.blocks() * 512;
                files += 1;
                if bytes > MOST || files > MOST_FILES {
                    return true;
                }
                if about.is_dir() {
                    folders.push(file.path());
                }
            }
        }
        false
    }

    /// Remove all of it. After a power cut in between, the app has all or nothing of it. No visit
    /// may be open.
    pub(super) fn forget(&self) -> Result<()> {
        let leaving = self.leaving();
        remove(&leaving)?;
        match fs::rename(self.folder(), &leaving) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            other => other?,
        }
        File::open(&self.home)?.sync_all()?;
        remove(&leaving)?;
        File::open(&self.home)?.sync_all()
    }
}

/// This follows no link, also if one is in there.
fn remove(folder: &Path) -> Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Make the folder if there is none, for `user` alone. Anything else in its place is an error.
fn folder(path: &Path, user: u32) -> Result<()> {
    match DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => chown(path, Some(user), Some(user))?,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => (),
        Err(error) => return Err(error),
    }
    let about = path.symlink_metadata()?;
    match about.is_dir() && about.uid() == user && about.mode() & 0o7777 == 0o700 {
        true => Ok(()),
        false => Err(Error::other(format!(
            "{} is not as it was made",
            path.display()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Trial;
    use std::os::unix::fs::{PermissionsExt, symlink};

    /// The user of the test, because only root can give a folder away.
    fn user() -> u32 {
        // SAFETY: as in `prepare`.
        unsafe { libc::geteuid() }
    }

    #[test]
    fn each_app_has_a_folder_of_its_own_that_stays_until_somebody_removes_it() {
        let trial = Trial::new();
        let home = trial.dir.join("home-lumo");
        let [one, two] = ["one", "two"].map(|id| Kept::new(home.clone(), id));
        for app in [&one, &two] {
            app.prepare(user()).unwrap();
            fs::create_dir(app.folder().join("data")).unwrap();
            fs::write(app.folder().join("data/cookies"), "signed in").unwrap();
        }
        one.prepare(user()).unwrap();
        assert!(one.folder().join("data/cookies").is_file());
        // A link in there leads nowhere.
        symlink(two.folder(), one.folder().join("link")).unwrap();
        one.forget().unwrap();
        assert!(!one.folder().exists() && two.folder().join("data/cookies").is_file());
        assert_eq!(fs::read_dir(&home).unwrap().count(), 1);
        // There is nothing left to remove, and that is fine.
        one.forget().unwrap();
        one.prepare(user()).unwrap();
        assert_eq!(fs::read_dir(one.folder()).unwrap().count(), 0);
    }

    #[test]
    fn a_folder_that_somebody_else_can_read_is_not_used() {
        let trial = Trial::new();
        let app = Kept::new(trial.dir.join("home-lumo"), "one");
        app.prepare(user()).unwrap();
        fs::set_permissions(app.folder(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(app.prepare(user()).is_err());
        fs::remove_dir(app.folder()).unwrap();
        symlink("/", app.folder()).unwrap();
        assert!(app.prepare(user()).is_err());
    }

    #[test]
    fn an_app_that_stored_too_much_starts_anew() {
        let trial = Trial::new();
        let app = Kept::new(trial.dir.join("home-lumo"), "one");
        app.prepare(user()).unwrap();
        fs::write(app.folder().join("little"), [1; 9000]).unwrap();
        assert!(!app.is_full());
        fs::create_dir(app.folder().join("many")).unwrap();
        for name in 0..=MOST_FILES {
            File::create(app.folder().join(format!("many/{name}"))).unwrap();
        }
        assert!(app.is_full());
        app.prepare(user()).unwrap();
        assert!(!app.is_full() && !app.folder().join("little").exists());
    }

    #[test]
    fn the_launcher_means_the_same_folder_and_user() {
        let launcher = include_str!("../runtime/launch.c");
        assert!(launcher.contains(&format!("\"{}/%s\"", home().display())));
        let users = include_str!("../runtime/ipc.h");
        assert!(users.contains(&format!("#define WEBSITE_UID {USER}\n")));
    }
}
