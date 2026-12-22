// SPDX-License-Identifier: GPL-2.0-or-later
//! Puts Lumo's backup login (home/fallback) on the TV's system partition and
//! takes it off again, while the TV runs.
//!
//! The steps are ordered so that a power cut between any two of them leaves
//! a TV that starts normally. `add` writes every file of the login before the
//! startup script mentions it. `remove` changes the script first. The script
//! itself is replaced by renaming a finished copy over it, so a reader finds
//! the old or the new version and never a part. Every step reaches the card
//! before the next one starts.
//!
//! After a cut, some of Lumo's own files can remain without a line in the
//! script. Nothing uses them. `add` and `remove` both clear them first or
//! last, so running either one again completes it. An `add` that fails
//! without a cut, for example on a full partition, clears them itself.
//!
//! src/start.rs decides what the script may look like. This module only
//! touches that script, Lumo's folder and one temporary file. The caller
//! makes the partition writable: see src/bin/lumo-lab-backup.rs.
use crate::start;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, chown},
    path::{Path, PathBuf},
};

/// Everything in Lumo's folder, with its mode. Nothing else there is deleted.
pub const FILES: [(&str, u32); 4] = [
    ("lumo-fallback", 0o755),
    ("access/authorized_keys", 0o600),
    ("access/host_key", 0o600),
    ("access/host_key.pub", 0o644),
];
const MAX_SCRIPT: u64 = 65536;

pub struct Place {
    script: PathBuf,
    /// Next to the script, because a rename cannot cross partitions.
    unfinished: PathBuf,
    folder: PathBuf,
    access: PathBuf,
}

fn invalid(ok: bool) -> io::Result<()> {
    ok.then_some(()).ok_or(ErrorKind::InvalidData.into())
}

fn sync(directory: &Path) -> io::Result<()> {
    File::open(directory)?.sync_all()
}

/// A missing file or directory is the wanted result.
fn gone(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn create(path: &Path, mode: u32, data: &[u8]) -> io::Result<File> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(data)?;
    // The caller's umask must not decide this.
    file.set_permissions(fs::Permissions::from_mode(mode))?;
    Ok(file)
}

impl Place {
    /// `system` is /system, or a stand-in for it in a test.
    pub fn new(system: &Path) -> Self {
        Self {
            script: system.join("bin/clean_debug_log.sh"),
            unfinished: system.join("bin/.clean_debug_log.sh.lumo"),
            folder: system.join("lumo"),
            access: system.join("lumo/access"),
        }
    }

    fn read(&self) -> io::Result<Vec<u8>> {
        let info = fs::symlink_metadata(&self.script)?;
        invalid(info.is_file() && info.nlink() == 1 && info.len() <= MAX_SCRIPT)?;
        fs::read(&self.script)
    }

    /// Whether `add` would accept the script as it is. Changes nothing.
    pub fn can_add(&self) -> io::Result<bool> {
        Ok(start::add(&self.read()?).is_some())
    }

    /// Whether `remove` would. A script without the line is also accepted if
    /// it does not mention Lumo at all, so an interrupted change can be cleared.
    pub fn can_remove(&self) -> io::Result<bool> {
        let script = self.read()?;
        Ok(start::remove(&script).is_some() || !start::mentions(&script))
    }

    /// Copy the login from `source`, which holds `FILES` under their base
    /// names, then add the startup line.
    pub fn add(&self, source: &Path) -> io::Result<()> {
        let changed = start::add(&self.read()?).ok_or(ErrorKind::InvalidData)?;
        self.clear()?;
        let done = self.fill(source).and_then(|()| self.replace(&changed));
        // Never take the files away from a script that already starts them.
        if done.is_err() && self.read().is_ok_and(|script| !start::mentions(&script)) {
            // The first failure is the one to report.
            let _ = self.clear();
        }
        done
    }

