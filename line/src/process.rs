// SPDX-License-Identifier: GPL-2.0-or-later
//! Starting without privileges and ending with the base, shared by the phone
//! and Hub programs. Both are single-threaded before these calls.
use std::io::{Error, Result};
use std::mem::MaybeUninit;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::process::parent_id;

/// A file that becomes readable when somebody asks the program to end (`SIGTERM` or
/// `SIGINT`). To be called before any other thread starts.
pub fn end_signal() -> Result<OwnedFd> {
    let mut set = MaybeUninit::uninit();
    // SAFETY: `sigemptyset` fills `set`, and the other calls only read or change it.
    let fd = unsafe {
        libc::sigemptyset(set.as_mut_ptr());
        libc::sigaddset(set.as_mut_ptr(), libc::SIGTERM);
        libc::sigaddset(set.as_mut_ptr(), libc::SIGINT);
        libc::sigprocmask(libc::SIG_BLOCK, set.as_ptr(), std::ptr::null_mut());
        libc::signalfd(-1, set.as_ptr(), libc::SFD_CLOEXEC)
    };
    if fd < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: `fd` is new and nobody else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// The user whose rights the program has.
pub fn user() -> u32 {
    // SAFETY: This only reads a number.
    unsafe { libc::geteuid() }
}

/// Whether the program may do everything on the TV.
pub fn is_root() -> bool {
    user() == 0
}

fn check(result: libc::c_int) -> Result<()> {
    match result {
        0.. => Ok(()),
        _ => Err(Error::last_os_error()),
    }
}

/// Go on without any network, for a program that needs none. Its socket in a folder still works,
/// because that is a file and no address. Only root can do that.
pub fn leave_network() -> Result<()> {
    // SAFETY: This only changes what this program can reach.
    check(unsafe { libc::unshare(libc::CLONE_NEWNET) })
}

/// Go on as this user and in this group alone, for good: no file that this program runs can give it
/// more rights. Only root can do that.
pub fn become_user(user: u32, group: u32) -> Result<()> {
    let parent = parent_id();
    let mut signal: libc::c_int = 0;
    // SAFETY: The kernel gets numbers and an empty list, and writes one number to `signal`.
    unsafe {
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))?;
        check(libc::prctl(libc::PR_GET_PDEATHSIG, &raw mut signal))?;
        check(libc::setgroups(0, std::ptr::null()))?;
        check(libc::setgid(group))?;
        check(libc::setuid(user))?;
        // With the change of the user the kernel forgets that the program has to end
        // together with the one that started it.
        check(libc::prctl(libc::PR_SET_PDEATHSIG, signal as libc::c_ulong))?;
    }
    if parent_id() != parent {
        return Err(Error::other("the program that started this one has ended"));
    }
    Ok(())
}
