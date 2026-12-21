// SPDX-License-Identifier: GPL-2.0-or-later
//! Read-only ARM trial. No path, trust key or command from the package.
#![forbid(unsafe_code)]

use lumo_package_lab::Role;
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};

fn main() -> io::Result<()> {
    if std::env::args_os().len() != 1 || std::env::current_dir()? != Path::new("/fixture") {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let trusted = fs::read("/checks/trusted.pub")?;
    let reference = fs::read("/checks/lumo-manager")?;
    let mut incoming = Vec::new();
    io::stdin()
        .lock()
        .take((Role::Home.max_file() + 1) as u64)
        .read_to_end(&mut incoming)?;
    let Some(candidate) = Role::Home.verify(&incoming, &trusted, &reference) else {
        std::process::exit(3);
    };
    io::stdout().lock().write_all(candidate)
}
