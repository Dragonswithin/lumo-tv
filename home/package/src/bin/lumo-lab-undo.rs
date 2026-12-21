// SPDX-License-Identifier: GPL-2.0-or-later
//! Forced command that records one owner undo for a supervised lab trial.
//! It runs in the isolated OpenSSH pipe in rollback.sh and, in the private
//! stock guest, under that guest's rollback supervisor. src/trial.rs
//! defines the private directory it shares with the supervisor. An undo
//! does not ask how old the login is: any root session may go back.
//!
//! Exit 0 records the undo, 3 refuses the request and 4 means that one was
//! already recorded.
#![forbid(unsafe_code)]
use lumo_package_lab::{owner::Action, trial};
use std::io;

fn main() -> io::Result<()> {
    trial::enter()?;
    let Some(message) = trial::request(Action::Undo)? else {
        std::process::exit(3);
    };
    if !trial::record("owner-undo", &message)? {
        std::process::exit(4);
    }
    Ok(())
}
