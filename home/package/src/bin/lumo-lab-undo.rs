// SPDX-License-Identifier: GPL-2.0-or-later
//! Forced command for the isolated OpenSSH pipe in rollback.sh. The trial
//! number comes from the independent supervisor. Nothing here executes,
//! starts, stops or changes an app.
#![forbid(unsafe_code)]
use lumo_package_lab::{
    Role,
    owner::{SIZE, Undo},
};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    num::NonZeroU64,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

fn main() -> io::Result<()> {
    if std::env::args_os().len() != 1 || std::env::current_dir()? != Path::new("/fixture") {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // A trial always lives inside an exclusive disposable directory.
    let info = fs::symlink_metadata("trial-number")?;
    if !info.is_file() || info.nlink() != 1 || info.len() != 8 || info.mode() & 0o7777 != 0o600 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut id = [0; 8];
    File::open("trial-number")?.read_exact(&mut id)?;
    let Some(serial) = NonZeroU64::new(u64::from_be_bytes(id)) else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let mut message = Vec::new();
    io::stdin()
        .lock()
        .take((SIZE + 1) as u64)
        .read_to_end(&mut message)?;
    if !Undo::new(Role::Home, serial).accept(&message) {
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
