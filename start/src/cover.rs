// SPDX-License-Identifier: GPL-2.0-or-later
//! Lays Lumo's folder over `/system`, and shows a single program the original under it.
//!
//! Both are mounts. They change no file, and the next start of the TV begins without them.
//! `lay` does it for the whole TV. Lumo's programs see the original in the folder `ORIGINAL`
//! of their own system, where the firmware for the radio is, for example. It is only there and
//! not below Lumo's folder on the data partition, so whoever deletes that one cannot reach the
//! original. `lift` is for one program and all that it starts, such as the owner's login: they
//! see `/system` as if Lumo were not there, while the rest of the TV goes on with Lumo.
//!
//! Lumo's programs run as root, so `check` accepts only files that nobody else could write.
//! The data partition is open to all programs of the original.
use std::ffi::CString;
use std::fs::{self, OpenOptions};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

/// The original, in Lumo's folder. It is empty there until `lay`.
pub const ORIGINAL: &str = "original";
/// What `init` starts first and what keeps the TV on.
const FIRST: &str = "bin/run_plfapp.sh";
/// The right of the group and of everybody else to write.
const WRITABLE: u32 = 0o022;

/// Whether Lumo's folder lies over `system` for this program.
pub fn is_laid(system: &Path) -> bool {
    system.join(ORIGINAL).is_dir()
}

/// Lay `tree` over `system`. After an error the original is where it was.
pub fn lay(tree: &Path, system: &Path) -> Result<()> {
    check(tree)?;
    let folder = libc::O_PATH | libc::O_DIRECTORY;
    let original = OpenOptions::new()
        .read(true)
        .custom_flags(folder)
        .open(system)?;
    mount(Some(tree), system, libc::MS_BIND)?;
    // Its name leads to Lumo from now on. The open folder still is the original. What is mounted
    // on it does not come along, because that is Lumo's folder.
    let original = format!("/proc/self/fd/{}", original.as_raw_fd());
    let below = system.join(ORIGINAL);
    let done = mount(Some(original.as_ref()), &below, libc::MS_BIND)
        .and_then(|()| close(&below))
        .and_then(|()| close(system));
    if done.is_err() {
        let _ = unmount(system);
    }
    done
}

/// Nobody can change anything there, and no program in it gets the rights of its owner.
fn close(place: &Path) -> Result<()> {
    let limits = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV;
    mount(None, place, libc::MS_REMOUNT | libc::MS_BIND | limits)
}

/// Show the original to this process and to all that it starts from now on.
pub fn lift(system: &Path) -> Result<()> {
    if !is_laid(system) {
        return Ok(());
    }
    // SAFETY: The process gets a list of mounts of its own. Nothing else changes for it.
    if unsafe { libc::unshare(libc::CLONE_NEWNS) } < 0 {
        return Err(Error::last_os_error());
    }
    // Nothing that happens to this list may reach the one of the TV.
    mount(None, Path::new("/"), libc::MS_REC | libc::MS_PRIVATE)?;
    unmount(system)
}

/// Whether `tree` can lie over the original: it has what the TV needs first, and nobody but
/// the person who runs this could have changed it.
pub fn check(tree: &Path) -> Result<()> {
    // SAFETY: This call has no conditions.
    belongs(tree, unsafe { libc::geteuid() })
}

fn belongs(tree: &Path, owner: u32) -> Result<()> {
    let bad = |path: &Path, what| {
        let text = format!("{}: {what}", path.display());
        Err(Error::new(ErrorKind::InvalidData, text))
    };
    let first = tree.join(FIRST);
    if !fs::metadata(&first).is_ok_and(|file| file.is_file() && file.mode() & 0o100 != 0) {
        return bad(&first, "is no program");
    }
    let below = tree.join(ORIGINAL);
    if !fs::symlink_metadata(&below).is_ok_and(|folder| folder.is_dir()) {
        return bad(&below, "is no folder");
    }
    // The folder around it, too, or somebody could put another tree into this place.
    let mut waiting = Vec::from([tree.to_path_buf()]);
    if let Some(around) = tree.parent() {
        let about = fs::symlink_metadata(around)?;
        if about.uid() != owner || about.mode() & WRITABLE != 0 {
            return bad(around, "is open to others");
        }
    }
    while let Some(path) = waiting.pop() {
        let about = fs::symlink_metadata(&path)?;
        let is_link = about.file_type().is_symlink();
        if about.uid() != owner || !is_link && about.mode() & WRITABLE != 0 {
            return bad(&path, "is open to others");
        }
        if about.is_dir() {
            for file in fs::read_dir(&path)? {
                waiting.push(file?.path());
            }
        }
    }
    Ok(())
}

