// SPDX-License-Identifier: GPL-2.0-or-later
//! Small Linux boundary for the static ARM init process.
use crate::Result;
use std::{ffi::CStr, fs, os::fd::RawFd};

fn mount(path: &CStr, kind: &CStr) -> Result<()> {
    // SAFETY: All strings are NUL terminated. None of these filesystems
    // needs a device or a mount data buffer.
    let ret = unsafe {
        libc::mount(
            kind.as_ptr(),
            path.as_ptr(),
            kind.as_ptr(),
            libc::MS_NOSUID | libc::MS_NOEXEC,
            std::ptr::null(),
        )
    };
    if ret != 0 {
        return Err("required kernel filesystem unavailable");
    }
    Ok(())
}

pub fn bootstrap() -> Result<()> {
    if std::process::id() != 1 {
        return Err("requires isolated guest PID 1");
    }
    mount(c"/sys", c"sysfs")?;
    let model =
        fs::read("/sys/firmware/devicetree/base/compatible").map_err(|_| "no board identifier")?;
    if model != b"lumo,m60-d1-sim\0lumo,sim-sx7\0" {
        return Err("unsupported board");
    }
    mount(c"/dev", c"devtmpfs")?;
    mount(c"/proc", c"proc")?;
    let cpus = fs::read("/sys/devices/system/cpu/online").map_err(|_| "CPU list unavailable")?;
    if cpus != b"0-3\n" {
        return Err("CPU bring-up failed");
    }
    Ok(())
}

pub fn readable(fd: RawFd, ms: i32) -> Result<bool> {
    let mut p = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: p is a single initialized pollfd, valid for the whole call.
    match unsafe { libc::poll(&mut p, 1, ms) } {
        0 => Ok(false),
        1 if p.revents == libc::POLLIN => Ok(true),
        _ => Err("poll failed"),
    }
}