    /// Write and check the whole login. Nothing starts it yet.
    fn fill(&self, source: &Path) -> io::Result<()> {
        fs::create_dir(&self.folder)?;
        fs::set_permissions(&self.folder, fs::Permissions::from_mode(0o755))?;
        fs::create_dir(&self.access)?;
        fs::set_permissions(&self.access, fs::Permissions::from_mode(0o700))?;
        for (name, mode) in FILES {
            let path = self.folder.join(name);
            let data = fs::read(source.join(path.file_name().ok_or(ErrorKind::InvalidInput)?))?;
            invalid(!data.is_empty())?;
            create(&path, mode, &data)?.sync_all()?;
            invalid(fs::read(&path)? == data)?;
        }
        for directory in [
            Some(&*self.access),
            Some(&*self.folder),
            self.folder.parent(),
        ] {
            sync(directory.ok_or(ErrorKind::InvalidInput)?)?;
        }
        Ok(())
    }

    /// Take the line out, let `stop` end the running server, then delete the
    /// login. The server must be gone first: the partition cannot become
    /// read-only again while a deleted file is still in use.
    pub fn remove(&self, stop: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
        let script = self.read()?;
        match start::remove(&script) {
            Some(previous) => self.replace(&previous)?,
            None => invalid(!start::mentions(&script))?,
        }
        stop()?;
        self.clear()
    }

    /// Keeps the script's owner, mode and time, so that a later removal leaves
    /// no trace of either change.
    fn replace(&self, script: &[u8]) -> io::Result<()> {
        let info = fs::symlink_metadata(&self.script)?;
        gone(fs::remove_file(&self.unfinished))?;
        let file = create(&self.unfinished, info.mode() & 0o7777, script)?;
        chown(&self.unfinished, Some(info.uid()), Some(info.gid()))?;
        file.set_modified(info.modified()?)?;
        file.sync_all()?;
        invalid(fs::read(&self.unfinished)? == script)?;
        fs::rename(&self.unfinished, &self.script)?;
        sync(self.script.parent().ok_or(ErrorKind::InvalidInput)?)?;
        invalid(self.read()? == script)
    }

    /// Delete Lumo's own files. A folder that holds anything else stays and is
    /// reported as an error.
    fn clear(&self) -> io::Result<()> {
        gone(fs::remove_file(&self.unfinished))?;
        for (name, _) in FILES {
            gone(fs::remove_file(self.folder.join(name)))?;
        }
        gone(fs::remove_dir(&self.access))?;
        gone(fs::remove_dir(&self.folder))?;
        for path in [&self.script, &self.folder] {
            sync(path.parent().ok_or(ErrorKind::InvalidInput)?)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    /// Ends without a newline, like a line the owner appended.
    const SCRIPT: &[u8] = b"#!/bin/sh\nrm /data/example/*\n\n/own/sshd -p 22 &";

    struct Tv(PathBuf);

    impl Tv {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("lumo-backup-{}-{name}", std::process::id()));
            for directory in ["system/bin", "source"] {
                fs::create_dir_all(root.join(directory)).unwrap();
            }
            let tv = Self(root);
            fs::write(tv.script(), SCRIPT).unwrap();
            fs::set_permissions(tv.script(), fs::Permissions::from_mode(0o750)).unwrap();
            let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_400_000_000);
            File::options()
                .write(true)
                .open(tv.script())
                .unwrap()
                .set_modified(then)
                .unwrap();
            for (name, _) in FILES {
                let base = Path::new(name).file_name().unwrap();
                fs::write(tv.0.join("source").join(base), name).unwrap();
            }
            tv
        }

        fn script(&self) -> PathBuf {
            self.0.join("system/bin/clean_debug_log.sh")
        }

        fn place(&self) -> Place {
            Place::new(&self.0.join("system"))
        }

        fn add(&self) -> io::Result<()> {
            self.place().add(&self.0.join("source"))
        }

