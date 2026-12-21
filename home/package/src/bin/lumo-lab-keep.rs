// SPDX-License-Identifier: GPL-2.0-or-later
//! Forced command that records the owner's approval of a supervised lab
//! trial. Approval must show that root login still works with the change, so
//! the SSH connection behind this command must have started after it.
//! src/login.rs makes that comparison and src/trial.rs defines the private
//! directory shared with the supervisor.
//!
//! The supervisor still owns the deadline and the change itself. If it finds
//! both decisions, the undo wins.
//!
//! Exit 0 records the approval, 3 refuses the request, 4 means that a
//! decision already exists and 5 refuses a login older than the change.
#![forbid(unsafe_code)]
use lumo_package_lab::{
    login::{After, fresh},
    owner::Action,
    trial,
};
use std::{fs, io, os::unix::process::parent_id};

fn main() -> io::Result<()> {
    trial::enter()?;
    let after = trial::supplied("login-after", 9..=After::MAX)?;
    let after = After::parse(&after).ok_or(io::ErrorKind::InvalidData)?;
    let Some(message) = trial::request(Action::Keep)? else {
        std::process::exit(3);
    };
    if !fresh(&after, parent_id(), |pid| {
        fs::read_to_string(format!("/proc/{pid}/stat")).ok()
    }) {
        std::process::exit(5);
    }
    if fs::exists("owner-undo")? || !trial::record("owner-keep", &message)? {
        std::process::exit(4);
    }
    Ok(())
}
