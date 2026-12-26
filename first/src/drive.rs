// SPDX-License-Identifier: GPL-2.0-or-later
//! Finds a USB drive and reads one file from it.
//!
//! The locked kernel has everything for this: the socket, drives, FAT and exFAT. This module
//! makes its own file for the drive in `/dev`, which is in memory, so it needs no other program.
//! The drive is mounted read-only and only for as long as reading takes. Nothing on it can run.
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Read, Result};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// The kernel's list of drives and their partitions. USB drives are the only ones with `KIND`.
const LIST: &str = "/sys/class/block";
const KIND: &str = "sd";
const DEVICE: &str = "/dev/lumo-drive";
const PLACE: &str = "/dev/lumo-drive.d";

/// A drive as it was found, with its partitions. After it was pulled out and put in again, the
/// kernel counts on, so the same drive is another one then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    parts: Vec<(String, u32, u32)>,
    since: Option<std::time::SystemTime>,
}

/// The drives that are plugged in now, as one. None if there is none.
pub fn find() -> Option<Drive> {
    let mut parts: Vec<_> = fs::read_dir(LIST)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let number = fs::read_to_string(entry.path().join("dev")).ok()?;
            let (major, minor) = number.trim().split_once(':')?;
            let part = (name, major.parse().ok()?, minor.parse().ok()?);
            part.0.starts_with(KIND).then_some(part)
        })
        .collect();
    parts.sort();
    let first = parts.first()?;
    let since = fs::metadata(Path::new(LIST).join(&first.0)).and_then(|about| about.modified());
    Some(Drive {
        since: since.ok(),
        parts,
    })
}

impl Drive {
    /// Read a file from the first partition that has it. A drive can also be without partitions.
    pub fn read(&self, name: &str, largest: u64) -> Result<Vec<u8>> {
        let mut answer = Error::new(ErrorKind::NotFound, format!("the drive has no {name}"));
        for (part, major, minor) in self.parts.iter().rev() {
            match read(*major, *minor, name, largest) {
                Ok(bytes) => return Ok(bytes),
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => answer = Error::new(error.kind(), format!("{part}: {error}")),
            }
        }
        Err(answer)
    }
}

fn read(major: u32, minor: u32, name: &str, largest: u64) -> Result<Vec<u8>> {
    let (device, place) = (Path::new(DEVICE), Path::new(PLACE));
    let _ = fs::remove_file(device);
    let path = text(device)?;
    // SAFETY: The text lives longer than the call.
    let made = unsafe {
        libc::mknod(
            path.as_ptr(),
            libc::S_IFBLK | 0o600,
            libc::makedev(major, minor),
        )
    };
    if made < 0 {
        return Err(Error::last_os_error());
    }
    let _ = fs::create_dir(place);
    let done = mount(device, place).and_then(|()| {
        let read = take(&place.join(name), largest);
        let place = text(place)?;
        // SAFETY: The text lives longer than the call.
        unsafe { libc::umount2(place.as_ptr(), libc::MNT_DETACH) };
        read
    });
    let _ = fs::remove_dir(place);
    let _ = fs::remove_file(device);
    done
}

fn take(path: &Path, largest: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(largest + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > largest {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "the package is too large",
        ));
    }
    Ok(bytes)
}

fn mount(device: &Path, place: &Path) -> Result<()> {
    let (device, place) = (text(device)?, text(place)?);
    let flags = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    let mut answer = Error::from(ErrorKind::NotFound);
    for kind in [c"vfat", c"exfat"] {
        // SAFETY: All texts live longer than the call, and these file systems need no data.
        let done = unsafe {
            libc::mount(
                device.as_ptr(),
                place.as_ptr(),
                kind.as_ptr(),
                flags,
                std::ptr::null(),
            )
        };
        if done == 0 {
            return Ok(());
        }
        answer = Error::last_os_error();
    }
    // A partition with something else on it is none that has the file.
    match answer.raw_os_error() {
        Some(libc::EINVAL) => Err(ErrorKind::NotFound.into()),
        _ => Err(answer),
    }
}

fn text(path: &Path) -> Result<CString> {
    Ok(CString::new(path.as_os_str().as_bytes())?)
}
