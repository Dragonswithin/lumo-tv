// SPDX-License-Identifier: GPL-2.0-or-later
//! What the processes of `lumo-streaming` may see and do: the mounts of the browser and of the
//! screen helper, the folders that stay covered, and how each gives up its rights.
//!
//! The browser and the libraries of the original that it needs are read where the original has them,
//! see `lumo_line::streaming`. Nothing of them is copied.
//!
//! What the browser may send is not decided here. The base's packet filter does that by its user,
//! see `net/src/going.rs`.

use crate::shared::image;
use lumo_line::streaming::{self, IMAGE, IMAGE_AT, LIBRARIES};
use std::ffi::CString;
use std::fs::{self, DirBuilder, File};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown, symlink};
use std::path::Path;
use std::ptr::null;

/// The browser's own user, with its own rules in the packet filter.
const USER: u32 = 26203;
/// What the browser may open: the empty and random devices and the graphics chip.
const DEVICES: [&str; 6] = ["null", "zero", "full", "random", "urandom", "mali"];
/// The one device of the helper that shows the pictures.
pub const SCREEN_DEVICE: &str = "hidtv2dge";
/// Who answers the pages. Its replies have to reach the browser, so it must be a user that
/// `net/src/going.rs` has no rule for: not the browser's own, and not that of websites (26204).
pub const ANSWERING: u32 = 26205;
/// The first to go when memory runs out, so that the TV itself goes on.
const GO_FIRST: &str = "800";
/// Where FOLDER appears. It is inside the new `/system`, so no folder has to exist for it.
pub const HERE: &str = "/system/stream";
pub const HOME: &str = "/data/chromium";
/// Where the libraries of the original appear.
pub const STOCK: &str = "/system/stock";
/// Where the browser looks for its own files.
pub const BROWSER: &str = "/system/bin/chromium";
/// The maker's libraries in the browser's image that Lumo's own stand in for. The browser looks
/// beside itself first (its RPATH is `$ORIGIN`), so Lumo's are laid over these names.
const REPLACED: [&str; 6] = [
    "libchromium_avsettings_1.0.so",
    "libchromium_graphics_1.0.so",
    "libchromium_media_1.0.so",
    "libchromium_platform_1.0.so",
    "libchromium_sys_info_1.0.so",
    "libfairplay_cdm_base.so",
];
/// The folders of the root that the browser keeps. All but `/lib`, `/proc` and `/sys` are new and in
/// memory by then, see `shut_in`, and `/proc` is that of its own processes.
const SEEN: [&str; 7] = ["/lib", "/system", "/dev", "/tmp", "/data", "/proc", "/sys"];

/// Build what the browser sees of the TV.
pub fn shut_in(folder: &str) -> Result<()> {
    let numbers = DEVICES.map(|name| fs::metadata(format!("/dev/{name}")).map(|it| it.rdev()));
    let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
    let own = quiet | libc::MS_NODEV;
    let seen = libc::MS_NOSUID | libc::MS_NODEV;
    // FOLDER can be in one of the places that get covered, so it is taken hold of first.
    let kept = File::open(folder)?;
    let home = format!("{folder}/home");
    if !fs::exists(&home)? {
        DirBuilder::new().mode(0o700).create(&home)?;
        chown(&home, Some(USER), Some(USER))?;
    }
    let home = File::open(home)?;
    // The new `/system` hides the original, so these are taken hold of too.
    let lib = Path::new(streaming::original()).join("lib");
    let libraries = LIBRARIES.map(|name| File::open(lib.join(name)));
    let kept = format!("/proc/self/fd/{}", kept.as_raw_fd());
    // Of the system partition only what is put here. `/etc` leads to `/system/etc`.
    mount("tmpfs", "/system", "tmpfs", seen, "size=64k,mode=755")?;
    for name in [HERE, STOCK, "/system/bin", BROWSER, "/system/etc"] {
        fs::create_dir(name)?;
    }
    read_only(&kept, HERE)?;
    for (name, library) in LIBRARIES.iter().zip(libraries) {
        let at = format!("{STOCK}/{name}");
        File::create(&at)?;
        // It has to stay open until it is mounted, so it has a name of its own.
        let library = library?;
        read_only(&format!("/proc/self/fd/{}", library.as_raw_fd()), &at)?;
    }
    // Before `/data` and `/dev` are covered. Cast, which needs the one loop device too, rests.
    image::open(Path::new(IMAGE), BROWSER, IMAGE_AT)?;
    for name in REPLACED {
        read_only(&format!("{HERE}/oem/{name}"), &format!("{BROWSER}/{name}"))?;
    }
    mount("tmpfs", "/dev", "tmpfs", quiet, "size=64k,mode=755")?;
    for (name, number) in DEVICES.iter().zip(numbers) {
        match number {
            Ok(number) => device(&format!("/dev/{name}"), number, USER)?,
            Err(error) => eprintln!("lumo-streaming: no /dev/{name}: {error}"),
        }
    }
    symlink("/proc/self/fd", "/dev/fd")?;
    fs::create_dir("/dev/shm")?;
    let shared = quiet | libc::MS_NODEV;
    mount("tmpfs", "/dev/shm", "tmpfs", shared, "size=64m,mode=1777")?;
    mount("tmpfs", "/tmp", "tmpfs", own, "size=16m,mode=1777")?;
    mount("tmpfs", "/data", "tmpfs", own, "size=100m,mode=755")?;
    fs::create_dir(HOME)?;
    // What a service keeps stays from one visit to the next. Nothing there can be run.
    let home = format!("/proc/self/fd/{}", home.as_raw_fd());
    mount(&home, HOME, "", libc::MS_BIND, "")?;
    let flags = libc::MS_BIND | libc::MS_REMOUNT | quiet | libc::MS_NODEV;
    mount("", HOME, "", flags, "")
}

