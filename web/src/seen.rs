// SPDX-License-Identifier: GPL-2.0-or-later
//! Remembers which installed files have passed the complete check since the
//! TV started. Opening an app again then does not hash 160 MB again.
//!
//! [`Seen::once`] runs the check that its caller passes, unless a mark from
//! this boot describes exactly the same files. A mark is one SHA-256 over the
//! boot, the approved receipt and, for every entry of the tree, its path,
//! device, inode, size, mode, owner, links, `mtime` and `ctime`. Programs
//! cannot choose a file's `ctime`, so a replaced or rewritten file always gets
//! the complete check again. Marks are kept in memory, in a folder that only
//! the owner can enter, and end with the boot.
//!
//! A missing, damaged or foreign mark is never an error. It means that the
//! check runs. Only [`crate::store::Store::open`] and `ready`, which comes
//! before it, use marks. `verify`, installs and updates read every byte each
//! time.
//!
//! Two checks of the same tree take turns, so that an app that opens while
//! `ready` still reads waits for its mark and does not read everything too.
use crate::package::hex;
use ring::digest::{Context, SHA256};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{ErrorKind, Read, Result, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// The TV's memory file system. Nothing here survives a restart.
pub(crate) const PLACE: &str = "/tmp/lumo-web";
const BOOT: &str = "/proc/sys/kernel/random/boot_id";
/// File times on Linux 3.10 advance in steps of up to 10 ms. A second write
/// within one step would look like the first, so files have to be this many
/// seconds old before a mark may describe them.
const SETTLED: i64 = 2;

pub(crate) struct Seen<'a> {
    folder: &'a Path,
    /// Seconds since 1970, taken before any file is looked at.
    now: i64,
}

impl<'a> Seen<'a> {
    pub(crate) fn new(folder: &'a Path) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |t| t.as_secs() as i64);
        Self { folder, now }
    }

    /// Check `tree` completely, or accept the mark `name` for it. A tree that
    /// an install or update changes meanwhile gets no mark, because its two
    /// descriptions differ. A caller that uses the tree afterwards has to hold
    /// the lock that keeps them away.
    pub(crate) fn once(
        &self,
        name: &str,
        tree: &Path,
        receipt: &[u8],
        check: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let before = self.describe(tree, receipt);
        let is_known = || {
            let mark = before.as_ref().map(|(mark, _)| mark);
            mark.is_some() && self.read(name).as_ref() == mark
        };
        if is_known() {
            return Ok(());
        }
        let _turn = self.turn(name);
        if is_known() {
            return Ok(());
        }
        check()?;
        // Mark only what was the same before and after its bytes were read.
        if let Some((mark, newest)) = before
            && self.now - newest >= SETTLED
            && self
                .describe(tree, receipt)
                .is_some_and(|(again, _)| again == mark)
        {
            let _ = self.write(name, &mark);
        }
        Ok(())
    }

    /// Wait for another check of the same name. The turn ends with the file, also when its
    /// process is killed. Without a place for it the caller checks at once.
    fn turn(&self, name: &str) -> Option<File> {
        self.make_folder().ok()?;
        let turn = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.folder.join(format!("{name}.turn")))
            .ok()?;
        turn.lock().ok()?;
        Some(turn)
    }

    /// The mark for the present state of `tree`, and its latest change.
    fn describe(&self, tree: &Path, receipt: &[u8]) -> Option<(String, i64)> {
        let mut all = Context::new(&SHA256);
        all.update(&fs::read(BOOT).ok()?);
        all.update(&(receipt.len() as u64).to_le_bytes());
        all.update(receipt);
        let mut newest = i64::MIN;
        add(tree, tree, &mut all, &mut newest).ok()?;
        Some((hex(all.finish()), newest))
    }

    fn private(&self) -> bool {
        // SAFETY: this only reads the calling identity.
        let owner = unsafe { libc::geteuid() };
        self.folder
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && m.uid() == owner && m.mode() & 0o077 == 0)
    }

    fn read(&self, name: &str) -> Option<String> {
        if !self.private() {
            return None;
        }
        let mut text = String::new();
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.folder.join(name))
            .ok()?
            .take(65)
            .read_to_string(&mut text)
            .ok()?;
        Some(text)
    }

    fn make_folder(&self) -> Result<()> {
        if self.folder.symlink_metadata().is_err() {
            DirBuilder::new().mode(0o700).create(self.folder)?;
        }
        match self.private() {
            true => Ok(()),
            false => Err(ErrorKind::PermissionDenied.into()),
        }
    }

    fn write(&self, name: &str, mark: &str) -> Result<()> {
        self.make_folder()?;
        let draft = self.folder.join(".new");
        let _ = fs::remove_file(&draft);
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&draft)?
            .write_all(mark.as_bytes())?;
        fs::rename(draft, self.folder.join(name))
    }
}

