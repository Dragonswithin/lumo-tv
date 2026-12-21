// SPDX-License-Identifier: GPL-2.0-or-later
//! A synthetic, app-owned layout preference for the isolated rollback test.
//! The lab owns this private directory exclusively. Stop its only writer
//! before activation or undo. No real TV preference paths are accepted.
use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const LAB: &str = "lumo-layout-lab";
const ACTIVE: &str = "preferences";
const SAVED: &str = "previous";
const NEXT: &str = "next";
const OLD: &[u8] = b"{\"port\":1}\n";
const NEW: &[u8] = b"{\"port\":1,\"layout\":2}\n";

fn check(ok: bool) -> io::Result<()> {
    ok.then_some(()).ok_or(io::ErrorKind::InvalidData.into())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    Original,
    Saved,
    Prepared,
    Active,
}

/// Only known byte sequences and owner-only, single-link files participate.
/// Another writer's changes must survive a refused rollback.
pub struct LayoutTrial {
    directory: PathBuf,
    owner: (u32, u32),
    identity: (u64, u64),
}

impl LayoutTrial {
    /// The caller supplies an isolated test parent. Never reuse an existing lab.
    pub fn create(parent: &Path) -> io::Result<Self> {
        DirBuilder::new().mode(0o700).create(parent.join(LAB))?;
        let trial = Self::directory(parent)?;
        trial.put(ACTIVE, OLD)?;
        check(trial.stage()? == Stage::Original)?;
        Ok(trial)
    }

    /// A second supervisor can resume from durable files without the app.
    pub fn reopen(parent: &Path) -> io::Result<Self> {
        let trial = Self::directory(parent)?;
        trial.stage()?;
        Ok(trial)
    }

    fn directory(parent: &Path) -> io::Result<Self> {
        let directory = parent.join(LAB);
        let meta = fs::symlink_metadata(&directory)?;
        check(meta.is_dir() && meta.mode() & 0o7777 == 0o700)?;
        Ok(Self {
            directory,
            owner: (meta.uid(), meta.gid()),
            identity: (meta.dev(), meta.ino()),
        })
    }

