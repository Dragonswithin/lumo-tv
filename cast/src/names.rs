// SPDX-License-Identifier: GPL-2.0-or-later
//! The list of name servers, which the receiver has as a copy.
//!
//! `lumo-net` makes a new file when the network changes. The real one is in Lumo's part of `/tmp`,
//! which the receiver's space covers. So this keeps the way to it from before.
use std::fs::{self, File};
use std::io::Result;
use std::os::fd::AsRawFd;
use std::path::Path;

/// Where every program of the TV looks for it. It is a link to the file of `lumo-net`.
const LIST: &str = "/etc/resolv.conf";

pub struct Names {
    /// The folder with the real file, and what was in it the last time.
    folder: Option<File>,
    known: Vec<u8>,
}

impl Names {
    pub fn find() -> Self {
        let folder = fs::canonicalize(LIST).and_then(|file| {
            let folder = file.parent().unwrap_or(Path::new("/"));
            File::open(folder)
        });
        if let Err(error) = &folder {
            eprintln!("lumo-cast: no name servers, so no internet: {error}");
        }
        Self {
            folder: folder.ok(),
            known: Vec::new(),
        }
    }

    /// Bring the copy up to date. The receiver watches it by itself. While there is no list, the
    /// last one stays.
    pub fn follow(&mut self) -> Result<()> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let Ok(now) = fs::read(format!("/proc/self/fd/{}/resolv.conf", folder.as_raw_fd())) else {
            return Ok(());
        };
        if now != self.known {
            fs::write(LIST, &now)?;
            self.known = now;
        }
        Ok(())
    }
}
