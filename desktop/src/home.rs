// SPDX-License-Identifier: GPL-2.0-or-later
//! Home, the one file with everything a person keeps: `home.ext4` in the `store` folder.
//!
//! A new one takes its whole 512 MB at once, so the desktop can never fill `/data` later.
//! The empty file system comes from `home/empty.bin`, made by `home/make.py`, since the TV
//! has no program that creates one. It is written to a draft, synced and renamed last. A
//! draft that a power cut left is removed at the next opening. An existing Home is only
//! checked. Whatever is wrong with it, nothing here replaces or deletes it. `repair` works
//! on it after a question on the TV.
use crate::store::own;
use crate::trouble::Trouble;
use lumo_line::desktop::{HOME as NAME, HOME_DRAFT as DRAFT};
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

/// Room for documents and a browser profile. More would leave too little for an update of
/// the TV, which holds two releases for a while.
pub const SIZE: u64 = 512 << 20;
/// What stays free on `/data` for Lumo itself after Home is made.
pub const RESERVE: u64 = 256 << 20;
const EMPTY: &[u8] = include_bytes!("../home/empty.bin");

/// The moments between which the power can go. Only tests look at them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
    Created,
    Allocated,
    Written,
    Synced,
    Renamed,
}

/// Home, open for reading and writing, made first if there is none.
pub fn open(folder: &Path) -> std::result::Result<File, Trouble> {
    prepare(folder, free(folder)?, SIZE, &mut |_| {})
}

fn prepare(
    folder: &Path,
    free: u64,
    size: u64,
    step: &mut dyn FnMut(Step),
) -> std::result::Result<File, Trouble> {
    let draft = folder.join(DRAFT);
    match fs::remove_file(&draft) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    match existing(&folder.join(NAME)) {
        Err(Trouble::Other(e)) if e.kind() == ErrorKind::NotFound => {}
        found => return found,
    }
    if free < size + RESERVE {
        return Err(Trouble::NoSpace);
    }
    let made = make(folder, &draft, size, step);
    if made.is_err() {
        let _ = fs::remove_file(&draft);
    }
    Ok(made?)
}

fn make(folder: &Path, draft: &Path, size: u64, step: &mut dyn FnMut(Step)) -> Result<File> {
    let file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(draft)?;
    step(Step::Created);
    let length = i64::try_from(size).map_err(|_| ErrorKind::InvalidInput)?;
    // Real blocks, which read as zeros. A sparse file could run out of space much later,
    // in the middle of somebody's document.
    // SAFETY: a new regular file that only this process has.
    if unsafe { libc::fallocate64(file.as_raw_fd(), 0, 0, length) } != 0 {
        return Err(Error::last_os_error());
    }
    step(Step::Allocated);
    for (at, part) in parts(EMPTY) {
        file.write_all_at(part, at)?;
    }
    step(Step::Written);
    file.sync_all()?;
    step(Step::Synced);
    fs::rename(draft, folder.join(NAME))?;
    step(Step::Renamed);
    File::open(folder)?.sync_all()?;
    Ok(file)
}

/// The parts that aren't zero. The file is part of this program, so a mistake in it is a
/// mistake of the build and its test.
fn parts(mut packed: &'static [u8]) -> impl Iterator<Item = (u64, &'static [u8])> {
    let mut take = move |n: usize| {
        let (now, later) = packed.split_at(n);
        packed = later;
        (now, later.is_empty())
    };
    assert_eq!(take(8).0, b"LUMOHOM1");
    let mut done = false;
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        let mut number = || u32::from_le_bytes(take(4).0.try_into().unwrap());
        let (at, length) = (number(), number());
        let (part, last) = take(length as usize);
        done = last;
        Some((u64::from(at), part))
    })
}

/// The file of a Home with errors inside. What isn't Home's file at all is refused.
pub(crate) fn damaged(folder: &Path) -> std::result::Result<File, Trouble> {
    whole(&folder.join(NAME))
}

fn existing(path: &Path) -> std::result::Result<File, Trouble> {
    let file = whole(path)?;
    // The superblock is at 1024. Its magic number is at 56 there and its state at 58. The
    // kernel sets bit 1 of the state when it finds an error. A power cut alone doesn't, the
    // journal takes care of that at the next mount.
    let mut head = [0; 4];
    file.read_exact_at(&mut head, 1024 + 56)?;
    if head[..2] != [0x53, 0xef] || head[2] & 2 != 0 {
        return Err(Trouble::HomeDamaged);
    }
    Ok(file)
}

fn whole(path: &Path) -> std::result::Result<File, Trouble> {
    let file = File::options()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|e| match e.raw_os_error() {
            Some(libc::ELOOP | libc::EISDIR) => Trouble::HomeDamaged,
            _ => e.into(),
        })?;
    let m = file.metadata()?;
    if !m.is_file() || !own(&m) || m.nlink() != 1 || m.len() != SIZE {
        return Err(Trouble::HomeDamaged);
    }
    Ok(file)
}

