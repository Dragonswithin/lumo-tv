// SPDX-License-Identifier: GPL-2.0-or-later
//! Runs the TV's own browser, shut in: `lumo-streaming FOLDER SECONDS ADDRESS [OPTION...]`.
//!
//! This is a trial at the login, not yet the extra that a person turns on. It shows one page and
//! ends after the seconds. Each of the letters `UDLROB` on standard input is one press of an arrow,
//! OK or Back, which the page receives through `keys` in the library. FOLDER is what the browser sees of the TV:
//!
//! - `browser` is the folder of the TV's browser, unchanged. It appears at `/system/bin/chromium`,
//!   where the program looks for its own files.
//! - `oem` has Lumo's library under the names of the maker's ones, and the few libraries of the TV
//!   that the browser and the graphics chip need.
//! - `fonts` and `etc/fonts.conf` are what it writes with.
//!
//! The browser is from 2019 and opens pages of others. So, like Google's receiver in `cast/src`, it
//! runs as a user without rights in mounts of its own, with `/system`, `/data` and `/tmp` new and in
//! memory, and only the devices in `DEVICES`. Nothing of it stays. Its own sandbox is off, as the
//! original started it. It still shares the TV's network.
//!
//! Three processes: this one mounts and watches, a helper shows the finished pictures on the screen
//! layer, with the only other device, see `cast/src/screen.rs`, and the first process in a namespace
//! of its own starts the browser and waits for it. When that one ends, the kernel ends every process
//! of the browser.
/// The parts of the Cast receiver's program that this one shares. They are declared inside one
/// module so that `screen` finds its own parts, and are named at the root as they expect.
#[path = "../../../cast/src"]
mod shared {
    pub mod frames;
    pub mod names;
    pub mod screen;
}

use shared::names::Names;
use shared::{frames, screen};
use std::ffi::CString;
use std::fs::{self, DirBuilder, File};
use std::io::{Error, ErrorKind, Result, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown, symlink};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};
use std::ptr::null;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The same user as Google's receiver. The two never run together.
const USER: u32 = 1000;
/// What the browser may open: the empty and random devices and the graphics chip.
const DEVICES: [&str; 6] = ["null", "zero", "full", "random", "urandom", "mali"];
/// The one device of the helper that shows the pictures.
const SCREEN_DEVICE: &str = "hidtv2dge";
/// The first to go when memory runs out, so that the TV itself goes on.
const GO_FIRST: &str = "800";
/// Where FOLDER appears. It is inside the new `/system`, so no folder has to exist for it.
const HERE: &str = "/system/stream";
const HOME: &str = "/data/chromium";
/// Where the browser's end of the pipe for keys is, `keys::FILE` of the library.
const KEYS: libc::c_int = 5;
/// The letters that are passed on.
const LETTERS: &[u8] = b"UDLROB";
/// The argument that makes this program the first process of the browser's namespace.
const FIRST: &str = "first";
const MYSELF: &str = "/proc/self/exe";
/// Without the first, the browser drops every key. The second closes the port for developer tools, which
/// is open to the whole network otherwise. The third keeps reports of crashes on the TV.
const CLOSED: [&str; 3] = [
    "--enable-input=true",
    "--remote-debugging-port=0",
    "--disable-crash-reporter",
];
/// Draw with the graphics chip, in the size of the frames in `frames`.
const PICTURE: [&str; 6] = [
    "--in-process-gpu",
    "--ozone-platform=cast",
    "--cast-graphics-width=1920",
    "--cast-graphics-height=1080",
    "--cast-initial-screen-width=1920",
    "--cast-initial-screen-height=1080",
];

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let end = match args.split_first() {
        Some((word, _)) if word == screen::ARGUMENT => screen::run(),
        Some((word, rest)) if word == FIRST && std::process::id() == 1 => first(rest),
        _ => match args.as_slice() {
            [folder, seconds, address, options @ ..] => match seconds.parse() {
                Ok(seconds) => trial(folder, Duration::from_secs(seconds), address, options),
                Err(_) => return usage(),
            },
            _ => return usage(),
        },
    };
    match end {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lumo-streaming: {error}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("lumo-streaming FOLDER SECONDS ADDRESS [OPTION...]");
    ExitCode::from(2)
}

