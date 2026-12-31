// SPDX-License-Identifier: GPL-2.0-or-later
//! The process of one visit to an app: `lumo-web` for a web app, `lumo-streaming` for a streaming
//! app. Both read keys and end politely after SIGTERM. The thread of the visit owns the process
//! from its start until it is reaped, so the TV's main loop never waits for it.
use super::Visit;
use std::io::{Error, Result};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, ExitStatus};
use std::sync::mpsc::RecvTimeoutError;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// How long it may take to end after it was asked to.
const PATIENCE: Duration = Duration::from_secs(3);

/// An orphan may never continue to run behind a restarted TV.
pub(super) fn end_with_us(command: &mut Command) {
    let parent = std::process::id();
    // SAFETY: these two syscalls use only integer arguments after fork.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) < 0 {
                return Err(Error::last_os_error());
            }
            if libc::getppid() as u32 != parent {
                return Err(Error::from_raw_os_error(libc::EPIPE));
            }
            Ok(())
        });
    }
}

/// Pass on the keys until the visit ends, the program does, or `is_over` says so. That one is asked
/// after each key and at least every 90 ms.
pub(super) fn pass_keys(
    keys: &Visit,
    mut input: ChildStdin,
    child: &mut Child,
    mut is_over: impl FnMut() -> bool,
) {
    // SAFETY: the pipe belongs to this task and is still open. Dropping
    // input must remain possible even when the renderer has stalled.
    let writable = unsafe { libc::fcntl(input.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } >= 0;
    while writable && !is_over() {
        match keys.next(Duration::from_millis(90)) {
            Ok(key) => {
                if key.send(&mut input).is_err() {
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                if !matches!(child.try_wait(), Ok(None)) {
                    break;
                }
            }
        }
    }
}

/// Wait this long for the program to end by itself.
pub(super) fn wait(child: &mut Child, time: Duration) -> Result<Option<ExitStatus>> {
    let late = Instant::now() + time;
    loop {
        let end = child.try_wait()?;
        if end.is_some() || Instant::now() >= late {
            return Ok(end);
        }
        sleep(Duration::from_millis(50));
    }
}

/// Ask the supervisor to reap its entire process tree. This runs off
/// the TV loop, so a stalled page cannot hold Back or Exit.
pub(super) fn end(mut child: Child) -> Result<()> {
    if child.try_wait()?.is_none() {
        // SAFETY: this is our own unreaped child. The PID cannot be reused.
        unsafe {
            libc::kill(child.id() as i32, libc::SIGTERM);
        }
        if wait(&mut child, PATIENCE)?.is_some() {
            return Ok(());
        }
        let _ = child.kill();
    }
    child.wait()?;
    Ok(())
}
