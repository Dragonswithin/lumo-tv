// SPDX-License-Identifier: GPL-2.0-or-later
//! The folder of the installed desktop, `FOLDER`. Only root may enter it.
//!
//! - `installed` is the stamp: interface number, size and SHA-256 of the image.
//! - `<SHA-256>.squashfs` is the image. An update adds a second one and then replaces the
//!   stamp with one rename, so a power cut leaves the old desktop or the new one. `versions`
//!   does that and keeps the way back in `before`.
//! - `home.ext4` holds the person's files, see `home`.
//! - `health` counts how the visits went, see `health`.
//! - `swap.0` and so on are a paused desktop that had to leave the memory, see `session::away`.
//! - `mnt` is the empty mount point of `place`.
//!
//! Opening compares owner, size and stamp. It doesn't read 200 MB each time. The full
//! check belongs to `install`. `Store` holds a lock on the folder while it lives.
//! The lock ends with the process, also after a crash. `look` reads without it.
use crate::session::away;
use crate::trouble::Trouble;
pub use lumo_line::desktop::FOLDER;
use lumo_line::desktop::STAMP;
use std::fs::{self, File, Metadata};
use std::io::{ErrorKind, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// What the image and this program expect of each other: the helper's channel, the names
/// of its programs and the folders that get mounted over. Raise it with any of them.
pub const INTERFACE: u32 = 2;

mod versions;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stamp {
    pub interface: u32,
    pub bytes: u64,
    pub sha256: String,
}

impl Stamp {
    /// Exactly the three lines of `text`. Anything else is no stamp of ours.
    pub fn read(text: &str) -> Option<Self> {
        let mut lines = text.strip_suffix('\n')?.split('\n');
        let mut field = |name: &str| lines.next()?.strip_prefix(name)?.strip_prefix(' ');
        let interface = field("interface")?.parse::<u32>().ok()?;
        let bytes = field("bytes")?.parse::<u64>().ok()?;
        let sha256 = field("sha256")?.to_owned();
        let stamp = Self {
            interface,
            bytes,
            sha256,
        };
        (stamp.sha256.len() == 64
            && stamp
                .sha256
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && stamp.text() == text)
            .then_some(stamp)
    }

    pub fn text(&self) -> String {
        format!(
            "interface {}\nbytes {}\nsha256 {}\n",
            self.interface, self.bytes, self.sha256
        )
    }

    pub fn image(&self) -> String {
        format!("{}.squashfs", self.sha256)
    }
}

/// Nobody but the owner of this process can have put it there or can change it.
pub(crate) fn own(m: &Metadata) -> bool {
    // SAFETY: this only reads the calling identity.
    m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o022 == 0
}

/// The folder and the one above it are there and are ours.
fn ours(folder: &Path) -> Result<(), Trouble> {
    let parent = folder.parent().ok_or(Trouble::WrongStamp)?;
    for path in [parent, folder] {
        match path.symlink_metadata() {
            Ok(m) if m.is_dir() && own(&m) => {}
            Ok(_) => return Err(Trouble::WrongStamp),
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(Trouble::NotInstalled),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

#[derive(Debug)]
pub struct Store {
    folder: PathBuf,
    /// None only within `look`.
    _lease: Option<File>,
}

impl Store {
    pub fn open(folder: &Path) -> Result<Self, Trouble> {
        ours(folder)?;
        let lease = File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(folder)?;
        // SAFETY: the open folder belongs to this call. Never wait for another program.
        if unsafe { libc::flock(lease.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(Trouble::InUse);
        }
        away::clear(folder)?;
        Ok(Self {
            folder: folder.to_owned(),
            _lease: Some(lease),
        })
    }

    /// The stamp and its image, or why that can't open. This has no lock, so it works beside an
    /// open desktop and never keeps one from opening. An installation can change both meanwhile.
    pub fn look(folder: &Path) -> Result<(Stamp, Result<File, Trouble>), Trouble> {
        ours(folder)?;
        let store = Self {
            folder: folder.to_owned(),
            _lease: None,
        };
        let stamp = store.stamp(STAMP)?.ok_or(Trouble::NotInstalled)?;
        let image = store.image_of(&stamp);
        Ok((stamp, image))
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The image that the stamp names, open for reading only.
    pub fn image(&self) -> Result<File, Trouble> {
        let stamp = self.stamp(STAMP)?.ok_or(Trouble::NotInstalled)?;
        self.image_of(&stamp)
    }

    fn image_of(&self, stamp: &Stamp) -> Result<File, Trouble> {
        if stamp.interface != INTERFACE {
            return Err(Trouble::OtherVersion);
        }
        let image = self.file(&stamp.image()).map_err(|_| Trouble::WrongStamp)?;
        if image.metadata()?.len() != stamp.bytes {
            return Err(Trouble::WrongStamp);
        }
        Ok(image)
    }

    /// None if there is no such file. One with something else in it is an error.
    fn stamp(&self, name: &str) -> Result<Option<Stamp>, Trouble> {
        let mut text = String::new();
        // The limit is far above a real stamp. A longer file fails the comparison.
        match self.file(name) {
            Ok(file) => file.take(512).read_to_string(&mut text),
            Err(Trouble::Other(e)) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        }
        .map_err(|_| Trouble::WrongStamp)?;
        Stamp::read(&text).map(Some).ok_or(Trouble::WrongStamp)
    }

    fn file(&self, name: &str) -> Result<File, Trouble> {
        let file = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(self.folder.join(name))?;
        let m = file.metadata()?;
        if !m.is_file() || !own(&m) {
            return Err(Trouble::WrongStamp);
        }
        Ok(file)
    }

    /// The empty folder where `place` mounts. Nothing outside its namespace ever sees more.
    pub fn mount_point(&self) -> Result<PathBuf, Trouble> {
        let path = self.folder.join("mnt");
        match fs::create_dir(&path) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        let m = path.symlink_metadata()?;
        if !m.is_dir() || !own(&m) || fs::read_dir(&path)?.next().is_some() {
            return Err(Trouble::WrongStamp);
        }
        Ok(path)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    /// A folder below TMPDIR that goes with the test.
    pub(crate) struct Folder(pub PathBuf);
    impl Folder {
        pub(crate) fn new(name: &str) -> Self {
            let parent = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
            let path = parent.join("desktop");
            fs::create_dir_all(&path).unwrap();
            for path in [&parent, &path] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            }
            Self(path)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(self.0.parent().unwrap());
        }
    }

    fn installed(name: &str) -> (Folder, Stamp) {
        let folder = Folder::new(name);
        let stamp = Stamp {
            interface: INTERFACE,
            bytes: 9,
            sha256: "0123456789abcdef".repeat(4),
        };
        fs::write(folder.0.join(stamp.image()), "the image").unwrap();
        fs::write(folder.0.join(STAMP), stamp.text()).unwrap();
        (folder, stamp)
    }

    #[test]
    fn the_stamp_names_the_image() {
        let (folder, _) = installed("stamp");
        let store = Store::open(&folder.0).unwrap();
        let mut text = String::new();
        store.image().unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "the image");
        assert_eq!(store.mount_point().unwrap(), store.mount_point().unwrap());
        fs::write(folder.0.join("mnt/left"), "").unwrap();
        assert!(matches!(store.mount_point(), Err(Trouble::WrongStamp)));
    }

    #[test]
    fn a_wrong_stamp_never_opens() {
        let (folder, stamp) = installed("wrong");
        let store = Store::open(&folder.0).unwrap();
        let right = stamp.text();
        for text in [
            String::new(),
            right.replace("interface ", "interface 0"),
            right.replace("bytes 9", "bytes 10"),
            right.replace("bytes 9", "bytes 09"),
            right.replace("sha256 0", "sha256 1"),
            right.replace("sha256 0123", "sha256 ../a"),
            right.replace("abcdef", "ABCDEF"),
            right.trim_end().to_owned(),
            format!("{right}more\n"),
            "x".repeat(4096),
        ] {
            fs::write(folder.0.join(STAMP), &text).unwrap();
            let found = store.image();
            assert!(matches!(found, Err(Trouble::WrongStamp)), "{text:?}");
        }
        let mut other = stamp.clone();
        other.interface += 1;
        fs::write(folder.0.join(STAMP), other.text()).unwrap();
        assert!(matches!(store.image(), Err(Trouble::OtherVersion)));
        fs::write(folder.0.join(STAMP), &right).unwrap();
        assert!(store.image().is_ok());

        // A cut transfer, a link and a file that others can write are no image.
        let image = folder.0.join(stamp.image());
        fs::write(&image, "the ima").unwrap();
        assert!(matches!(store.image(), Err(Trouble::WrongStamp)));
        fs::rename(&image, folder.0.join("elsewhere")).unwrap();
        assert!(matches!(store.image(), Err(Trouble::WrongStamp)));
        fs::write(folder.0.join("elsewhere"), "the image").unwrap();
        symlink("elsewhere", &image).unwrap();
        assert!(matches!(store.image(), Err(Trouble::WrongStamp)));
        fs::remove_file(&image).unwrap();
        fs::write(&image, "the image").unwrap();
        fs::set_permissions(&image, fs::Permissions::from_mode(0o666)).unwrap();
        assert!(matches!(store.image(), Err(Trouble::WrongStamp)));
    }

    #[test]
    fn an_absent_desktop_is_no_damage() {
        let folder = Folder::new("absent");
        let store = Store::open(&folder.0).unwrap();
        assert!(matches!(store.image(), Err(Trouble::NotInstalled)));
        let none = folder.0.join("none");
        assert!(matches!(Store::open(&none), Err(Trouble::NotInstalled)));
        symlink(&folder.0, &none).unwrap();
        assert!(matches!(Store::open(&none), Err(Trouble::WrongStamp)));
    }

    #[test]
    fn one_desktop_at_a_time() {
        let (folder, _) = installed("lease");
        let first = Store::open(&folder.0).unwrap();
        assert!(matches!(Store::open(&folder.0), Err(Trouble::InUse)));
        drop(first);
        assert!(Store::open(&folder.0).is_ok());
    }
}