pub(crate) fn free(folder: &Path) -> Result<u64> {
    let path = CString::new(folder.as_os_str().as_bytes())?;
    // SAFETY: statvfs fills the zeroed structure for a live C string.
    unsafe {
        let mut found: libc::statvfs64 = std::mem::zeroed();
        if libc::statvfs64(path.as_ptr(), &mut found) != 0 {
            return Err(Error::last_os_error());
        }
        #[allow(clippy::unnecessary_cast)] // They have other sizes on the TV.
        Ok(found.f_bavail as u64 * found.f_frsize as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::Folder;
    use std::os::unix::fs::PermissionsExt;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::process::Command;

    const PLENTY: u64 = SIZE + RESERVE;

    fn made(folder: &Folder) -> File {
        prepare(&folder.0, PLENTY, SIZE, &mut |_| {}).unwrap()
    }

    #[test]
    fn a_new_home_is_a_sound_file_system_with_real_blocks() {
        let folder = Folder::new("home");
        let file = made(&folder);
        let m = file.metadata().unwrap();
        assert_eq!((m.len(), m.mode() & 0o777), (SIZE, 0o600));
        assert!(m.blocks() * 512 >= SIZE);
        let check = Command::new("e2fsck")
            .args(["-f", "-n"])
            .arg(folder.0.join(NAME))
            .output()
            .unwrap();
        assert!(check.status.success(), "{check:?}");
        // Opening it again keeps what is in it.
        file.write_all_at(b"a letter", 300 << 20).unwrap();
        let mut letter = [0; 8];
        let again = prepare(&folder.0, 0, SIZE, &mut |_| {}).unwrap();
        again.read_exact_at(&mut letter, 300 << 20).unwrap();
        assert_eq!(&letter, b"a letter");
    }

    #[test]
    fn a_power_cut_leaves_no_home_or_a_whole_one() {
        for cut in [
            Step::Created,
            Step::Allocated,
            Step::Written,
            Step::Synced,
            Step::Renamed,
        ] {
            let folder = Folder::new("cut");
            // A panic skips the clean-up of an ordinary error, as a power cut does.
            let mut stop = |step| assert_ne!(step, cut, "the power is gone");
            let result = catch_unwind(AssertUnwindSafe(|| {
                prepare(&folder.0, PLENTY, SIZE, &mut stop)
            }));
            assert!(result.is_err());
            let (home, draft) = (folder.0.join(NAME), folder.0.join(DRAFT));
            assert_eq!(home.exists(), cut == Step::Renamed, "{cut:?}");
            assert_eq!(draft.exists(), cut != Step::Renamed, "{cut:?}");
            made(&folder);
            assert!(existing(&home).is_ok() && !draft.exists());
        }
    }

    #[test]
    fn a_full_disk_changes_nothing() {
        let folder = Folder::new("full");
        for (free, size) in [(PLENTY - 1, SIZE), (u64::MAX, 1 << 60)] {
            // The second passes the check but the disk can't hold it.
            let found = prepare(&folder.0, free, size, &mut |_| {});
            assert!(found.is_err());
            assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
        }
        let short = prepare(&folder.0, PLENTY - 1, SIZE, &mut |_| {});
        assert!(matches!(short, Err(Trouble::NoSpace)));
        // With a Home already there no free space is needed.
        made(&folder);
        assert!(prepare(&folder.0, 0, SIZE, &mut |_| {}).is_ok());
    }

    #[test]
    fn a_doubtful_home_is_refused_and_kept() {
        let folder = Folder::new("doubt");
        let home = folder.0.join(NAME);
        let refused = |what| {
            let found = prepare(&folder.0, PLENTY, SIZE, &mut |_| {});
            assert!(matches!(found, Err(Trouble::HomeDamaged)), "{what}");
            assert!(home.symlink_metadata().is_ok(), "{what}");
        };
        let repairs = || damaged(&folder.0).is_ok();
        let file = made(&folder);
        file.write_all_at(&[3], 1024 + 58).unwrap();
        refused("errors that the kernel noted");
        file.write_all_at(&[0], 1024 + 58).unwrap();
        assert!(existing(&home).is_ok(), "a power cut while it was mounted");
        file.write_all_at(&[0], 1024 + 56).unwrap();
        refused("no file system");
        assert!(repairs(), "it may still have a second superblock");
        file.write_all_at(&[0x53], 1024 + 56).unwrap();
        fs::set_permissions(&home, fs::Permissions::from_mode(0o622)).unwrap();
        refused("others can write it");
        assert!(!repairs());
        fs::set_permissions(&home, fs::Permissions::from_mode(0o600)).unwrap();
        file.set_len(SIZE - 1).unwrap();
        refused("cut short");
        fs::remove_file(&home).unwrap();
        std::os::unix::fs::symlink("/dev/null", &home).unwrap();
        refused("a link");
        assert!(!repairs());
    }
}
