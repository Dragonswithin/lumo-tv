// SPDX-License-Identifier: GPL-2.0-or-later
//! The installed receiver: one file with everything of Google's that `lumo-cast` needs.
//!
//! One file is easy to bring, to replace as a whole and to remove, and nobody can change a part of
//! it while it is in use. It is a squashfs image, so Linux needs a loop device to look into it, and
//! the TV has only one. The device lets go of the file by itself with the last mount of it, however
//! this program ends.
use super::mount;
use std::fs::{File, OpenOptions};
use std::io::{Error, Result};
use std::os::fd::AsRawFd;
use std::path::Path;

const DEVICE: &str = "/dev/block/loop0";
/// The calls of the loop device, and its description from `linux/loop.h`, in bytes.
const TAKE_FILE: u32 = 0x4c00;
const LET_GO: u32 = 0x4c01;
const DESCRIBE: u32 = 0x4c04;
const DESCRIPTION: usize = 232;
const FLAGS_AT: usize = 52;
const OFFSET_AT: usize = 24;
const READ_ONLY: u8 = 1;
/// Let go of the file with the last user.
const AUTOCLEAR: u8 = 4;

/// Mount the file system that begins `offset` bytes into the file, in this process's own space.
pub fn open(image: &Path, place: &str, offset: u64) -> Result<()> {
    let file = File::open(image)?;
    // Without the right to write, the device takes the file only for reading, too.
    let device = OpenOptions::new().read(true).open(DEVICE)?;
    let ask = |call: u32, value: usize| {
        // SAFETY: the calls take a file, nothing, or the address of a whole description.
        match unsafe { libc::ioctl(device.as_raw_fd(), call as _, value) } {
            0 => Ok(()),
            _ => Err(Error::last_os_error()),
        }
    };
    ask(TAKE_FILE, file.as_raw_fd() as usize)?;
    let mut about = [0u8; DESCRIPTION];
    about[FLAGS_AT] = READ_ONLY | AUTOCLEAR;
    about[OFFSET_AT..OFFSET_AT + 8].copy_from_slice(&offset.to_ne_bytes());
    let flags = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV;
    let done = ask(DESCRIBE, about.as_ptr() as usize)
        .and_then(|()| mount(DEVICE, place, "squashfs", flags, ""));
    if done.is_err() {
        let _ = ask(LET_GO, 0);
    }
    done
}
