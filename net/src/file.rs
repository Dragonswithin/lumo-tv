// SPDX-License-Identifier: GPL-2.0-or-later
//! Reads and writes the files that the program remembers things in.
//!
//! A new file replaces the old one as a whole, so losing power leaves one of the two. Only
//! the owner of the program can read them. That is whoever has the folder, even if root writes.
use std::fs::{File, OpenOptions, Permissions, create_dir_all, rename};
use std::io::{ErrorKind, Result, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, fchown};
use std::path::Path;

pub const OWNER_ONLY: u32 = 0o600;

/// The text of a file, or nothing if there is none. After an error the file can still have
/// everything in it, so nobody may replace it then.
pub fn read(path: &Path) -> Result<String> {
    match std::fs::read(path) {
        // Letters that are damaged make no difference to other damage.
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// Let the file at `path` have this text and nothing else.
pub fn replace(path: &Path, text: &str) -> Result<()> {
    let folder = path.parent().unwrap_or(Path::new("/"));
    create_dir_all(folder)?;
    let new = path.with_extension("new");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // Root writes here during an installation. A link that the program was made to put here must
    // not lead root to a file of somebody else.
    options.custom_flags(libc::O_NOFOLLOW);
    let mut file = options.mode(OWNER_ONLY).open(&new)?;
    // A file from an earlier, interrupted attempt could have other rights.
    file.set_permissions(Permissions::from_mode(OWNER_ONLY))?;
    let owner = std::fs::metadata(folder)?.uid();
    if file.metadata()?.uid() != owner {
        fchown(&file, Some(owner), None)?;
    }
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    rename(&new, path)?;
    File::open(folder)?.sync_all()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A folder that is gone after the test.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let name = format!("lumo-net-{name}-{}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }
    }

    /// Let the owner of a file do this with it from now on.
    pub fn allow(path: &Path, mode: u32) {
        std::fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_new_file_replaces_the_old_one_and_an_attempt() {
        let folder = Folder::new("replace");
        let path = folder.0.join("a.json");
        replace(&path, "one and more\n").unwrap();
        // An old attempt with too many rights.
        std::fs::write(folder.0.join("a.new"), "something longer than both").unwrap();
        replace(&path, "two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two\n");
        let rights = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(rights & 0o777, OWNER_ONLY);
        assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 1);
    }

    #[test]
    fn a_link_leads_to_no_other_file() {
        let folder = Folder::new("link");
        std::fs::create_dir_all(&folder.0).unwrap();
        let other = folder.0.join("other");
        std::fs::write(&other, "stays").unwrap();
        std::os::unix::fs::symlink(&other, folder.0.join("a.new")).unwrap();
        assert!(replace(&folder.0.join("a.json"), "text").is_err());
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "stays");
    }
}
