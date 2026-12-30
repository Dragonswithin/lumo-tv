// SPDX-License-Identifier: GPL-2.0-or-later
//! What a tab's first process does before the engine's launcher takes its place: it checks
//! that it is in the tab's groups, leaves the TV's network for an empty one and builds a
//! small `/data` that has only the parts of the browser. `engine` starts it as root from
//! `lumo-desktop` itself, with `MODE` as its first argument.
//!
//! For the start page it also turns the loopback of the empty network on, listens on `PORT`
//! there and hands that socket over. So the port is taken before any program of a page runs,
//! and none of them ever has the listener.
//!
//! Everything a page could reach is decided here. No program of the desktop and no page
//! runs yet. Whatever fails ends the process, and the tab says that it could not start.
use super::{MODE, NET_UID, PORT, START, UI_UID, WAY_OUT, check, page};
use crate::session::TAB_NAMES;
use std::ffi::CStr;
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::net::{Ipv4Addr, TcpListener};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, RawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

const LAUNCH: &str = "/data/lumo-extras/web/launch";
const PRIVATE: libc::c_ulong = libc::MS_NODEV | libc::MS_NOSUID | libc::MS_NOEXEC;

fn enrolled(groups: &str) -> bool {
    groups
        .lines()
        .any(|line| line.ends_with(":freezer:/lumo-desktop"))
        && groups.lines().any(|line| {
            TAB_NAMES
                .iter()
                .any(|slot| line.ends_with(&format!(":memory:/lumo-desktop/browser/{slot}")))
        })
}

fn mount(source: &CStr, at: &CStr, flags: libc::c_ulong, options: &CStr) -> Result<()> {
    // SAFETY: four live C strings in a private mount namespace. The
    // filesystem type is ignored by bind and propagation operations.
    check(unsafe {
        libc::mount(
            source.as_ptr(),
            at.as_ptr(),
            source.as_ptr(),
            flags,
            options.as_ptr().cast(),
        )
    })
}

fn trusted(path: impl AsRef<Path>, directory: bool) -> Result<()> {
    let m = fs::symlink_metadata(path)?;
    if m.uid() != 0 || m.mode() & 0o022 != 0 || (if directory { !m.is_dir() } else { !m.is_file() })
    {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

/// Makes the tab's only way out and gives it to `lumo-desktop`, which waits for it in
/// `engine::way_out`. Nothing of it stays open here.
fn hand_over(to: &UnixStream) -> Result<()> {
    crate::offline::loopback()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT))?;
    lumo_line::desktop::send_file(to, &[WAY_OUT], Some(listener.as_fd()))
}

/// Exposes only the setgid `Downloads` in Files, over an empty folder of Home. An existing
/// personal download is never replaced or hidden.
pub(crate) fn downloads(disk: &Path) -> Result<()> {
    use crate::session::{USER, expose};
    let keep = disk.join("browser");
    trusted(disk, true)?;
    trusted(&keep, true)?;
    expose(
        &keep.join("Downloads"),
        c"home/Home/Downloads",
        (UI_UID, USER, 0o2770),
    )
}