fn trial(folder: &str, time: Duration, address: &str, options: &[String]) -> Result<()> {
    // SAFETY: the call changes one number of this process.
    unsafe { libc::umask(0o022) };
    // Before anything else is open, so that `KEYS` is free.
    let mut keys = key_pipe()?;
    let screen_number = fs::metadata(format!("/dev/{SCREEN_DEVICE}"))?.rdev();
    let mut names = Names::find();
    // SAFETY: this program has one thread. The call only changes what it and its children see.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWIPC) })?;
    mount("none", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?;
    shut_in(folder)?;
    names.follow()?;

    let (helper_end, browser_end) = pair()?;
    let (words, for_screen) = pair()?;
    let mut helper = Command::new(MYSELF);
    helper
        .arg(screen::ARGUMENT)
        .env_clear()
        .stdin(Stdio::from(helper_end))
        .stdout(Stdio::from(for_screen));
    // SAFETY: only system calls in the child, and this program has one thread.
    unsafe { helper.pre_exec(move || screen_space(screen_number)) };
    let mut helper = helper.spawn()?;
    // From here on, the next process is the first one in a namespace of its own.
    // SAFETY: as above.
    check(unsafe { libc::unshare(libc::CLONE_NEWPID) })?;
    let mut first = Command::new(MYSELF);
    first
        .arg(FIRST)
        .arg(address)
        .args(options)
        .env_clear()
        .stdin(Stdio::from(browser_end));
    // SAFETY: one system call in the child.
    unsafe { first.pre_exec(end_with_parent) };
    let mut first = first.spawn()?;

    let mut words = File::from(words);
    words.write_all(&[1])?;
    let end = Instant::now() + time;
    let mut typed = true;
    while Instant::now() < end && first.try_wait()?.is_none() {
        names.follow()?;
        if typed {
            typed = pass_keys(&mut keys)?;
        } else {
            sleep(Duration::from_millis(200));
        }
    }
    if let Some(status) = first.try_wait()? {
        eprintln!("lumo-streaming: the browser ended by itself: {status}");
    }
    // A trial has nothing to keep, so there is no polite end.
    first.kill()?;
    first.wait()?;
    drop(words);
    helper.wait()?;
    Ok(())
}

/// The pipe through which the browser gets its keys. The end it reads stays open at `KEYS`.
fn key_pipe() -> Result<File> {
    let mut ends = [0; 2];
    // SAFETY: the kernel writes two numbers, and nobody else has these files yet.
    let (read, write) = unsafe {
        check(libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC))?;
        (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1]))
    };
    // The writing end must not be in the way of `KEYS`, where a plain copy would go.
    // SAFETY: the call makes one more number for the same pipe, which nobody else has.
    let write = unsafe {
        let number = libc::fcntl(write.as_raw_fd(), libc::F_DUPFD_CLOEXEC, KEYS + 1);
        check(number)?;
        OwnedFd::from_raw_fd(number)
    };
    // SAFETY: nothing of this program uses the number yet. The copy stays open over `exec`.
    check(unsafe { libc::dup2(read.as_raw_fd(), KEYS) })?;
    Ok(File::from(write))
}