pub fn read_only(what: &str, at: &str) -> Result<()> {
    mount(what, at, "", libc::MS_BIND, "")?;
    let flags =
        libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV;
    mount("", at, "", flags, "")
}

/// Cover every other folder of the root with an empty one, `/protected`, `/factory` and `/cache`
/// among them. It goes by what is there and not by a list of secrets, so a new folder is covered
/// too. The files of the root itself stay: they are those of the locked boot image. A root of its own
/// would be tighter, but this kernel does not bind a folder of the boot's memory to another place.
pub fn cover_the_rest() -> Result<()> {
    let flags = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    for entry in fs::read_dir("/")? {
        let entry = entry?;
        let path = entry.path();
        let name = path.to_str().ok_or(ErrorKind::InvalidData)?;
        if entry.file_type()?.is_dir() && !SEEN.contains(&name) {
            mount("tmpfs", name, "tmpfs", flags, "size=4k,mode=755")?;
        }
    }
    Ok(())
}

/// The helper gets no network, only the screen, and no rights.
pub fn screen_space(number: u64, browsers: [libc::c_int; 4]) -> Result<()> {
    // SAFETY: the call only changes what this process sees.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWNET) })?;
    let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
    mount("tmpfs", "/dev", "tmpfs", quiet, "size=64k,mode=755")?;
    device(&format!("/dev/{SCREEN_DEVICE}"), number, USER)?;
    // SAFETY: the helper has no use for the browser's files. Those that are not open stay so.
    for file in browsers {
        unsafe { libc::close(file) };
    }
    // It does not end with the launcher, but with its connection, so that it hides the layer first.
    drop_rights()
}

pub fn give_up_rights() -> Result<()> {
    fs::write("/proc/self/oom_score_adj", GO_FIRST)?;
    drop_rights()
}

pub fn drop_rights() -> Result<()> {
    change_user(USER)
}

/// The kernel forgets `end_with_parent` with a change of the user, so that comes after.
pub fn change_user(user: u32) -> Result<()> {
    // SAFETY: these calls only take rights away from this process.
    unsafe {
        check(libc::setgroups(0, null()))?;
        check(libc::setgid(user))?;
        check(libc::setuid(user))?;
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))
    }
}

pub fn end_with_parent() -> Result<()> {
    // SAFETY: the call changes one number of this process.
    check(unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) })
}

pub fn device(path: &str, number: u64, user: u32) -> Result<()> {
    let name = CString::new(path)?;
    // SAFETY: the name ends with a 0.
    check(unsafe { libc::mknod(name.as_ptr(), libc::S_IFCHR | 0o600, number as _) })?;
    chown(path, Some(user), Some(user))
}

pub fn mount(what: &str, at: &str, kind: &str, flags: libc::c_ulong, options: &str) -> Result<()> {
    let [source, target, kind, options] = [what, at, kind, options].map(CString::new);
    let (source, target, kind, options) = (source?, target?, kind?, options?);
    // SAFETY: all four texts end with a 0 and live until the call is over.
    let result = unsafe {
        libc::mount(
            source.as_ptr(),
            target.as_ptr(),
            kind.as_ptr(),
            flags,
            options.as_ptr().cast(),
        )
    };
    check(result).map_err(|error| Error::new(error.kind(), format!("{what} at {at}: {error}")))
}

pub fn check(result: libc::c_int) -> Result<()> {
    if result < 0 {
        Err(Error::last_os_error())
    } else {
        Ok(())
    }
}
