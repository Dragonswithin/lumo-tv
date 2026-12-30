// SPDX-License-Identifier: GPL-2.0-or-later
//! Lends one file of a USB drive, for as long as somebody reads it.
//!
//! `lumo_first::drive` finds drives in the same way, but it reads a whole file into the memory,
//! and an image is too large for that. It can't share its code either: `lumo-first` starts the
//! TV and must not change by a single byte.
//!
//! The device node and the mount are in a tmpfs that only this process sees. The drive is
//! read-only, and nothing on it can run.
use crate::place;
use std::ffi::CStr;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Result};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// The kernel's list of drives and their partitions. USB drives are the only ones with `KIND`.
const LIST: &str = "/sys/class/block";
const KIND: &str = "sd";
/// What people have on their drives and the TV's kernel can read.
const SYSTEMS: [&CStr; 2] = [c"vfat", c"exfat"];

/// A partition, or a drive without any: its name and its device number.
pub(super) type Part = (String, libc::dev_t);

/// Those that are plugged in now. The partitions of a drive come before the drive itself.
pub(super) fn parts() -> Result<Vec<Part>> {
    list(Path::new(LIST))
}

fn list(folder: &Path) -> Result<Vec<Part>> {
    let mut parts = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !name.starts_with(KIND) {
            continue;
        }
        // It can be pulled out just now.
        let Ok(text) = fs::read_to_string(entry.path().join("dev")) else {
            continue;
        };
        let number = text.trim().split_once(':');
        let number = number.and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
        if let Some((major, minor)) = number {
            parts.push((name, libc::makedev(major, minor)));
        }
    }
    parts.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(parts)
}

/// Give the file of the first partition that has it to `work`, which must not keep it. `base`
/// is an empty tmpfs of this process. `NotFound` if no partition has the file.
pub(super) fn lend<T>(
    base: &Path,
    parts: &[Part],
    name: &str,
    mut work: impl FnMut(File) -> Result<T>,
) -> Result<T> {
    let mut answer = Error::from(ErrorKind::NotFound);
    let (device, files) = (base.join("drive"), base.join("files"));
    fs::create_dir(&files)?;
    for (part, number) in parts {
        place::device(&device, *number)?;
        let mounted = mount(&device, &files);
        fs::remove_file(&device)?;
        let done = match mounted {
            Ok(true) => {
                let done = open(&files.join(name)).and_then(&mut work);
                place::unmount(&files, libc::MNT_DETACH)?;
                done
            }
            // Something else is on this one.
            Ok(false) => continue,
            Err(error) => Err(error),
        };
        match done {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => answer = Error::other(format!("{part}: {e}")),
            done => return done,
        }
    }
    Err(answer)
}

/// Neither a link nor something that would make this wait.
fn open(path: &Path) -> Result<File> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    match file.metadata()?.is_file() {
        true => Ok(file),
        false => Err(ErrorKind::NotFound.into()),
    }
}

/// False if none of `SYSTEMS` is on the device.
fn mount(device: &Path, at: &Path) -> Result<bool> {
    let flags = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    let device = place::text(device)?;
    for system in SYSTEMS {
        match place::mount(Some(&device), at, Some(system), flags, c"") {
            Ok(()) => return Ok(true),
            Err(e) => match e.raw_os_error() {
                // Not this one, or the kernel doesn't know it.
                Some(libc::EINVAL | libc::ENODEV) => {}
                // A reader for memory cards without a card.
                Some(libc::ENOMEDIUM | libc::ENXIO) => return Ok(false),
                _ => return Err(e),
            },
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::Folder;
    use std::os::unix::fs::symlink;

    #[test]
    fn partitions_come_first_and_the_tvs_own_storage_never() {
        let folder = Folder::new("list");
        for (name, dev) in [
            ("mmcblk0p9", "179:9"),
            ("sda", "8:0"),
            ("sda1", "8:1\n"),
            ("sda2", "8:2\n"),
            ("sdb", "nonsense"),
            ("loop1", "7:1"),
        ] {
            fs::create_dir(folder.0.join(name)).unwrap();
            fs::write(folder.0.join(name).join("dev"), dev).unwrap();
        }
        fs::create_dir(folder.0.join("sdc")).unwrap();
        let found = list(&folder.0).unwrap();
        let part = |name: &str, minor| (name.to_owned(), libc::makedev(8, minor));
        assert_eq!(found, [part("sda2", 2), part("sda1", 1), part("sda", 0)]);
    }

    #[test]
    fn only_a_plain_file_is_lent() {
        let folder = Folder::new("lend");
        fs::write(folder.0.join("file"), "").unwrap();
        fs::create_dir(folder.0.join("folder")).unwrap();
        symlink("file", folder.0.join("link")).unwrap();
        assert!(open(&folder.0.join("file")).is_ok());
        for name in ["folder", "link", "none"] {
            assert!(open(&folder.0.join(name)).is_err(), "{name}");
        }
    }
}
