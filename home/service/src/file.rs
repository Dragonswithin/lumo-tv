// SPDX-License-Identifier: GPL-2.0-or-later
//! Files that must be whole after a power cut, in a folder that only Lumo can change.
//!
//! The TV's /data is open to all of its programs, and not all of them run as root.
//! Any of them could move Lumo's folder away and put its own in that place, with
//! phones of its choice or a program for Lumo to start. `Folder` therefore opens the
//! folder once, checks whose it is, and reaches everything in it through that open
//! folder. Later changes in /data no longer matter.
use std::{
    fs::{self, DirBuilder, File, OpenOptions, Permissions},
    io::{self, ErrorKind, Read, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, fchown},
    },
    path::{Path, PathBuf},
};

/// A folder that nobody but this program's user can change.
pub struct Folder {
    /// Keeps the folder open, because `path` leads through it.
    _open: File,
    path: PathBuf,
}

impl Folder {
    /// Open the folder, and make it first if it is missing.
    pub fn open(path: &Path) -> io::Result<Self> {
        match DirBuilder::new().mode(0o700).create(path) {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
            _ => {}
        }
        let open = File::open(path)?;
        let info = open.metadata()?;
        if !info.is_dir() || !private(&info)? {
            return Err(ErrorKind::PermissionDenied.into());
        }
        Ok(Self {
            path: format!("/proc/self/fd/{}", open.as_raw_fd()).into(),
            _open: open,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A file of the folder, or `None` if there is none.
    pub fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.path.join(name)) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            data => data.map(Some),
        }
    }

    /// Give a file new contents. After a power cut it has the old or the new ones.
    pub fn write(&self, name: &str, data: &[u8]) -> io::Result<()> {
        replace(&self.path.join(name), data, None)
    }
}

/// Whether a file or folder belongs to this program's user and to nobody else.
fn private(info: &fs::Metadata) -> io::Result<bool> {
    let own = fs::metadata("/proc/self")?.uid();
    Ok(info.uid() == own && info.mode() & 0o022 == 0)
}

/// Write a file that only this program's user can read, and the group `readers` if there
/// is one. A link in its place is replaced and never followed.
pub fn replace(file: &Path, data: &[u8], readers: Option<u32>) -> io::Result<()> {
    let part = file.with_extension("part");
    let written = (|| {
        let _ = fs::remove_file(&part);
        let mut new = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&part)?;
        if readers.is_some() {
            fchown(&new, None, readers)?;
            new.set_permissions(Permissions::from_mode(0o640))?;
        }
        new.write_all(data)?;
        new.sync_all()?;
        fs::rename(&part, file)?;
        File::open(file.parent().ok_or(ErrorKind::InvalidInput)?)?.sync_all()
    })();
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
}

/// Fill a buffer with numbers that nobody can guess.
pub fn random(bytes: &mut [u8]) -> io::Result<()> {
    File::open("/dev/urandom")?.read_exact(bytes)
}
