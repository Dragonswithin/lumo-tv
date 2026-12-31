// SPDX-License-Identifier: GPL-2.0-or-later
//! The launcher of a visit as a child of `lumo-web`, for a visit that needs somebody beside it until
//! its end: `profile` keeps a login, and `service` has the answers for a page. For every other visit
//! `lumo-web` becomes the launcher itself.
//!
//! The base only knows `lumo-web`. So SIGTERM is noted here for `is_to_end`, and the launcher hears
//! it from `ask_to_end`, or from the kernel when `lumo-web` is gone. It then ends its three isolated
//! processes, which nothing here can reach. `lumo-web` ends with the launcher's number, see
//! `status`, because the base writes into its log how an app ended by itself.
use std::fmt::{Display, Formatter};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::RawFd;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus};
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

/// The launcher ended with something else than 0.
#[derive(Debug)]
struct Failed(ExitStatus);

impl Display for Failed {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "the app ended with {}", self.0)
    }
}

impl std::error::Error for Failed {}

/// An app that closed itself is no failure.
pub(super) fn result(end: ExitStatus) -> Result<()> {
    match end.success() {
        true => Ok(()),
        false => Err(Error::other(Failed(end))),
    }
}

/// What `lumo-web` ends with after this error: the launcher's own number, 128 and the signal that
/// ended it, or 1 if the error is not the launcher's.
pub(super) fn status(error: &Error) -> u8 {
    let failed = error.get_ref().and_then(|error| error.downcast_ref());
    failed
        .and_then(|Failed(end)| end.code().or(end.signal().map(|signal| 128 + signal)))
        .and_then(|number| number.try_into().ok())
        .unwrap_or(1)
}
