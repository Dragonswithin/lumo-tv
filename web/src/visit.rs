// SPDX-License-Identifier: GPL-2.0-or-later
//! The launcher of a visit as a child of `lumo-web`, for a visit that needs somebody beside it until
//! its end: `profile` keeps a login, and `service` has the answers for a page. For every other visit
//! `lumo-web` becomes the launcher itself.
//!
//! The base only knows `lumo-web`. So SIGTERM is noted here for `is_to_end`, and the launcher hears
//! it from `ask_to_end`, or from the kernel when `lumo-web` is gone. It then ends its three isolated
//! processes, which nothing here can reach.
use std::io::{Error, ErrorKind, Result};
use std::os::fd::RawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

/// Whether the base wants this visit to end.
pub(super) fn is_to_end() -> bool {
    STOP.load(Ordering::Relaxed)
}

/// Start the launcher. It inherits the pipes for keys and pictures, and `handed` if there is one,
/// which has to stay open until then. One process handles one visit.
pub(super) fn start(mut launch: Command, handed: Option<RawFd>) -> Result<Child> {
    let parent = std::process::id();
    // SAFETY: the handler sets only an atomic flag, and the child makes three system calls before
    // it becomes the launcher.
    unsafe {
        if libc::signal(libc::SIGTERM, stop as *const () as libc::sighandler_t) == libc::SIG_ERR {
            return Err(Error::last_os_error());
        }
        launch.pre_exec(move || {
            if handed.is_some_and(|fd| libc::fcntl(fd, libc::F_SETFD, 0) < 0)
                || libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) < 0
            {
                return Err(Error::last_os_error());
            }
            if libc::getppid() as u32 != parent {
                return Err(ErrorKind::BrokenPipe.into());
            }
            Ok(())
        });
    }
    launch.spawn()
}

/// `child` must not have been waited for, so that its number is still its own.
pub(super) fn ask_to_end(child: &Child) {
    // SAFETY: the call only sends a signal.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
}
