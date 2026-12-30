// SPDX-License-Identifier: GPL-2.0-or-later
//! Puts the image and Home together in a mount namespace of this process and its children.
//!
//! The rest of the TV sees only the empty folder `mnt`. In here it is a tiny tmpfs with
//! `image`, the read-only system, and `disk`, the file system in Home's file:
//!
//! | On the disk | Owner | What |
//! | --- | --- | --- |
//! | `Home` | desktop | The person's files, mounted at `/home/Home` by the session |
//! | `browser/profile` | page view | Settings and site data |
//! | `browser/cookies` | network process | Sign-ins |
//! | `browser/Downloads` | page view, group desktop | The only folder that both can use |
//! | `lost+found` | root | What a repair found without a name, until the next opening |
//!
//! Every other disk of the TV is unmounted in here. Otherwise a USB drive or the Cast
//! receiver's image would stay in use for as long as the desktop is open.
//!
//! If this process dies, the namespace ends with the session's monitor and the kernel
//! releases mounts and loop devices. `close` does it in order and reports a failure.
use crate::browser::{NET_UID, UI_UID};
use crate::disk::{self, Kernel, take};
use crate::session::USER;
use crate::store::Store;
use crate::trouble::Trouble;
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The image's folder in the tmpfs.
pub(crate) const SYSTEM: &str = "image";
/// A monitor that lost its desktop program needs up to three seconds to end everything.
pub(crate) const PATIENCE: Duration = Duration::from_secs(6);
const QUIET: libc::c_ulong = libc::MS_NOSUID | libc::MS_NODEV;
const CLOSED: libc::c_ulong = QUIET | libc::MS_NOEXEC;

pub struct Place {
    base: PathBuf,
    home: File,
}

impl Place {
    /// Only once, in a process with a single thread.
    pub fn make(store: &Store, image: &File, home: File) -> std::result::Result<Self, Trouble> {
        let loops = alone(store, image)?;
        let place = Self {
            base: loops.nodes.clone(),
            home,
        };
        place.fill(&loops)?;
        Ok(place)
    }

    fn fill(&self, loops: &Kernel) -> std::result::Result<(), Trouble> {
        fs::create_dir(self.disk())?;
        let held = take(loops, disk::HOME, &self.home, false, PATIENCE)?;
        let node = text(&loops.node(disk::HOME))?;
        // home/make.py reserves 4% of the blocks. They are for the desktop's own user.
        let options = CString::new(format!("errors=remount-ro,resuid={USER}")).unwrap();
        mount(
            Some(&node),
            &self.disk(),
            Some(c"ext4"),
            CLOSED | libc::MS_NOATIME,
            &options,
        )
        .map_err(|_| Trouble::HomeDamaged)?;
        drop(held);
        for number in [disk::IMAGE, disk::HOME] {
            fs::remove_file(loops.node(number))?;
        }
        folders(&self.disk())?;
        let shut = libc::MS_REMOUNT | libc::MS_RDONLY | CLOSED;
        Ok(mount(None, &self.base, None, shut, c"")?)
    }

    pub fn image(&self) -> PathBuf {
        self.base.join(SYSTEM)
    }

    pub fn disk(&self) -> PathBuf {
        self.base.join("disk")
    }

    /// After the session. Home is on the TV's storage when this returns without an error.
    pub fn close(self) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(2);
        for path in [self.disk(), self.image(), self.base.clone()] {
            loop {
                match unmount(&path, 0) {
                    // The kernel can hold the last files of the session a moment longer.
                    Err(e) if e.raw_os_error() == Some(libc::EBUSY) && Instant::now() < end => {
                        sleep(Duration::from_millis(25));
                    }
                    result => break result?,
                }
            }
        }
        self.home.sync_all()
    }
}