fn text(path: &Path) -> Result<CString> {
    Ok(CString::new(path.as_os_str().as_bytes())?)
}

/// `mount` without a kind of file system: another place for `source`, or other flags.
pub(crate) fn mount(source: Option<&Path>, place: &Path, flags: libc::c_ulong) -> Result<()> {
    let source = source.map(text).transpose()?;
    let from = source
        .as_ref()
        .map_or(std::ptr::null(), |text| text.as_ptr());
    let place_text = text(place)?;
    let nothing = std::ptr::null();
    // SAFETY: Both texts live longer than the call. Without a kind and data it reads nothing
    // else.
    let done = unsafe { libc::mount(from, place_text.as_ptr(), nothing, flags, nothing.cast()) };
    named(done, place)
}

/// Do something while the file system of `device` is at `place`, a new folder in memory.
pub fn with(
    device: &Path,
    place: &Path,
    can_write: bool,
    act: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let _ = fs::create_dir(place);
    let flags = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    let flags = flags | if can_write { 0 } else { libc::MS_RDONLY };
    let (from, at) = (text(device)?, text(place)?);
    // SAFETY: All texts live longer than the call, and ext4 needs no data.
    let done = unsafe {
        let nothing = std::ptr::null();
        libc::mount(from.as_ptr(), at.as_ptr(), c"ext4".as_ptr(), flags, nothing)
    };
    named(done, device)?;
    let done = act();
    let gone = unmount(place);
    let _ = fs::remove_dir(place);
    done.and(gone)
}

fn unmount(place: &Path) -> Result<()> {
    let text = text(place)?;
    // SAFETY: The text lives longer than the call.
    let done = unsafe { libc::umount2(text.as_ptr(), libc::MNT_DETACH) };
    named(done, place)
}

fn named(done: libc::c_int, place: &Path) -> Result<()> {
    if done == 0 {
        return Ok(());
    }
    let error = Error::last_os_error();
    let text = format!("{}: {error}", place.display());
    Err(Error::new(error.kind(), text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::Permissions;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;

    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Self {
            let name = format!("lumo-start-{name}-{}", std::process::id());
            let around = std::env::temp_dir().join(name);
            for folder in ["tree/bin", "tree/original"] {
                fs::create_dir_all(around.join(folder)).unwrap();
            }
            let tree = Self(around);
            fs::write(tree.path("bin/lumo-base"), "x").unwrap();
            tree.rights("bin/lumo-base", 0o755);
            symlink("lumo-base", tree.path(FIRST)).unwrap();
            for folder in ["..", "", "bin", "original"] {
                tree.rights(folder, 0o755);
            }
            tree
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join("tree").join(name)
        }

        fn rights(&self, name: &str, rights: u32) {
            fs::set_permissions(self.path(name), Permissions::from_mode(rights)).unwrap();
        }

        fn is_good(&self) -> bool {
            check(&self.0.join("tree")).is_ok()
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn a_tree_that_others_could_change_is_refused() {
        let tree = Tree::new("rights");
        assert!(tree.is_good());
        for name in ["..", "", "bin", "original", "bin/lumo-base"] {
            for rights in [0o775, 0o757] {
                tree.rights(name, rights);
                assert!(!tree.is_good(), "{name} {rights:o}");
            }
            tree.rights(name, 0o755);
            assert!(tree.is_good());
        }
        assert!(belongs(&tree.0.join("tree"), u32::MAX).is_err());
    }

    #[test]
    fn an_incomplete_tree_is_refused() {
        let tree = Tree::new("missing");
        tree.rights("bin/lumo-base", 0o644);
        assert!(!tree.is_good());
        tree.rights("bin/lumo-base", 0o755);
        fs::remove_dir(tree.path("original")).unwrap();
        assert!(!tree.is_good());
        // A link could lead anywhere.
        symlink("bin", tree.path("original")).unwrap();
        assert!(!tree.is_good());
        fs::remove_file(tree.path("original")).unwrap();
        fs::create_dir(tree.path("original")).unwrap();
        tree.rights("original", 0o755);
        assert!(tree.is_good());
        fs::remove_file(tree.path("bin/lumo-base")).unwrap();
        assert!(!tree.is_good());
    }
}
