// SPDX-License-Identifier: GPL-2.0-or-later
//! Starts the program again if it ever ends.
//!
//! `init` starts Lumo once and never again. So the first process only watches: it runs
//! the program as a child and replaces it when it ends. The screen goes on after a
//! moment and the TV stays on, because the power controller waits longer than that for
//! the next sign of life. The child knows whether it is the first one, because only that
//! one starts together with the TV.
//!
//! The sound chips play on without a program, and nobody would keep a noise from them then.
//! So `watch` calls `ended` at once, which is there to shut the outputs.
//!
//! A program that ends again and again gets no further child. Then the signs of life
//! stop as well, and the controller starts the whole TV anew.
use crate::{log, note};
use std::io::{Error, Result};
use std::time::{Duration, Instant};

/// Give up after so many ends within this time.
const ENDS: usize = 5;
const WITHIN: Duration = Duration::from_secs(60);
const PAUSE: Duration = Duration::from_millis(300);

/// Whether the ends of the program, the latest one last, are too many.
fn too_many(ends: &[Instant]) -> bool {
    match ends {
        [.., first, _, _, _, last] => *last - *first <= WITHIN,
        _ => false,
    }
}

/// Run `program` in a child process for as long as that makes sense. It hears whether it is
/// the first child. `ended` comes after each end, before anything else. Call this before the
/// process has a second thread.
pub fn watch(program: impl Fn(bool) -> Result<()>, ended: impl Fn()) -> Result<()> {
    let mut ends = Vec::with_capacity(ENDS);
    let mut first = true;
    loop {
        // SAFETY: The process has a single thread, so the child is a complete copy.
        match unsafe { libc::fork() } {
            -1 => return Err(Error::last_os_error()),
            0 => {
                // SAFETY: Only asks to end together with the watching process.
                unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) };
                log::write_mistakes();
                let done = program(first);
                if let Err(error) = &done {
                    note!("{error}");
                }
                std::process::exit(done.is_err().into());
            }
            child => {
                let status = wait(child)?;
                ended();
                note!("ended with {status}");
            }
        }
        first = false;
        if ends.len() == ENDS {
            ends.remove(0);
        }
        ends.push(Instant::now());
        if too_many(&ends) {
            return Err(Error::other("ended too often, the TV has to start again"));
        }
        std::thread::sleep(PAUSE);
    }
}

/// Wait for the end of a child, and for that of any other process that was left to this
/// one.
fn wait(child: libc::pid_t) -> Result<std::process::ExitStatus> {
    use std::os::unix::process::ExitStatusExt;
    loop {
        let mut status = 0;
        // SAFETY: The kernel writes the status into a live variable.
        let ended = unsafe { libc::waitpid(-1, &mut status, 0) };
        if ended == child {
            return Ok(std::process::ExitStatus::from_raw(status));
        }
        let error = Error::last_os_error();
        if ended < 0 && error.raw_os_error() != Some(libc::EINTR) {
            return Err(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_ends_in_a_minute_are_too_many() {
        let start = Instant::now();
        let every = |seconds: u64, count: u64| -> Vec<Instant> {
            let end = |i| start + Duration::from_secs(seconds * i);
            (0..count).map(end).collect()
        };
        assert!(!too_many(&every(1, 4)));
        assert!(too_many(&every(1, 5)));
        assert!(too_many(&every(15, 5)));
        assert!(!too_many(&every(16, 5)));
    }
}
