// SPDX-License-Identifier: GPL-2.0-or-later
//! A decided reset holds all saved sessions closed until Base completes the deletion.
use std::io::{Error, ErrorKind, Result};
use std::path::Path;

pub const BASE: &str = "/data/lumo";
pub const MARK: &str = "reset";

/// The base and the extras are directly under the data partition. Do not
/// descend through a replacement link, even if the target looks familiar.
pub fn directory(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(entry) if entry.is_dir() => Ok(true),
        Ok(_) => Err(Error::other(format!("{} is not a folder", path.display()))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Absence is the only permission to read the last user's data. Propagate
/// access errors and malformed markers to both the starter and the Web CLI.
pub fn pending(own: &Path) -> Result<bool> {
    if !directory(own)? {
        return Ok(false);
    }
    match own.join(MARK).symlink_metadata() {
        Ok(file) if file.is_file() => Ok(true),
        Ok(_) => Err(Error::other("invalid reset marker")),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn a_link_or_an_unreadable_parent_never_opens_a_previous_session() {
        let data = std::env::temp_dir().join(format!("lumo-pending-{}", std::process::id()));
        let base = data.join("lumo");
        assert!(!pending(&base).unwrap());
        fs::create_dir_all(&base).unwrap();
        assert!(!pending(&base).unwrap());
        fs::write(base.join(MARK), "").unwrap();
        assert!(pending(&base).unwrap());
        fs::remove_file(base.join(MARK)).unwrap();
        symlink("absent", base.join(MARK)).unwrap();
        assert!(pending(&base).is_err());
        fs::remove_dir_all(&base).unwrap();
        symlink(&data, &base).unwrap();
        assert!(pending(&base).is_err());
        fs::remove_dir_all(data).unwrap();
    }
}
