// SPDX-License-Identifier: GPL-2.0-or-later
//! The private directory through which an owner decision reaches a lab
//! supervisor. Shared by the two receivers, lumo-lab-undo and lumo-lab-keep.
//!
//! The supervisor creates the directory with mode 0700 and writes what it
//! expects into it. A receiver reads those records and adds at most one file
//! with its decision. No path comes from a request or the command line.
//! Nothing here executes, starts, stops or changes an app.
use crate::owner::{Action, Request, SIZE, TRIAL_SIZE};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

/// Host sandbox and disconnected guest.
const LABS: [&str; 2] = ["/fixture", "/data/lumochk/owner"];

/// Require one of the fixed directories. Mode 0700 admits only the
/// directory's owner, or root.
pub fn enter() -> io::Result<()> {
    let here = std::env::current_dir()?;
    let lab = fs::symlink_metadata(&here)?;
    if std::env::args_os().len() != 1
        || !LABS.iter().any(|path| here == Path::new(path))
        || !lab.is_dir()
        || lab.mode() & 0o7777 != 0o700
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}

/// A record the supervisor wrote, of a permitted size.
pub fn supplied(name: &str, sizes: std::ops::RangeInclusive<usize>) -> io::Result<Vec<u8>> {
    let info = fs::symlink_metadata(name)?;
    if !info.is_file()
        || info.nlink() != 1
        || !sizes.contains(&(info.len() as usize))
        || info.mode() & 0o7777 != 0o600
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = Vec::new();
    File::open(name)?.take(info.len() + 1).read_to_end(&mut data)?;
    if data.len() as u64 != info.len() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(data)
}

/// The request on standard input, if it is the current one for this action.
pub fn request(action: Action) -> io::Result<Option<Vec<u8>>> {
    let tag = supplied("active-trial", TRIAL_SIZE..=TRIAL_SIZE)?;
    let tag = tag.try_into().map_err(|_| io::ErrorKind::InvalidData)?;
    let Some(mut expected) = Request::from_trial(action, &tag) else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let mut message = Vec::new();
    io::stdin()
        .lock()
        .take((SIZE + 1) as u64)
        .read_to_end(&mut message)?;
    Ok(expected.accept(&message).then_some(message))
}

/// Save a decision once. False means that this file already exists.
pub fn record(name: &str, message: &[u8]) -> io::Result<bool> {
    let mut receipt = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(name)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
        Err(error) => return Err(error),
    };
    receipt.write_all(message)?;
    receipt.sync_all()?;
    File::open(".")?.sync_all()?;
    Ok(true)
}
