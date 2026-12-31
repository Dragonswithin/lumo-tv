// SPDX-License-Identifier: GPL-2.0-or-later
//! Shows the TV's protected partition to the launcher that asks, without writing a byte to it: Cast
//! for its certificate and `streaming/src/seal.rs` for the box of keys of protected films. It is
//! mounted in the caller's own mount space, which has to be private, so nobody else sees it.
//!
//! The partition belongs to this one TV and must never change. It was in use when the TV was last
//! switched off, so it has an open journal. An ordinary read-only mount writes that into the
//! partition first. So the kernel gets the order to refuse every write to it, which holds until the
//! next start, and the mount leaves the journal alone.
use std::ffi::{CStr, OsStr, c_int, c_void};
use std::fs::File;
use std::io::{Error, Result};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;

const PARTITION: &CStr = c"/dev/block/platform/sigma-sdhci.0/by-name/protected";

/// Mount the partition on `/protected`, only to read.
pub fn show() -> Result<()> {
    /// `BLKROSET` of linux/fs.h.
    const FORBID_WRITING: c_int = 0x125d;
    let partition = File::open(OsStr::from_bytes(PARTITION.to_bytes()))?;
    let yes: c_int = 1;
    // SAFETY: the kernel reads one number.
    if unsafe { libc::ioctl(partition.as_raw_fd(), FORBID_WRITING as _, &raw const yes) } != 0 {
        return Err(Error::last_os_error());
    }
    let flags = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    // SAFETY: all four texts end with a 0 and live until the call is over.
    let mounted = unsafe {
        libc::mount(
            PARTITION.as_ptr(),
            c"/protected".as_ptr(),
            c"ext4".as_ptr(),
            flags,
            c"noload".as_ptr().cast::<c_void>(),
        )
    };
    if mounted != 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}
