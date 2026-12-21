// SPDX-License-Identifier: GPL-2.0-or-later
//! Forced command that records one owner undo for a supervised lab trial.
//! It runs in the isolated OpenSSH pipe in rollback.sh and, in the private
//! stock guest, under that guest's rollback supervisor. Both callers start
//! it in one of the fixed private directories below, which already holds
//! the role and trial number the supervisor assigned. Nothing here executes,
//! starts, stops or changes an app.
#![forbid(unsafe_code)]
use lumo_package_lab::owner::{SIZE, TRIAL_SIZE, Undo};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

fn main() -> io::Result<()> {
    // Host sandbox and disconnected guest. No path comes from the request or
    // the command line. Mode 0700 admits only the directory's owner (or root).
    const LABS: [&str; 2] = ["/fixture", "/data/lumochk/owner"];
    let here = std::env::current_dir()?;
    let lab = fs::symlink_metadata(&here)?;
    if std::env::args_os().len() != 1
        || !LABS.iter().any(|path| here == Path::new(path))
        || !lab.is_dir()
        || lab.mode() & 0o7777 != 0o700
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // A trial always lives inside an exclusive disposable directory.
    let info = fs::symlink_metadata("active-trial")?;
    if !info.is_file()
        || info.nlink() != 1
        || info.len() != TRIAL_SIZE as u64
        || info.mode() & 0o7777 != 0o600
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut tag = [0; TRIAL_SIZE];
    File::open("active-trial")?.read_exact(&mut tag)?;
    let Some(mut undo) = Undo::from_trial(&tag) else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let mut message = Vec::new();
    io::stdin()
        .lock()
        .take((SIZE + 1) as u64)
        .read_to_end(&mut message)?;
    if !undo.accept(&message) {
        std::process::exit(3);
    }
    let mut receipt = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open("owner-undo")
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => std::process::exit(4),
        Err(error) => return Err(error),
    };
    receipt.write_all(&message)?;
    receipt.sync_all()?;
    File::open(".")?.sync_all()
}
