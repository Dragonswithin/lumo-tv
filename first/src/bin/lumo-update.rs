// SPDX-License-Identifier: GPL-2.0-or-later
//! Brings a new release from a USB drive while Lumo runs.
//!
//! `lumo_start::update` starts it for the menu, and the owner can do so in a login. It takes the same
//! signed `package` as restore mode, with the same key of the owner at the end of the installed
//! `lumo-first`. The new release gets a place beside the one that runs, and the TV starts it a single
//! time, see `lumo_start::releases`. This program restarts nothing and never runs anything from the
//! drive.
//!
//! It works only if Lumo is the only system. The answer is the name of the new version on the standard
//! output, or on the other one why nothing has changed.
use lumo_first::{drive, package};
use lumo_start::{SYSTEM, clean, cover, model, releases};
use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use std::process::ExitCode;

/// `/system` as `init` sees it, with the running release over the partition.
const SEEN: &str = "/proc/1/root/system";

fn main() -> ExitCode {
    if std::env::args_os().len() > 1 {
        eprintln!(
            "lumo-update takes the release from a USB drive with {}",
            package::FILE
        );
        return ExitCode::from(2);
    }
    match bring() {
        Ok(version) => {
            println!("{version}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn bring() -> Result<String> {
    let (system, seen) = (Path::new(SYSTEM), Path::new(SEEN));
    if !releases::is_alone(seen) {
        return Err(Error::other("Lumo is not the only system of this TV"));
    }
    model::check(Path::new("/"))?;
    let missing = || Error::new(ErrorKind::NotFound, "there is no USB drive in the TV");
    let drive = drive::find().ok_or_else(missing)?;
    // From here on this program sees the partition itself. Its own mounts reach nobody else, so the
    // drive is not to be seen in the rest of the TV.
    cover::lift(system)?;
    let key = package::key_of(&system.join(clean::FIRST))?;
    let file = drive.read(package::FILE, package::LARGEST)?;
    let archive = package::open(&file, &key)?;
    let version = releases::version_in(archive)?;
    if releases::version(seen).as_ref() == Some(&version) {
        return Err(Error::other(format!(
            "the TV has version {version} already"
        )));
    }
    let running = releases::running(system, seen)?;
    releases::offer(system, archive, &running)?;
    Ok(version)
}