/// The mount namespace with the tmpfs, the nodes of both loop devices and the image. Home
/// isn't on its device yet. `repair` begins like this as well.
pub(crate) fn alone(store: &Store, image: &File) -> std::result::Result<Kernel, Trouble> {
    let base = store.mount_point()?;
    separate()?;
    for path in unwanted(&fs::read("/proc/self/mountinfo")?, store.folder()) {
        // One that lay below another has gone with it.
        match unmount(&path, libc::MNT_DETACH) {
            Err(e) if !matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOENT)) => {
                return Err(e.into());
            }
            _ => {}
        }
    }
    small(&base)?;
    let system = base.join(SYSTEM);
    let loops = Kernel { nodes: base };
    for number in [disk::IMAGE, disk::HOME] {
        node(&loops.node(number), number)?;
    }
    fs::create_dir(&system)?;
    let held = take(&loops, disk::IMAGE, image, true, PATIENCE)?;
    mount(
        Some(&text(&loops.node(disk::IMAGE))?),
        &system,
        Some(c"squashfs"),
        QUIET | libc::MS_RDONLY,
        c"",
    )
    .map_err(|_| Trouble::WrongStamp)?;
    drop(held);
    Ok(loops)
}

/// From now on no mount of this process reaches the rest of the TV.
pub(crate) fn separate() -> Result<()> {
    // SAFETY: a system call without pointers. No other thread shares the mounts.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS) })?;
    let private = libc::MS_PRIVATE | libc::MS_REC;
    mount(None, Path::new("/"), None, private, c"")
}

/// A tmpfs for a few names. Device nodes work in it.
pub(crate) fn small(at: &Path) -> Result<()> {
    mount(
        Some(c"tmpfs"),
        at,
        Some(c"tmpfs"),
        libc::MS_NOSUID | libc::MS_NOEXEC,
        c"mode=755,size=64k,nr_inodes=16",
    )
}

/// A loop device under a new name in one of these.
pub(crate) fn node(at: &Path, number: u32) -> Result<()> {
    device(at, libc::makedev(disk::MAJOR, number))
}

/// A disk with this device number.
pub(crate) fn device(at: &Path, number: libc::dev_t) -> Result<()> {
    let at = text(at)?;
    // SAFETY: a C string that lives through the call.
    check(unsafe { libc::mknod(at.as_ptr(), libc::S_IFBLK | 0o600, number) })
}

/// Where a mount must not stay: everywhere except above the store and in the kernel's own
/// file systems. The latest mounts come first.
fn unwanted(mountinfo: &[u8], store: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = mountinfo
        .split(|&b| b == b'\n')
        .filter_map(|line| line.split(|&b| b == b' ').nth(4))
        .map(plain)
        .filter(|path| {
            !store.starts_with(path)
                && !["/proc", "/dev", "/sys"]
                    .iter()
                    .any(|kept| path.starts_with(kept))
        })
        .collect();
    found.reverse();
    found
}

/// The kernel writes spaces, tabs, line ends and backslashes as three octal digits.
fn plain(name: &[u8]) -> PathBuf {
    let mut out = Vec::with_capacity(name.len());
    let mut at = 0;
    while at < name.len() {
        let digits = name
            .get(at + 1..at + 4)
            .filter(|d| name[at] == b'\\' && d.iter().all(|b| (b'0'..=b'7').contains(b)));
        if let Some(d) = digits {
            let value = d.iter().fold(0u32, |n, b| n * 8 + u32::from(b - b'0'));
            out.push(value as u8);
            at += 4;
        } else {
            out.push(name[at]);
            at += 1;
        }
    }
    PathBuf::from(std::ffi::OsStr::from_bytes(&out))
}

