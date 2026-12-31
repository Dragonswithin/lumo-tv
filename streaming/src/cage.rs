// SPDX-License-Identifier: GPL-2.0-or-later
//! What the processes of `lumo-streaming` may see and do: the mounts of the program and of the
//! screen helper, the folders that stay covered, and how each gives up its rights. The program is one of
//! `program`: the browser of the TV, Cobalt or Netflix's. All get the same, and Netflix's a little more.
//!
//! The program and the libraries of the original that it needs are read where the original has them,
//! see `lumo_line::streaming`. Nothing of them is copied.
//!
//! What the program may send is not decided here. The base's packet filter does that by its user,
//! see `net/src/going.rs`.

use crate::netflix;
use crate::program::{Files, Program};
use crate::shared::image;
use lumo_line::streaming::{self, IMAGE_AT};
use std::ffi::CString;
use std::fs::{self, DirBuilder, File};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown, symlink};
use std::path::Path;
use std::ptr::null;

/// What the program may open: the empty and random devices and the graphics chip.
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
/// Where the libraries of the original appear.
pub const STOCK: &str = "/system/stock";
/// The folders of the root that the program keeps. All but `/lib`, `/proc` and `/sys` are new and in
/// memory by then, see `shut_in`, and `/proc` is that of its own processes.
const SEEN: [&str; 7] = ["/lib", "/system", "/dev", "/tmp", "/data", "/proc", "/sys"];

/// Build what the program sees of the TV.
pub fn shut_in(folder: &str, program: Program) -> Result<()> {
    let numbers = DEVICES.map(|name| fs::metadata(format!("/dev/{name}")).map(|it| it.rdev()));
    let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
    let own = quiet | libc::MS_NODEV;
    let seen = libc::MS_NOSUID | libc::MS_NODEV;
    // FOLDER can be in one of the places that get covered, so it is taken hold of first.
    let kept = File::open(folder)?;
    let home = format!("{folder}/{}", program.kept());
    let user = program.user();
    if !fs::exists(&home)? {
        DirBuilder::new().mode(0o700).create(&home)?;
        chown(&home, Some(user), Some(user))?;
    }
    let home = File::open(home)?;
    // The new `/system` hides the original, so these are taken hold of too.
    let original = Path::new(streaming::original());
    let mut libraries = Vec::new();
    for name in program.libraries() {
        libraries.push((name, File::open(original.join("lib").join(name))?));
    }
    let files = match program.files() {
        Files::Folder(name) => Some(File::open(original.join(name))?),
        Files::Image(_) => None,
    };
    let more = match program {
        Program::Netflix => Some(netflix::Held::take()?),
        Program::Browser | Program::Cobalt => None,
    };
    // By its path: `/proc/self/exe` is the file in the TV's own view, which cannot be shown in this one.
    let myself = File::open(std::env::current_exe()?)?;
    let kept = format!("/proc/self/fd/{}", kept.as_raw_fd());
    // Of the system partition only what is put here. `/etc` leads to `/system/etc`.
    mount("tmpfs", "/system", "tmpfs", seen, "size=64k,mode=755")?;
    for name in [HERE, STOCK, "/system/bin", program.place(), "/system/etc"] {
        fs::create_dir(name)?;
    }
    read_only(&kept, HERE)?;
    for (name, library) in &libraries {
        let at = format!("{STOCK}/{name}");
        File::create(&at)?;
        read_only(&format!("/proc/self/fd/{}", library.as_raw_fd()), &at)?;
    }
    // Before `/data` and `/dev` are covered. Cast, which needs the one loop device too, rests.
    match (program.files(), &files) {
        (Files::Image(image), _) => image::open(Path::new(image), program.place(), IMAGE_AT)?,
        (Files::Folder(_), Some(files)) => {
            read_only(
                &format!("/proc/self/fd/{}", files.as_raw_fd()),
                program.place(),
            )?;
        }
        (Files::Folder(_), None) => return Err(ErrorKind::NotFound.into()),
    }
    for name in program.replaced() {
        let own = format!("{HERE}/oem/{name}");
        read_only(&own, &format!("{}/{name}", program.place()))?;
    }
    mount("tmpfs", "/dev", "tmpfs", quiet, "size=64k,mode=755")?;
    for (name, number) in DEVICES.iter().zip(numbers) {
        match number {
            Ok(number) => device(&format!("/dev/{name}"), number, user)?,
            Err(error) => eprintln!("lumo-streaming: no /dev/{name}: {error}"),
        }
    }
    symlink("/proc/self/fd", "/dev/fd")?;
    fs::create_dir("/dev/shm")?;
    let shared = quiet | libc::MS_NODEV;
    // The browser's processes pass pictures on through this memory, 8 MB for one that fills the screen.
    // When it is full, the next one ends the page with a bus error, as NFL's did with 64 MB. This is a
    // limit and takes nothing by itself: it leaves room for about 30 of them in the TV's 1.2 GB.
    mount("tmpfs", "/dev/shm", "tmpfs", shared, "size=256m,mode=1777")?;
    mount("tmpfs", "/tmp", "tmpfs", own, "size=16m,mode=1777")?;
    mount("tmpfs", "/data", "tmpfs", own, "size=100m,mode=755")?;
    let at = program.home();
    fs::create_dir_all(at)?;
    // What a service keeps stays from one visit to the next. Nothing there can be run.
    let home = format!("/proc/self/fd/{}", home.as_raw_fd());
    mount(&home, at, "", libc::MS_BIND, "")?;
    let flags = libc::MS_BIND | libc::MS_REMOUNT | quiet | libc::MS_NODEV;
    mount("", at, "", flags, "")?;
    match more {
        Some(more) => more.show(user, &format!("/proc/self/fd/{}", myself.as_raw_fd())),
        None => Ok(()),
    }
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
    cover_the_rest_but(&[])
}

/// The same, but for some that the cage has made new.
pub fn cover_the_rest_but(more: &[&str]) -> Result<()> {
    let flags = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    for entry in fs::read_dir("/")? {
        let entry = entry?;
        let path = entry.path();
        let name = path.to_str().ok_or(ErrorKind::InvalidData)?;
        if entry.file_type()?.is_dir() && !SEEN.contains(&name) && !more.contains(&name) {
            mount("tmpfs", name, "tmpfs", flags, "size=4k,mode=755")?;
        }
    }
    Ok(())
}

/// The helper gets no network, only the screen, and no rights. `user` is that of the program.
pub fn screen_space(number: u64, user: u32, browsers: [libc::c_int; 4]) -> Result<()> {
    // SAFETY: the call only changes what this process sees.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWNET) })?;
    let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
    mount("tmpfs", "/dev", "tmpfs", quiet, "size=64k,mode=755")?;
    device(&format!("/dev/{SCREEN_DEVICE}"), number, user)?;
    // SAFETY: the helper has no use for the browser's files. Those that are not open stay so.
    for file in browsers {
        unsafe { libc::close(file) };
    }
    // It does not end with the launcher, but with its connection, so that it hides the layer first.
    change_user(user)
}

pub fn give_up_rights(user: u32) -> Result<()> {
    fs::write("/proc/self/oom_score_adj", GO_FIRST)?;
    change_user(user)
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