        /// Path, mode, time and content of everything under system/.
        fn all(&self) -> Vec<(PathBuf, u32, Option<SystemTime>, Vec<u8>)> {
            let (mut found, mut next) = (Vec::new(), vec![self.0.join("system")]);
            while let Some(path) = next.pop() {
                let info = fs::symlink_metadata(&path).unwrap();
                if info.is_dir() {
                    next.extend(
                        fs::read_dir(&path)
                            .unwrap()
                            .map(|item| item.unwrap().path()),
                    );
                    found.push((path, info.mode(), None, Vec::new()));
                } else {
                    let data = fs::read(&path).unwrap();
                    found.push((path, info.mode(), Some(info.modified().unwrap()), data));
                }
            }
            found.sort();
            found
        }
    }

    impl Drop for Tv {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn removal_leaves_no_trace() {
        let tv = Tv::new("trace");
        let before = tv.all();
        assert!(tv.place().can_add().unwrap());
        tv.add().unwrap();
        assert_eq!(fs::read(tv.script()).unwrap(), start::add(SCRIPT).unwrap());
        for (name, mode) in FILES {
            let path = tv.0.join("system/lumo").join(name);
            assert_eq!(fs::read(&path).unwrap(), name.as_bytes());
            assert_eq!(fs::metadata(&path).unwrap().mode() & 0o7777, mode);
        }
        let access = fs::metadata(tv.0.join("system/lumo/access")).unwrap();
        assert_eq!(access.mode() & 0o7777, 0o700);
        assert!(!tv.place().can_add().unwrap() && tv.add().is_err());
        tv.place()
            .remove(|| {
                // The script no longer starts the server that is stopped here.
                assert_eq!(fs::read(tv.script())?, SCRIPT);
                fs::metadata(tv.0.join("system/lumo/lumo-fallback")).map(|_| ())
            })
            .unwrap();
        assert_eq!(tv.all(), before);
    }

    #[test]
    fn leftovers_of_an_interrupted_change_are_cleared() {
        let tv = Tv::new("leftovers");
        let before = tv.all();
        let folder = tv.0.join("system/lumo");
        for count in 0..=FILES.len() {
            for add in [true, false] {
                fs::create_dir_all(folder.join("access")).unwrap();
                fs::write(tv.0.join("system/bin/.clean_debug_log.sh.lumo"), "#!/bi").unwrap();
                for (name, _) in &FILES[..count] {
                    fs::write(folder.join(name), "part").unwrap();
                }
                if add {
                    tv.add().unwrap();
                }
                assert!(tv.place().can_remove().unwrap());
                tv.place().remove(|| Ok(())).unwrap();
                assert_eq!(tv.all(), before);
            }
        }
    }

    #[test]
    fn a_failed_change_never_leaves_a_line_without_its_files() {
        let tv = Tv::new("failure");
        let before = tv.all();
        for (name, _) in FILES {
            let base =
                tv.0.join("source")
                    .join(Path::new(name).file_name().unwrap());
            let saved = fs::read(&base).unwrap();
            fs::remove_file(&base).unwrap();
            assert!(tv.add().is_err());
            assert_eq!(tv.all(), before);
            fs::write(&base, "").unwrap();
            assert!(tv.add().is_err());
            assert_eq!(tv.all(), before);
            fs::write(&base, saved).unwrap();
        }
        tv.add().unwrap();
        // The server would not stop. Its files stay, but no longer start.
        assert!(
            tv.place()
                .remove(|| Err(ErrorKind::TimedOut.into()))
                .is_err()
        );
        assert_eq!(fs::read(tv.script()).unwrap(), SCRIPT);
        assert!(tv.0.join("system/lumo/lumo-fallback").exists());
        tv.place().remove(|| Ok(())).unwrap();
        assert!(!tv.0.join("system/lumo").exists());
    }

    #[test]
    fn unknown_scripts_and_files_are_left_alone() {
        let tv = Tv::new("unknown");
        fs::create_dir_all(tv.0.join("system/lumo")).unwrap();
        fs::write(tv.0.join("system/lumo/notes"), "mine").unwrap();
        let before = tv.all();
        assert!(tv.add().is_err());
        assert!(tv.place().remove(|| Ok(())).is_err());
        assert_eq!(tv.all(), before);
        fs::remove_dir_all(tv.0.join("system/lumo")).unwrap();

        let edited = [
            &start::add(SCRIPT).unwrap(),
            &b"\n/system/lumo/mine &\n"[..],
        ]
        .concat();
        fs::write(tv.script(), &edited).unwrap();
        assert!(!tv.place().can_remove().unwrap() && !tv.place().can_add().unwrap());
        assert!(tv.add().is_err() && tv.place().remove(|| Ok(())).is_err());
        assert_eq!(fs::read(tv.script()).unwrap(), edited);

        fs::rename(tv.script(), tv.0.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(tv.0.join("elsewhere"), tv.script()).unwrap();
        assert!(tv.place().can_add().is_err() && tv.place().can_remove().is_err());
    }
}