/// Makes the folders of a new disk, or finishes them after a power cut. No program of the
/// desktop runs yet, so nobody can move them meanwhile.
fn folders(disk: &Path) -> std::result::Result<(), Trouble> {
    let disk = File::open(disk)?;
    let browser = folder(&disk, c"browser", (0, 0, 0o755))?;
    folder(&browser, c"profile", (UI_UID, UI_UID, 0o700))?;
    folder(&browser, c"cookies", (NET_UID, NET_UID, 0o700))?;
    folder(&browser, c"Downloads", (UI_UID, USER, 0o2770))?;
    let home = folder(&disk, c"Home", (USER, USER, 0o700))?;
    // An empty place for the browser's Downloads. The session mounts them over it.
    folder(&home, c"Downloads", (USER, USER, 0o700))?;
    // Nothing of this is needed for opening, and what can't be moved stays where it is.
    let _ = recover(&disk, &home, USER);
    Ok(())
}

/// After a repair: files and folders of `user` that have lost their place go to `Recovered`
/// in Home, where a person can see them. The others belong to the browser and stay.
fn recover(disk: &File, home: &File, user: u32) -> Result<()> {
    let inside = |folder: &File| PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd()));
    let mut place = None;
    for entry in fs::read_dir(inside(disk).join("lost+found"))? {
        let entry = entry?;
        // This looks at a link itself.
        if entry.metadata()?.uid() != user {
            continue;
        }
        let place = match &mut place {
            Some(place) => place,
            none => none.insert(
                folder(home, c"Recovered", (user, user, 0o700))
                    .map_err(|_| ErrorKind::AlreadyExists)?,
            ),
        };
        // An earlier repair can have left the same name. Nobody else makes one meanwhile.
        let name = entry.file_name();
        let mut to = inside(place).join(&name);
        let mut number = 1;
        while to.symlink_metadata().is_ok() {
            number += 1;
            to = inside(place).join(format!("{} ({number})", name.display()));
        }
        fs::rename(entry.path(), to)?;
    }
    Ok(())
}

type Ids = (u32, u32, u32);

/// A folder of root is one that isn't finished. Any other owner is a mistake, and nothing
/// here changes a folder that already belongs to somebody.
fn folder(parent: &File, name: &CStr, ids: Ids) -> std::result::Result<File, Trouble> {
    let (uid, gid, mode) = ids;
    let fd = parent.as_raw_fd();
    // SAFETY: a live folder and C string. The new descriptor belongs to `dir` alone.
    let dir = unsafe {
        if libc::mkdirat(fd, name.as_ptr(), 0o700) != 0 {
            let error = Error::last_os_error();
            if error.kind() != ErrorKind::AlreadyExists {
                return Err(error.into());
            }
        }
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let dir = libc::openat(fd, name.as_ptr(), flags);
        if dir < 0 {
            return Err(Trouble::HomeDamaged);
        }
        File::from_raw_fd(dir)
    };
    let m = dir.metadata()?;
    if (m.uid(), m.gid()) != (uid, gid) {
        if (m.uid(), m.gid()) != (0, 0) {
            return Err(Trouble::HomeDamaged);
        }
        // SAFETY: the open folder that was just checked.
        check(unsafe { libc::fchown(dir.as_raw_fd(), uid, gid) })?;
    }
    if m.mode() & 0o7777 != mode {
        // SAFETY: as above.
        check(unsafe { libc::fchmod(dir.as_raw_fd(), mode) })?;
    }
    Ok(dir)
}

fn check(n: i32) -> Result<()> {
    if n < 0 {
        Err(Error::last_os_error())
    } else {
        Ok(())
    }
}

pub(crate) fn text(path: &Path) -> Result<CString> {
    Ok(CString::new(path.as_os_str().as_bytes())?)
}

pub(crate) fn mount(
    source: Option<&CStr>,
    at: &Path,
    kind: Option<&CStr>,
    flags: libc::c_ulong,
    options: &CStr,
) -> Result<()> {
    let at = text(at)?;
    let pointer = |text: Option<&CStr>| text.map_or(std::ptr::null(), CStr::as_ptr);
    // SAFETY: C strings that live through the call, or null where Linux ignores them.
    check(unsafe {
        libc::mount(
            pointer(source),
            at.as_ptr(),
            pointer(kind),
            flags,
            options.as_ptr().cast(),
        )
    })
}

