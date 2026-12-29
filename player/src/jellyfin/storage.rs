// SPDX-License-Identifier: GPL-2.0-or-later
//! A login belongs to one copy of Player. No pending codes on disk.
use super::{Active, Client, Jellyfin, RootCertStore, Session, id, text};
use lumo_line::reset::pending;
use serde::{Deserialize, Serialize};
use std::ffi::CStr;
use std::fs::File;
use std::io::{self, Error, ErrorKind, Read, Result, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Arc;

const LOGIN: &CStr = c"session.json";
const NEW: &CStr = c"session.new";
const LIMIT: u64 = 4096;

fn denied() -> Error {
    ErrorKind::PermissionDenied.into()
}

/// Check the Base marker while the starter can still read it. Open the
/// login only after giving up privileges and entering Player's folder.
pub struct Allowed(());

impl Allowed {
    pub fn after_reset(base: &Path) -> Result<Self> {
        if pending(base)? {
            return Err(denied());
        }
        Ok(Self(()))
    }

    pub fn saved(self, folder: &Path, roots: Arc<RootCertStore>) -> Result<Jellyfin> {
        let storage = Storage::open(folder)?;
        let mut app = if let Some(saved) = storage.read()? {
            let active = saved.restore(&roots)?;
            let mut app = Jellyfin::new(saved.device, roots);
            app.session = Session::Active(active);
            app
        } else {
            Jellyfin::new(random_id()?, roots)
        };
        app.storage = Some(storage);
        Ok(app)
    }
}

// Each new login can be forgotten without leaving a device identifier.
pub(super) fn random_id() -> Result<String> {
    let mut bytes = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(format!("{:032x}", u128::from_le_bytes(bytes)))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Saved {
    pub address: String,
    pub server: String,
    pub name: String,
    pub device: String,
    pub user_id: String,
    pub user: String,
    pub token: String,
}

impl Saved {
    fn restore(&self, roots: &Arc<RootCertStore>) -> Result<Active> {
        for value in [&self.server, &self.user_id, &self.device, &self.token] {
            id(value).map_err(|_| denied())?;
        }
        for value in [&self.name, &self.user] {
            if text(&value.as_str().into(), 64).as_ref() != Some(value) {
                return Err(denied());
            }
        }
        let client = Client::new(&self.address, &self.device, roots.clone())?;
        if client.address() != self.address {
            return Err(denied());
        }
        Ok(Active {
            name: self.name.clone(),
            user: self.user.clone(),
            user_id: self.user_id.clone(),
            client: client.clone().signed(&self.token)?,
            check: Some((client, self.server.clone())),
            opened: None,
            playing: None,
        })
    }
}

pub(super) struct Storage {
    dir: File,
    owner: u32,
}

impl Storage {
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
        let store = Self { dir, owner };
        // A crash during a save must never turn a temporary file into a login.
        store.remove(NEW)?;
        Ok(store)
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

    fn read(&self) -> Result<Option<Saved>> {
        let file = match self.file(LOGIN, libc::O_RDONLY) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        let meta = file.metadata()?;
        if !meta.is_file()
            || meta.uid() != self.owner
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

    pub fn save(&self, saved: &Saved) -> Result<()> {
        let bytes = serde_json::to_vec(saved).map_err(|_| ErrorKind::InvalidData)?;
        if bytes.len() as u64 > LIMIT {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut file = self.file(NEW, libc::O_CREAT | libc::O_EXCL | libc::O_WRONLY)?;
        let mut change = || -> io::Result<()> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            let dir = self.dir.as_raw_fd();
            // SAFETY: dir is held for both names, which are constant C strings.
            if unsafe { libc::renameat(dir, NEW.as_ptr(), dir, LOGIN.as_ptr()) } != 0 {
                return Err(Error::last_os_error());
            }
            if let Err(error) = self.dir.sync_all() {
                let _ = self.clear();
                return Err(error);
            }
            Ok(())
        };
        change().inspect_err(|_| {
            let _ = self.remove(NEW);
        })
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

    pub fn clear(&self) -> Result<()> {
        self.remove(LOGIN)
    }
}

#[test]
fn a_saved_name_opens_again_however_the_server_wrote_it() {
    use std::os::unix::fs::DirBuilderExt;
    let folder = std::env::temp_dir().join(format!("lumo-player-names-{}", std::process::id()));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&folder)
        .unwrap();
    let long = format!("{} at the harbor", "x".repeat(63));
    for name in [long.as_str(), "Films \u{200b}", "\u{feff} Films"] {
        let key = "a".repeat(32);
        let saved = Saved {
            address: "http://127.0.0.1:8096".into(),
            server: key.clone(),
            name: text(&name.into(), 64).unwrap(),
            device: key.clone(),
            user_id: key.clone(),
            user: "Viewer".into(),
            token: key,
        };
        Storage::open(&folder).unwrap().save(&saved).unwrap();
        let opened = Allowed(()).saved(&folder, RootCertStore::empty().into());
        assert!(opened.is_ok(), "{name:?}");
    }
    std::fs::remove_dir_all(folder).unwrap();
}