/// Add one entry and everything below it, in a fixed order.
fn add(root: &Path, path: &Path, all: &mut Context, newest: &mut i64) -> Result<()> {
    let m = path.symlink_metadata()?;
    let name = path.strip_prefix(root).unwrap_or(path);
    let name = name.as_os_str().as_encoded_bytes();
    all.update(&(name.len() as u64).to_le_bytes());
    all.update(name);
    for value in [
        m.dev() as i64,
        m.ino() as i64,
        m.size() as i64,
        i64::from(m.mode()),
        i64::from(m.uid()),
        i64::from(m.gid()),
        m.nlink() as i64,
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    ] {
        all.update(&value.to_le_bytes());
    }
    *newest = (*newest).max(m.ctime());
    if m.is_dir() {
        let mut names = fs::read_dir(path)?
            .map(|e| e.map(|e| e.file_name()))
            .collect::<Result<Vec<_>>>()?;
        names.sort_unstable();
        for name in names {
            add(root, &path.join(name), all, newest)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;

    struct Place(PathBuf);
    impl Place {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("lumo-seen-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("tree/lib")).unwrap();
            fs::write(dir.join("tree/launch"), b"first").unwrap();
            fs::write(dir.join("tree/lib/engine"), b"second").unwrap();
            Self(dir)
        }
        fn tree(&self) -> PathBuf {
            self.0.join("tree")
        }
        /// Look `later` seconds after the files were made. True if the
        /// complete check ran.
        fn runs(&self, later: i64, receipt: &[u8]) -> bool {
            let folder = self.0.join("marks");
            let mut seen = Seen::new(&folder);
            seen.now += later;
            let ran = Cell::new(false);
            seen.once("engine", &self.tree(), receipt, || {
                ran.set(true);
                Ok(())
            })
            .unwrap();
            ran.get()
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_same_files_are_read_once() {
        let place = Place::new("same");
        assert!(place.runs(10, b"receipt"));
        assert!(!place.runs(10, b"receipt"));
        assert!(!place.runs(9999, b"receipt"));
        assert!(place.runs(10, b"another receipt"));
    }

    #[test]
    fn every_change_needs_the_complete_check() {
        let place = Place::new("change");
        let file = place.tree().join("lib/engine");
        let changes: [&dyn Fn(); 6] = [
            // The same length and the old time of the last write.
            &|| {
                let old = file.metadata().unwrap().modified().unwrap();
                fs::write(&file, b"SECOND").unwrap();
                let open = OpenOptions::new().write(true).open(&file).unwrap();
                open.set_modified(old).unwrap();
            },
            &|| {
                fs::write(place.0.join("new"), b"SECOND").unwrap();
                fs::rename(place.0.join("new"), &file).unwrap();
            },
            &|| fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap(),
            &|| fs::write(place.tree().join("lib/extra"), b"").unwrap(),
            &|| fs::remove_file(place.tree().join("lib/extra")).unwrap(),
            &|| fs::hard_link(&file, place.0.join("link")).unwrap(),
        ];
        assert!(place.runs(10, b""));
        for change in changes {
            assert!(!place.runs(10, b""));
            // File times advance in steps. A real change is at least
            // SETTLED seconds after the files that a mark describes.
            std::thread::sleep(std::time::Duration::from_millis(20));
            change();
            assert!(place.runs(10, b""));
        }
    }

    #[test]
    fn new_files_and_failed_checks_leave_no_mark() {
        let place = Place::new("new");
        assert!(place.runs(0, b""));
        assert!(place.runs(0, b""));
        assert!(place.runs(-9999, b""));
        let folder = place.0.join("marks");
        let mut seen = Seen::new(&folder);
        seen.now += 10;
        let fail = || Err(std::io::Error::other("changed"));
        assert!(seen.once("engine", &place.tree(), b"", fail).is_err());
        assert!(!folder.join("engine").exists());
        // A file that changes while it is being read is not marked either.
        let change = || fs::write(place.tree().join("launch"), b"FIRST!");
        seen.once("engine", &place.tree(), b"", change).unwrap();
        assert!(!folder.join("engine").exists());
        assert!(place.runs(10, b""));
        assert!(!place.runs(10, b""));
    }

    #[test]
    fn a_second_check_waits_and_takes_over_the_mark_of_the_first() {
        let place = Place::new("turn");
        let folder = place.0.join("marks");
        let (begins, begun) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(|| {
                let mut seen = Seen::new(&folder);
                seen.now += 10;
                let slow = || {
                    begins.send(()).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    Ok(())
                };
                seen.once("engine", &place.tree(), b"", slow).unwrap();
            });
            begun.recv().unwrap();
            assert!(!place.runs(10, b""), "both read everything");
        });
    }

    #[test]
    fn only_a_private_folder_can_hold_marks() {
        let place = Place::new("private");
        let folder = place.0.join("marks");
        assert!(place.runs(10, b""));
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(place.runs(10, b""));
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(!place.runs(10, b""));
        fs::write(folder.join("engine"), b"damaged").unwrap();
        assert!(place.runs(10, b""));
        let mark = fs::read(folder.join("engine")).unwrap();
        fs::write(place.0.join("elsewhere"), mark).unwrap();
        fs::remove_file(folder.join("engine")).unwrap();
        symlink(place.0.join("elsewhere"), folder.join("engine")).unwrap();
        assert!(place.runs(10, b""));
        assert!(
            !folder
                .join("engine")
                .symlink_metadata()
                .unwrap()
                .is_symlink()
        );
        fs::remove_dir_all(&folder).unwrap();
        fs::create_dir(place.0.join("other")).unwrap();
        fs::set_permissions(place.0.join("other"), fs::Permissions::from_mode(0o700)).unwrap();
        symlink(place.0.join("other"), &folder).unwrap();
        assert!(place.runs(10, b"") && place.runs(10, b""));
    }
}