pub(crate) fn unmount(at: &Path, flags: i32) -> Result<()> {
    let at = text(at)?;
    // SAFETY: a C string that lives through the call.
    check(unsafe { libc::umount2(at.as_ptr(), flags) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::Folder;

    #[test]
    fn what_a_repair_found_comes_back_into_home() {
        let folder = Folder::new("recover");
        let (lost, home) = (folder.0.join("lost+found"), folder.0.join("Home"));
        for path in [&lost, &home, &lost.join("#17")] {
            fs::create_dir(path).unwrap();
        }
        let open = |path: &Path| File::open(path).unwrap();
        // SAFETY: this only reads the calling identity.
        let user = unsafe { libc::geteuid() };
        let run = |user| recover(&open(&folder.0), &open(&home), user).unwrap();

        fs::write(lost.join("#17/a"), "in a folder").unwrap();
        fs::write(lost.join("#18"), "a letter").unwrap();
        run(user + 1);
        assert!(
            !home.join("Recovered").exists(),
            "all of it belongs to others"
        );
        run(user);
        fs::write(lost.join("#18"), "from the next repair").unwrap();
        run(user);
        let read = |name: &str| fs::read_to_string(home.join("Recovered").join(name)).unwrap();
        assert_eq!(read("#17/a"), "in a folder");
        assert_eq!(read("#18"), "a letter");
        assert_eq!(read("#18 (2)"), "from the next repair");
        assert_eq!(fs::read_dir(&lost).unwrap().count(), 0);
    }

    #[test]
    fn keep_only_what_the_store_needs() {
        let info = b"1 0 0:1 / / rw - rootfs rootfs rw\n\
            2 1 0:3 / /proc rw - proc proc rw\n\
            3 1 0:5 / /dev/pts rw - devpts devpts rw\n\
            4 1 179:9 / /data rw,noatime - ext4 /dev/block/x rw\n\
            5 4 7:0 / /data/lumo-extras/cast rw - squashfs /dev/block/loop0 ro\n\
            6 4 8:1 / /data/usb/My\\040Films ro - vfat sda1 ro\n\
            7 1 0:9 / /database rw - tmpfs tmpfs rw\n\
            8 1 0:9 / /tmp rw - tmpfs tmpfs rw\n";
        let found = unwanted(info, Path::new("/data/lumo-extras/desktop"));
        let names = [
            "/tmp",
            "/database",
            "/data/usb/My Films",
            "/data/lumo-extras/cast",
        ];
        assert_eq!(found, names.map(PathBuf::from));
        assert_eq!(plain(b"a\\134b\\0"), PathBuf::from("a\\b\\0"));
    }

    #[test]
    fn a_folder_of_somebody_else_stays_as_it_is() {
        let folder_ = crate::store::tests::Folder::new("folders");
        let disk = File::open(&folder_.0).unwrap();
        let m = disk.metadata().unwrap();
        let mine = (m.uid(), m.gid());
        let made = folder(&disk, c"Home", (mine.0, mine.1, 0o700)).unwrap();
        assert_eq!(made.metadata().unwrap().mode() & 0o7777, 0o700);
        // Again, and with another mode. Then with another owner, a file and a link.
        assert!(folder(&disk, c"Home", (mine.0, mine.1, 0o750)).is_ok());
        assert_eq!(made.metadata().unwrap().mode() & 0o7777, 0o750);
        if mine != (0, 0) {
            let found = folder(&disk, c"Home", (mine.0 + 1, mine.1, 0o700));
            assert!(matches!(found, Err(Trouble::HomeDamaged)));
        }
        File::create(folder_.0.join("file")).unwrap();
        std::os::unix::fs::symlink("Home", folder_.0.join("link")).unwrap();
        for name in [c"file", c"link"] {
            let found = folder(&disk, name, (mine.0, mine.1, 0o700));
            assert!(matches!(found, Err(Trouble::HomeDamaged)));
        }
    }
}
