// SPDX-License-Identifier: GPL-2.0-or-later
//! What the PlayReady library keeps from one start to the next on this TV: its key file, which it
//! writes to, and the store of licences that goes with those keys.
//!
//! Both are in one folder in the extra's folder, `lumo_line::streaming::PLAYREADY_HOME`, which only
//! the user of the PlayReady process can read. `prseal` puts it in the place of the library's folder
//! for each start. No update of the extra touches it, and Lumo's reset removes it.
//!
//! The key file begins as a copy of the owner's. From then on the kept one counts: an owner's file is
//! never written, and never copied over what the library has made of its copy. A store without its key
//! file stops the start, because new keys could not open it. This runs as root before the process
//! starts, and follows no link that is in the folder.
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{Error, ErrorKind, Result, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt, fchown, lchown};
use std::path::Path;

/// The library's names.
const KEYS: &str = "keyfile.dat";
const STORE: &str = "drmstore";

/// Make the folder at `home` ready for the library, which runs as `user`. `first` is the owner's key
/// file, for a TV that has no kept one yet. No if there is neither: then nothing is made that would
/// have to be kept.
pub fn ready(home: &Path, first: Option<&[u8]>, user: u32) -> Result<bool> {
    let has = |name: &str| home.join(name).symlink_metadata().is_ok();
    let is_kept = has(KEYS);
    if !is_kept && has(STORE) {
        let why = format!(
            "{} has a licence store without its {KEYS}, and nothing is made anew",
            home.display()
        );
        return Err(Error::other(why));
    }
    if !is_kept && first.is_none() {
        return Ok(false);
    }
    match DirBuilder::new().mode(0o700).create(home) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    if !home.symlink_metadata()?.is_dir() {
        return Err(Error::other(format!("{} is no folder", home.display())));
    }
    lchown(home, Some(user), Some(user))?;
    fs::set_permissions(home, Permissions::from_mode(0o700))?;
    if let (false, Some(bytes)) = (is_kept, first) {
        // In one step, so that a power cut leaves either no key file or a whole one.
        let draft = home.join("keyfile.new");
        match fs::remove_file(&draft) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut options = OpenOptions::new();
        let mut file = options
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&draft)?;
        file.write_all(bytes)?;
        fchown(&file, Some(user), Some(user))?;
        file.sync_all()?;
        fs::rename(&draft, home.join(KEYS))?;
        File::open(home)?.sync_all()?;
        if let Some(around) = home.parent() {
            File::open(around)?.sync_all()?;
        }
        eprintln!("lumo-streaming: PlayReady's kept files are new, from the owner's {KEYS}");
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn the_owners_keys_count_once_and_a_store_alone_stops() {
        let around = std::env::temp_dir().join(format!("lumo-prkept-{}", std::process::id()));
        fs::create_dir_all(&around).unwrap();
        let user = around.metadata().unwrap().uid();
        let home = around.join("home");
        let keys = || fs::read(home.join(KEYS)).unwrap();

        assert!(!ready(&home, None, user).unwrap());
        assert!(!home.exists());
        assert!(ready(&home, Some(b"owner"), user).unwrap());
        assert_eq!(keys(), b"owner");
        assert_eq!(home.metadata().unwrap().mode() & 0o777, 0o700);
        assert_eq!(home.join(KEYS).metadata().unwrap().mode() & 0o777, 0o600);

        // What the library has made of it stays, whatever the owner has now.
        fs::write(home.join(KEYS), b"library").unwrap();
        fs::write(home.join(STORE), b"licences").unwrap();
        assert!(ready(&home, Some(b"other"), user).unwrap());
        assert_eq!(keys(), b"library");
        assert!(ready(&home, None, user).unwrap());

        fs::remove_file(home.join(KEYS)).unwrap();
        assert!(ready(&home, Some(b"owner"), user).is_err());
        assert!(!home.join(KEYS).exists());
        fs::remove_dir_all(&around).unwrap();
    }
}
