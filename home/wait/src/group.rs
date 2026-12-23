// SPDX-License-Identifier: GPL-2.0-or-later
//! A program together with everything that it starts.
//!
//! `Group::start` puts the program into a process group of its own, and what it
//! starts later joins that group. Dropping the `Group` kills all of them, with
//! no chance to save anything, and waits for the program itself. A helper that
//! moves itself to another group, as a daemon does, is not found.
//!
//! A driver can hold back even a program that has been killed. `drop` therefore
//! waits `PATIENCE` at most. Such a program ends when its driver lets go of it.
//!
//! The group's number is the program's process number. It cannot go to another
//! program before someone has waited for this one. Only `drop` waits, and only
//! after the signal, so the signal never reaches a stranger.
use std::{
    io,
    os::unix::process::CommandExt,
    process::{Child, Command},
    thread::sleep,
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(1);

pub struct Group(Child);

impl Group {
    pub fn start(command: &mut Command) -> io::Result<Self> {
        command.process_group(0).spawn().map(Self)
    }

    /// The process number of the program itself.
    pub fn id(&self) -> u32 {
        self.0.id()
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        // Smaller numbers would mean this program's own group or all programs.
        if let Ok(group @ 2..) = libc::pid_t::try_from(self.0.id()) {
            // SAFETY: the call takes two numbers and touches no memory.
            unsafe { libc::killpg(group, libc::SIGKILL) };
        }
        let until = Instant::now() + PATIENCE;
        while matches!(self.0.try_wait(), Ok(None)) && Instant::now() < until {
            sleep(Duration::from_millis(1));
        }
    }
}