/// Wait a moment for letters and pass them on. False when no more can come.
fn pass_keys(keys: &mut File) -> Result<bool> {
    let mut wait = libc::pollfd {
        fd: 0,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one entry is given.
    if unsafe { libc::poll(&raw mut wait, 1, 200) } <= 0 {
        return Ok(true);
    }
    let mut typed = [0; 64];
    // Not through `stdin()`, which would read ahead of what `poll` sees.
    // SAFETY: at most as many bytes are written as `typed` has.
    let count = unsafe { libc::read(0, typed.as_mut_ptr().cast(), typed.len()) };
    check(count as libc::c_int)?;
    let count = count as usize;
    for letter in typed[..count].iter().filter(|it| LETTERS.contains(it)) {
        keys.write_all(&[*letter, 1])?;
        keys.write_all(&[*letter, 0])?;
    }
    Ok(count > 0)
}

/// Build what the browser sees of the TV.
fn shut_in(folder: &str) -> Result<()> {
    let numbers = DEVICES.map(|name| fs::metadata(format!("/dev/{name}")).map(|it| it.rdev()));
    let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
    let own = quiet | libc::MS_NODEV;
    let seen = libc::MS_NOSUID | libc::MS_NODEV;
    // FOLDER can be in one of the places that get covered, so it is taken hold of first.
    let kept = File::open(folder)?;
    let kept = format!("/proc/self/fd/{}", kept.as_raw_fd());
    // Of the system partition only what is put here. `/etc` leads to `/system/etc`.
    mount("tmpfs", "/system", "tmpfs", seen, "size=64k,mode=755")?;
    for name in [HERE, "/system/bin", "/system/bin/chromium", "/system/etc"] {
        fs::create_dir(name)?;
    }
    read_only(&kept, HERE)?;
    read_only(&format!("{HERE}/browser"), "/system/bin/chromium")?;
    mount("tmpfs", "/dev", "tmpfs", quiet, "size=64k,mode=755")?;
    for (name, number) in DEVICES.iter().zip(numbers) {
        match number {
            Ok(number) => device(&format!("/dev/{name}"), number)?,
            Err(error) => eprintln!("lumo-streaming: no /dev/{name}: {error}"),
        }
    }
    symlink("/proc/self/fd", "/dev/fd")?;
    fs::create_dir("/dev/shm")?;
    let shared = quiet | libc::MS_NODEV;
    mount("tmpfs", "/dev/shm", "tmpfs", shared, "size=64m,mode=1777")?;
    mount("tmpfs", "/tmp", "tmpfs", own, "size=16m,mode=1777")?;
    mount("tmpfs", "/data", "tmpfs", own, "size=100m,mode=755")?;
    DirBuilder::new().mode(0o700).create(HOME)?;
    chown(HOME, Some(USER), Some(USER))
}

fn read_only(what: &str, at: &str) -> Result<()> {
    mount(what, at, "", libc::MS_BIND, "")?;
    let flags =
        libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV;
    mount("", at, "", flags, "")
}

/// The helper gets no network, only the screen, and no rights.
fn screen_space(number: u64) -> Result<()> {
    // SAFETY: the call only changes what this process sees.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWNET) })?;
    let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
    mount("tmpfs", "/dev", "tmpfs", quiet, "size=64k,mode=755")?;
    device(&format!("/dev/{SCREEN_DEVICE}"), number)?;
    // SAFETY: the helper has no use for the browser's keys.
    unsafe { libc::close(KEYS) };
    drop_rights()?;
    end_with_parent()
}

/// The first process of the browser's namespace. It must have one thread only: Linux 3.10 did not get
/// to the end of a namespace whose first process had many, see `cast/src/main.rs`.
fn first(args: &[String]) -> Result<()> {
    let (address, options) = args.split_first().ok_or(ErrorKind::InvalidInput)?;
    // SAFETY: standard input is the connection to the helper, and nothing else uses number 4.
    check(unsafe { libc::dup2(0, frames::SCREEN) })?;
    let flags = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    // SAFETY: this process has one thread.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS) })?;
    mount("proc", "/proc", "proc", flags, "")?;
    let mut browser = Command::new("/system/bin/chromium/conjure");
    browser
        .args(["--no-sandbox", "--no-zygote"])
        .args(["--enable-logging=stderr", "--v=-1"])
        .args(PICTURE)
        .args(CLOSED)
        .args(options)
        .arg(address)
        .env_clear()
        .env("HOME", HOME)
        // Lumo's library comes before the maker's ones of the same name in the browser's folder.
        .env(
            "LD_LIBRARY_PATH",
            format!("{HERE}/oem:/system/bin/chromium:/lib"),
        )
        .env("FONTCONFIG_FILE", format!("{HERE}/etc/fonts.conf"))
        .current_dir(HOME)
        .stdin(Stdio::null())
        .stdout(std::io::stderr());
    // The second one has to come last, because the kernel forgets it with a change of the user.
    // SAFETY: both make system calls and take no lock.
    unsafe { browser.pre_exec(give_up_rights).pre_exec(end_with_parent) };
    let browser = browser.spawn()?.id();
    drop_rights()?;
    loop {
        let mut status = 0;
        // SAFETY: the kernel writes one number to `status`.
        let ended = unsafe { libc::wait(&raw mut status) };
        if ended < 0 || ended as u32 == browser {
            eprintln!("lumo-streaming: the browser ended with status {status}");
            return Ok(());
        }
    }
}

fn give_up_rights() -> Result<()> {
    fs::write("/proc/self/oom_score_adj", GO_FIRST)?;
    drop_rights()
}

fn drop_rights() -> Result<()> {
    // SAFETY: these calls only take rights away from this process.
    unsafe {
        check(libc::setgroups(0, null()))?;
        check(libc::setgid(USER))?;
        check(libc::setuid(USER))?;
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))
    }
}

fn end_with_parent() -> Result<()> {
    // SAFETY: the call changes one number of this process.
    check(unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) })
}

/// Each message arrives as a whole or not at all.
fn pair() -> Result<(OwnedFd, OwnedFd)> {
    let mut ends = [0; 2];
    let kind = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC;
    // SAFETY: the kernel writes two numbers, and nobody else has these files yet.
    unsafe {
        check(libc::socketpair(libc::AF_UNIX, kind, 0, ends.as_mut_ptr()))?;
        Ok((OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])))
    }
}

fn device(path: &str, number: u64) -> Result<()> {
    let name = CString::new(path)?;
    // SAFETY: the name ends with a 0.
    check(unsafe { libc::mknod(name.as_ptr(), libc::S_IFCHR | 0o600, number as _) })?;
    chown(path, Some(USER), Some(USER))
}

fn mount(what: &str, at: &str, kind: &str, flags: libc::c_ulong, options: &str) -> Result<()> {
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

fn check(result: libc::c_int) -> Result<()> {
    if result < 0 {
        Err(Error::last_os_error())
    } else {
        Ok(())
    }
}