    fn validate(&self, meta: &Metadata) -> io::Result<()> {
        check(
            meta.is_file()
                && meta.mode() & 0o7777 == 0o600
                && meta.nlink() == 1
                && (meta.uid(), meta.gid()) == self.owner
                && meta.dev() == self.identity.0
                && meta.len() <= NEW.len() as u64,
        )
    }

    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        let path = self.directory.join(name);
        let meta = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        self.validate(&meta)?;
        let file = File::open(path)?;
        let opened = file.metadata()?;
        self.validate(&opened)?;
        check(opened.ino() == meta.ino())?;
        let mut bytes = Vec::new();
        file.take(NEW.len() as u64 + 1).read_to_end(&mut bytes)?;
        check(bytes.len() as u64 == meta.len())?;
        Ok(Some(bytes))
    }

    fn flush(&self) -> io::Result<()> {
        File::open(&self.directory)?.sync_all()
    }

    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(self.directory.join(name))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        check(self.read(name)?.as_deref() == Some(bytes))?;
        self.flush()
    }

    pub fn stage(&self) -> io::Result<Stage> {
        let dir = fs::symlink_metadata(&self.directory)?;
        check(
            dir.is_dir()
                && dir.mode() & 0o7777 == 0o700
                && (dir.dev(), dir.ino()) == self.identity
                && (dir.uid(), dir.gid()) == self.owner,
        )?;
        let active = self.read(ACTIVE)?;
        let saved = self.read(SAVED)?;
        let next = self.read(NEXT)?;
        match (active.as_deref(), saved.as_deref(), next.as_deref()) {
            (Some(OLD), None, None) => Ok(Stage::Original),
            (Some(OLD), Some(OLD), None) => Ok(Stage::Saved),
            (Some(OLD), Some(OLD), Some(NEW)) => Ok(Stage::Prepared),
            (Some(NEW), Some(OLD), None) => Ok(Stage::Active),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }

    /// Save and recheck the previous schema. The app still sees the original.
    pub fn prepare(&self) -> io::Result<()> {
        check(self.stage()? == Stage::Original)?;
        let previous = self.read(ACTIVE)?.ok_or(io::ErrorKind::NotFound)?;
        self.put(SAVED, &previous)?;
        check(self.stage()? == Stage::Saved)?;
        self.put(NEXT, NEW)?;
        check(self.stage()? == Stage::Prepared)
    }

    fn replace(&self, from: &str) -> io::Result<()> {
        fs::rename(self.directory.join(from), self.directory.join(ACTIVE))?;
        self.flush()
    }

    pub fn activate(&self) -> io::Result<()> {
        check(self.stage()? == Stage::Prepared)?;
        self.replace(NEXT)?;
        check(self.stage()? == Stage::Active)
    }

    /// Each completed step leaves a recognized state. An unrecognized file
    /// or partial write stops this lab without discarding the remaining data.
    pub fn undo(&self) -> io::Result<()> {
        for _ in 0..=2 {
            match self.stage()? {
                Stage::Original => return Ok(()),
                Stage::Saved => fs::remove_file(self.directory.join(SAVED))?,
                Stage::Prepared => fs::remove_file(self.directory.join(NEXT))?,
                Stage::Active => {
                    self.replace(SAVED)?;
                    return check(self.stage()? == Stage::Original);
                }
            }
            self.flush()?;
        }
        Err(io::ErrorKind::InvalidData.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            static ID: AtomicUsize = AtomicUsize::new(0);
            let id = ID.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("layout-{}-{id}", std::process::id()));
            DirBuilder::new().mode(0o700).create(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn resume_from_each_durable_step() {
        for expected in [
            Stage::Original,
            Stage::Saved,
            Stage::Prepared,
            Stage::Active,
        ] {
            let root = Scratch::new();
            let trial = LayoutTrial::create(&root.0).unwrap();
            let untouched = trial.directory.join("unrelated");
            fs::write(&untouched, b"keep").unwrap();
            match expected {
                Stage::Original => {}
                Stage::Saved => trial.put(SAVED, OLD).unwrap(),
                Stage::Prepared => trial.prepare().unwrap(),
                Stage::Active => {
                    trial.prepare().unwrap();
                    trial.activate().unwrap();
                }
            }
            drop(trial);
            let resumed = LayoutTrial::reopen(&root.0).unwrap();
            assert_eq!(resumed.stage().unwrap(), expected);
            resumed.undo().unwrap();
            resumed.undo().unwrap();
            assert_eq!(resumed.stage().unwrap(), Stage::Original);
            assert_eq!(fs::read(untouched).unwrap(), b"keep");
        }
    }

    #[test]
    fn interrupted_or_independent_change_is_never_overwritten() {
        for (name, change) in [(SAVED, &b"{"[..]), (ACTIVE, &b"owner edit"[..])] {
            let root = Scratch::new();
            let trial = LayoutTrial::create(&root.0).unwrap();
            trial.prepare().unwrap();
            trial.activate().unwrap();
            let path = trial.directory.join(name);
            fs::write(&path, change).unwrap();
            assert!(trial.undo().is_err());
            assert!(LayoutTrial::reopen(&root.0).is_err());
            assert_eq!(fs::read(path).unwrap(), change);
            assert!(trial.directory.join(SAVED).exists());
        }
    }

    #[test]
    fn refuses_another_install_or_redirected_preferences() {
        let root = Scratch::new();
        let trial = LayoutTrial::create(&root.0).unwrap();
        assert!(LayoutTrial::create(&root.0).is_err());
        assert!(trial.activate().is_err());
        trial.prepare().unwrap();
        assert!(trial.prepare().is_err());
        let path = trial.directory.join(NEXT);
        let other = root.0.join("unrelated");
        fs::hard_link(&path, &other).unwrap();
        assert!(trial.activate().is_err());
        fs::remove_file(&path).unwrap();
        symlink(&other, &path).unwrap();
        assert!(trial.activate().is_err());
        assert!(trial.undo().is_err());
        assert_eq!(fs::read(other).unwrap(), NEW);
        assert_eq!(fs::read(trial.directory.join(ACTIVE)).unwrap(), OLD);
    }

    #[test]
    fn owner_only_metadata_and_directory_identity_are_required() {
        let root = Scratch::new();
        let trial = LayoutTrial::create(&root.0).unwrap();
        trial.prepare().unwrap();
        let saved = trial.directory.join(SAVED);
        fs::set_permissions(&saved, fs::Permissions::from_mode(0o640)).unwrap();
        assert!(trial.activate().is_err());
        fs::set_permissions(saved, fs::Permissions::from_mode(0o600)).unwrap();
        fs::rename(&trial.directory, root.0.join("moved")).unwrap();
        let other = LayoutTrial::create(&root.0).unwrap();
        other.prepare().unwrap();
        assert!(trial.activate().is_err());
        assert_eq!(other.stage().unwrap(), Stage::Prepared);
    }
}
