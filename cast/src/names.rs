// SPDX-License-Identifier: GPL-2.0-or-later
//! The list of name servers, which the receiver has as a copy.
//!
//! `lumo-net` makes a new file when the network changes. The real one is in Lumo's part of `/tmp`,
//! which the receiver's space covers. So this keeps the way to its folder from before. The base makes
//! that folder before the first program, and the list may come after the receiver.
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
        Self::behind(Path::new(LIST))
    }

    fn behind(list: &Path) -> Self {
        let parent = |path: &Path| path.parent().unwrap_or(Path::new("/")).to_owned();
        // The file that the link names does not have to be there yet, but its folder is.
        let folder = fs::canonicalize(list)
            .or_else(|_| fs::read_link(list).map(|file| parent(list).join(file)))
            .and_then(|file| File::open(parent(&file)));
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
        self.copy_to(Path::new(LIST))
    }

    fn copy_to(&mut self, list: &Path) -> Result<()> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let Ok(now) = fs::read(format!("/proc/self/fd/{}/resolv.conf", folder.as_raw_fd())) else {
            return Ok(());
        };
        if now != self.known {
            fs::write(list, &now)?;
            self.known = now;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn a_list_that_comes_after_the_receiver_still_arrives() {
        let room = std::env::temp_dir().join(format!("lumo-cast-names-{}", std::process::id()));
        fs::create_dir_all(room.join("net")).unwrap();
        let (link, real) = (room.join("link"), room.join("net/resolv.conf"));
        let copy = room.join("copy");
        for target in [real.as_path(), Path::new("net/resolv.conf")] {
            symlink(target, &link).unwrap();
            let mut names = Names::behind(&link);
            names.copy_to(&copy).unwrap();
            assert!(!copy.exists());
            for text in ["nameserver 192.0.2.1\n", "nameserver 192.0.2.2\n"] {
                fs::write(&real, text).unwrap();
                names.copy_to(&copy).unwrap();
                assert_eq!(fs::read_to_string(&copy).unwrap(), text);
            }
            // Without a list, the last one stays.
            fs::remove_file(&real).unwrap();
            names.copy_to(&copy).unwrap();
            assert!(copy.exists());
            fs::remove_file(&copy).unwrap();
            fs::remove_file(&link).unwrap();
        }
        // Beside the original system it can also be an ordinary file.
        fs::write(&real, "nameserver 192.0.2.3\n").unwrap();
        Names::behind(&real).copy_to(&copy).unwrap();
        assert!(copy.exists());
        fs::remove_dir_all(room).unwrap();
    }
}
