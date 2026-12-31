// SPDX-License-Identifier: GPL-2.0-or-later
//! The sign-ins that belong to this copy of Player.
//!
//! `Allowed` opens them. It checks the marker of a reset while the starter can still read that, and
//! opens the folder only after the program has given up its privileges. A `Folder` is locked as long as the
//! program runs, and belongs to it alone. In it, each server has a `Place` with one file. A code that
//! waits for somebody and a password are never in one. `Preferences` keeps
//! what somebody has chosen apart from the accounts in one more file.
//!
//! The file of Jellyfin is as old as Player. If it is damaged, Player does not start. Those of the
//! music and the photo server came later. An older Player leaves them alone, and one that cannot be read
//! counts as signed out, because it must not keep anybody from the films. The names of all are also in
//! `start/src/releases.rs`, which removes them together with the program.
use crate::immich::Immich;
use crate::jellyfin::Jellyfin;
use crate::library::sort::Sort;
use crate::servers::Servers;
use crate::subsonic::Subsonic;
use lumo_line::reset::pending;
use rustls::RootCertStore;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::fs::File;
use std::io::{self, Error, ErrorKind, Read, Result, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Arc;

const MAIN: [&CStr; 2] = [c"session.json", c"session.new"];
const MUSIC: [&CStr; 2] = [c"music.json", c"music.new"];
const PHOTOS: [&CStr; 2] = [c"photos.json", c"photos.new"];
const ACCESS: [&CStr; 2] = [c"access.json", c"access.new"];
const LIMIT: u64 = 4096;

pub(crate) fn denied() -> Error {
    ErrorKind::PermissionDenied.into()
}

/// Check the Base marker while the starter can still read it. Open the
/// logins only after giving up privileges and entering Player's folder.
pub struct Allowed(());

impl Allowed {
    pub fn after_reset(base: &Path) -> Result<Self> {
        if pending(base)? {
            return Err(denied());
        }
        Ok(Self(()))
    }

    pub fn saved(self, folder: &Path, roots: Arc<RootCertStore>) -> Result<Servers> {
        self.saved_with_access(folder, roots)
            .map(|(servers, _)| servers)
    }

    pub fn saved_with_access(
        self,
        folder: &Path,
        roots: Arc<RootCertStore>,
    ) -> Result<(Servers, Preferences)> {
        let folder = Arc::new(Folder::open(folder)?);
        let main = Place::new(&folder, MAIN)?;
        let music = Place::new(&folder, MUSIC)?;
        let photos = Place::new(&folder, PHOTOS)?;
        let servers = Servers::new(
            Jellyfin::saved(main, roots.clone())?,
            Subsonic::saved(music, roots.clone()),
            Immich::saved(photos, roots),
        );
        Ok((servers, Preferences(folder)))
    }
}

/// What a person has chosen on this TV apart from the accounts: Assistant Access and the order of
/// each library. It is in the same locked private folder, in the file `access.json`, which every
/// installed starter already removes with Player. A bad preference must not keep Player from starting.
#[derive(Clone)]
pub struct Preferences(Arc<Folder>);

/// An earlier Player has written only the word for Assistant Access.
#[derive(Default, Serialize, Deserialize)]
struct Chosen {
    #[serde(default)]
    access: Option<String>,
    #[serde(default)]
    sort: BTreeMap<String, Sort>,
}

impl Preferences {
    fn chosen(&self) -> Result<Chosen> {
        let value: Option<serde_json::Value> = Place::new(&self.0, ACCESS)?.read()?;
        Ok(match value {
            None => Chosen::default(),
            Some(serde_json::Value::String(access)) => Chosen {
                access: Some(access),
                ..Chosen::default()
            },
            Some(value) => serde_json::from_value(value).map_err(|_| ErrorKind::InvalidData)?,
        })
    }

    pub(crate) fn read(&self) -> Result<Option<String>> {
        Ok(self.chosen()?.access)
    }

    /// The order of each library that somebody has changed. Without a readable file there is none.
    pub(crate) fn sorts(&self) -> BTreeMap<String, Sort> {
        self.chosen().map(|chosen| chosen.sort).unwrap_or_default()
    }

    pub(crate) fn save(&self, access: &str) -> Result<()> {
        let result = self.write(Chosen {
            access: Some(access.into()),
            sort: self.sorts(),
        });
        // Even with no space for a new file, try to revoke any old grant.
        result.inspect_err(|_| {
            let _ = self.0.remove(ACCESS[0]);
        })
    }

    pub(crate) fn save_sorts(&self, sort: BTreeMap<String, Sort>) -> Result<()> {
        let access = self.chosen().ok().and_then(|chosen| chosen.access);
        self.write(Chosen { access, sort })
    }

    /// Without an order to keep, the file has only the word, which an earlier Player reads too.
    fn write(&self, chosen: Chosen) -> Result<()> {
        let place = Place::new(&self.0, ACCESS)?;
        match chosen.access {
            Some(access) if chosen.sort.is_empty() => place.save(&access),
            access => place.save(&Chosen { access, ..chosen }),
        }
    }
}

/// 32 hexadecimal digits that nobody can guess. A new device name for each login can be forgotten
/// without leaving a trace of the TV.
pub(crate) fn random_id() -> Result<String> {
    let mut bytes = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(format!("{:032x}", u128::from_le_bytes(bytes)))
}

struct Folder {
    dir: File,
    owner: u32,
}

impl Folder {
    fn open(folder: &Path) -> Result<Self> {
        let dir = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
            .open(folder)?;
        let meta = dir.metadata()?;
        // SAFETY: geteuid reads the current effective user, with no pointers.
        let owner = unsafe { libc::geteuid() };
        if meta.uid() != owner || meta.mode() & 0o7777 != 0o700 {
            return Err(denied());
        }
        dir.try_lock()?;
        Ok(Self { dir, owner })
    }

    // The worker saves after the app has dropped privileges. Resolve
    // both names directly against the directory we locked. The worker
    // need not traverse /proc or follow a replacement folder.
    fn file(&self, name: &CStr, flags: libc::c_int) -> Result<File> {
        let flags = flags | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
        // SAFETY: dir remains open and the name is a terminated leaf.
        // With O_CREAT the last argument is the private file mode.
        let fd = unsafe {
            libc::openat(
                self.dir.as_raw_fd(),
                name.as_ptr(),
                flags,
                0o600 as libc::mode_t,
            )
        };
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: the new descriptor has no other owner.
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    fn remove(&self, name: &CStr) -> Result<()> {
        // SAFETY: dir is live, the name is a constant C string and
        // zero flags remove only a leaf, never a directory.
        if unsafe { libc::unlinkat(self.dir.as_raw_fd(), name.as_ptr(), 0) } == 0 {
            return self.dir.sync_all();
        }
        match Error::last_os_error() {
            e if e.kind() == ErrorKind::NotFound => Ok(()),
            e => Err(e),
        }
    }
}

/// Where the login of one server is.
pub(crate) struct Place {
    folder: Arc<Folder>,
    name: &'static CStr,
    /// The same while it is written.
    new: &'static CStr,
}

impl Place {
    fn new(folder: &Arc<Folder>, [name, new]: [&'static CStr; 2]) -> Result<Self> {
        // A crash during a save must never turn a temporary file into a login.
        folder.remove(new)?;
        let folder = folder.clone();
        Ok(Self { folder, name, new })
    }

    pub fn read<T: DeserializeOwned>(&self) -> Result<Option<T>> {
        let file = match self.folder.file(self.name, libc::O_RDONLY) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        let meta = file.metadata()?;
        if !meta.is_file()
            || meta.uid() != self.folder.owner
            || meta.nlink() != 1
            || meta.mode() & 0o7777 != 0o600
            || meta.len() > LIMIT
        {
            return Err(denied());
        }
        let mut bytes = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != meta.len() {
            return Err(denied());
        }
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| ErrorKind::InvalidData.into())
    }

    pub fn save(&self, saved: &impl Serialize) -> Result<()> {
        let bytes = serde_json::to_vec(saved).map_err(|_| ErrorKind::InvalidData)?;
        if bytes.len() as u64 > LIMIT {
            return Err(ErrorKind::InvalidData.into());
        }
        let folder = &self.folder;
        let mut file = folder.file(self.new, libc::O_CREAT | libc::O_EXCL | libc::O_WRONLY)?;
        let mut change = || -> io::Result<()> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            let dir = folder.dir.as_raw_fd();
            // SAFETY: dir is held for both names, which are constant C strings.
            if unsafe { libc::renameat(dir, self.new.as_ptr(), dir, self.name.as_ptr()) } != 0 {
                return Err(Error::last_os_error());
            }
            if let Err(error) = folder.dir.sync_all() {
                let _ = self.clear();
                return Err(error);
            }
            Ok(())
        };
        change().inspect_err(|_| {
            let _ = folder.remove(self.new);
        })
    }

    pub fn clear(&self) -> Result<()> {
        self.folder.remove(self.name)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::unix::fs::DirBuilderExt;
    use std::path::PathBuf;

    /// A private folder for one test, which disappears with it.
    pub(crate) struct Room(pub PathBuf);

    impl Room {
        pub fn new(name: &str) -> Self {
            let name = format!("lumo-player-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let mut private = std::fs::DirBuilder::new();
            private.mode(0o700).create(&folder).unwrap();
            Self(folder)
        }

        /// Opened again each time, as by a new start of the program.
        pub fn access(&self) -> Preferences {
            Preferences(Arc::new(Folder::open(&self.0).unwrap()))
        }

        pub fn places(&self) -> [Place; 3] {
            let folder = Arc::new(Folder::open(&self.0).unwrap());
            [MAIN, MUSIC, PHOTOS].map(|names| Place::new(&folder, names).unwrap())
        }
    }

    impl Drop for Room {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn the_logins_do_not_know_of_each_other() {
        let room = Room::new("logins");
        let [main, music, photos] = room.places();
        main.save(&"films").unwrap();
        music.save(&"songs").unwrap();
        // Something is left of a crash.
        std::fs::write(room.0.join("music.new"), "half").unwrap();
        photos.save(&"photos").unwrap();
        drop((main, music, photos));
        let [main, music, photos] = room.places();
        assert!(!room.0.join("music.new").exists());
        assert_eq!(main.read::<String>().unwrap().unwrap(), "films");
        main.clear().unwrap();
        assert_eq!(main.read::<String>().unwrap(), None);
        assert_eq!(music.read::<String>().unwrap().unwrap(), "songs");
        assert_eq!(photos.read::<String>().unwrap().unwrap(), "photos");
        assert!(music.save(&"x".repeat(LIMIT as usize)).is_err());
        assert_eq!(music.read::<String>().unwrap().unwrap(), "songs");
    }
}