/// Call first in main beside session::supervise(). It also starts the other processes of a
/// tab, see `network::supervise`. Only the tab child takes the path in this file. It
/// builds a small `/data` from the parts and hides the TV's own.
pub fn supervise() -> Result<()> {
    crate::network::supervise()?;
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new(MODE)) {
        return Ok(());
    }
    let mut args = std::env::args().skip(2);
    let mut next = || args.next().ok_or(Error::from(ErrorKind::InvalidInput));
    let arg = next()?;
    let name = page(&arg)?;
    let (engine, pages, keep) = (next()?, next()?, next()?);
    let way: RawFd = next()?.parse().map_err(|_| ErrorKind::InvalidInput)?;
    if !enrolled(&fs::read_to_string("/proc/self/cgroup")?) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    // SAFETY: early, single-threaded re-exec. No program of the desktop runs in it.
    unsafe {
        if !cfg!(target_arch = "arm") || libc::geteuid() != 0 || libc::getppid() < 2 {
            return Err(ErrorKind::PermissionDenied.into());
        }
    }
    if way < 3 {
        return Err(ErrorKind::InvalidInput.into());
    }
    // SAFETY: `engine` handed this descriptor over for us alone, under this number.
    let way = unsafe { UnixStream::from_raw_fd(way) };
    crate::offline::isolate(libc::CLONE_NEWNS | libc::CLONE_NEWIPC)?;
    if name == START {
        hand_over(&way)?;
    }
    drop(way);
    mount(c"none", c"/", libc::MS_PRIVATE | libc::MS_REC, c"")?;
    assemble(Path::new(&engine), Path::new(&pages), Path::new(&keep))?;
    mount(c"tmpfs", c"/tmp", PRIVATE, c"mode=0700,size=1m")?;
    trusted(LAUNCH, false)?;
    let app = format!("/data/lumo-extras/web-apps/{name}");
    trusted(&app, true)?;
    trusted(format!("{app}/assets"), true)?;
    trusted(format!("{app}/assets/index.html"), false)?;
    // The launcher permits only NET to create IP sockets. Even that role stays in this
    // tab's checked namespace, without a route to anything but the relay's port.
    for entry in fs::read_dir("/proc/self/fd")? {
        if let Ok(fd) = entry?.file_name().to_string_lossy().parse::<i32>()
            && fd > 2
        {
            // SAFETY: only descriptor flags, in a single-threaded monitor.
            check(unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) })?;
        }
    }
    Err(Command::new(LAUNCH)
        .env_clear()
        .env("LUMO_WEB_SESSION", "1")
        .env("LUMO_WEB_APP", name)
        .env("LUMO_WEB_ONLINE", "1")
        .exec())
}

/// The names in `/data` are the ones that `web/runtime/launch.c` and `relay.c` expect.
/// launch pins each folder of the browser again and exposes it only to its owner.
fn assemble(engine: &Path, pages: &Path, keep: &Path) -> Result<()> {
    let user = crate::session::USER;
    let read = libc::MS_RDONLY | libc::MS_NODEV | libc::MS_NOSUID;
    let write = PRIVATE;
    let parts = [
        (
            engine.to_owned(),
            c"/data/lumo-extras/web",
            (0, 0, 0o755),
            read,
        ),
        (
            pages.to_owned(),
            c"/data/lumo-extras/web-apps",
            (0, 0, 0o755),
            read,
        ),
        (
            keep.join("profile"),
            c"/data/desktop/profile",
            (UI_UID, UI_UID, 0o700),
            write,
        ),
        (
            keep.join("cookies"),
            c"/data/desktop/cookies",
            (NET_UID, NET_UID, 0o700),
            write,
        ),
        (
            keep.join("Downloads"),
            c"/data/desktop/Downloads",
            (UI_UID, user, 0o2770),
            write,
        ),
    ];
    trusted(keep, true)?;
    // Open all of them first. The new /data hides where they are.
    let mut held = Vec::with_capacity(parts.len());
    for (from, at, (uid, gid, mode), flags) in parts {
        let file = fs::File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(from)?;
        let m = file.metadata()?;
        if (m.uid(), m.gid(), m.mode() & 0o7777) != (uid, gid, mode) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        held.push((file, at, flags));
    }
    mount(
        c"tmpfs",
        c"/data",
        PRIVATE,
        c"mode=0755,size=64k,nr_inodes=16",
    )?;
    for (file, at, flags) in held {
        fs::create_dir_all(at.to_str().unwrap())?;
        let source = std::ffi::CString::new(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
        mount(&source, at, libc::MS_BIND, c"")?;
        mount(c"none", at, libc::MS_BIND | libc::MS_REMOUNT | flags, c"")?;
    }
    let shut = libc::MS_REMOUNT | libc::MS_RDONLY | PRIVATE;
    mount(c"none", c"/data", shut, c"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_both_groups_before_launch() {
        let tabs = "5:memory:/lumo-desktop/browser/tab0";
        let parked = "4:freezer:/lumo-desktop";
        assert!(enrolled(&format!("{tabs}\n{parked}\n")));
        assert!(!enrolled(tabs));
        assert!(!enrolled(parked));
        assert!(!enrolled(&format!("{tabs}\n{parked}/unrelated\n")));
        assert!(!enrolled(&format!("{tabs}0\n{parked}")));
    }
}
