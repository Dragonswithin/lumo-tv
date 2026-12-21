// SPDX-License-Identifier: GPL-2.0-or-later
//! Issue two test artifacts. Private keys live only in this process.
#![forbid(unsafe_code)]

use lumo_package_lab::Role;
use std::{
    fs,
    io::{self, Write},
};

fn main() -> io::Result<()> {
    let dir = std::env::current_dir()?;
    if std::env::args_os().len() != 1
        || !dir.starts_with("/var/tmp")
        || !dir.ends_with("checks")
        || !dir
            .parent()
            .and_then(|p| p.file_name())
            .is_some_and(|name| name.as_encoded_bytes().starts_with(b"lumo-home."))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let previous = fs::read("lumo-manager")?;
    let candidate = fs::read("lumo-home")?;
    let issue = || {
        Role::Home
            .issue_test(&previous, &candidate)
            .ok_or(io::ErrorKind::InvalidData)
    };
    let (key, good) = issue()?;
    let (_, alternative) = issue()?;
    if Role::Home.verify(&alternative, &key, &previous).is_some() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    for (name, data) in [
        ("trusted.pub", key),
        ("home.test", good),
        ("other.test", alternative),
    ] {
        fs::File::create_new(name)?.write_all(&data)?;
    }
    Ok(())
}
