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
//! - `home` is made here and stays: what a service keeps in the browser, such as who is signed in.
//!
//! The browser is from 2019 and opens pages of others. So, like Google's receiver in `cast/src`, it
//! runs as a user without rights in mounts of its own, see `cage`. Its own sandbox is off, as the
//! original started it. `answers` gives its pages what they ask about the TV.
//!
//! Four processes: this one mounts and watches, a helper shows the finished pictures on the screen
//! layer, with the only other device, see `cast/src/screen.rs`, one answers the pages, see `answers`, and
//! the first process in a namespace
//! of its own starts the browser and waits for it. When that one ends, the kernel ends every process
//! of the browser.
/// The parts of the Cast receiver's program that this one shares. They are declared inside one
/// module so that `screen` finds its own parts, and are named at the root as they expect.
#[path = "../answers.rs"]
mod answers;
#[path = "../cage.rs"]
mod cage;
#[path = "../../../cast/src"]
mod shared {
    pub mod frames;
    pub mod names;
    pub mod screen;
}

use cage::{HERE, HOME, SCREEN_DEVICE, check, mount};
use shared::names::Names;
use shared::{frames, screen};
use std::fs::{self, File};
use std::io::{ErrorKind, Result, Write};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The files that the browser's libraries find at these numbers. The media library has the base's
/// connection and, if there is one, its memory for pictures (`lumo_line::cast::media`). The keys are
/// `keys::FILE` of the other library.
const MEDIA: libc::c_int = 5;
const PICTURES: libc::c_int = 6;
const KEYS: libc::c_int = 7;
/// The base leaves those two open for this program and names their numbers here. Without them the
/// numbers are taken all the same, or the browser would open something of its own there, which the
/// media library would take for the base.
const HANDED: [(&str, libc::c_int); 2] = [
    ("LUMO_STREAMING_MEDIA", MEDIA),
    ("LUMO_STREAMING_PICTURES", PICTURES),
];
/// The letters that are passed on.
const LETTERS: &[u8] = b"UDLROB";
/// The argument that makes this program the first process of the browser's namespace.
const FIRST: &str = "first";
const MYSELF: &str = "/proc/self/exe";
/// The argument that makes this program the server of `answers`.
const ANSWERS: &str = "answers";
/// Without the first, the browser drops every key. The second keeps the server for developer tools shut,
/// which would answer the whole network: only root may open port 1, and the browser is not root. (0 does
/// not mean none, but any free port.) The third keeps reports of crashes on the TV.
const CLOSED: [&str; 5] = [
    "--enable-input=true",
    "--remote-debugging-port=1",
    "--disable-crash-reporter",
    // The packet filter lets no other traffic of this kind out than a name search.
    "--disable-quic",
    // What it keeps of the pages has a place on the TV, so it gets a limit.
    "--disk-cache-size=33554432",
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
        Some((word, rest)) if word == ANSWERS => {
            answers::run(rest.first().map_or("", String::as_str))
        }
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
    // Before anything else is open, so that the numbers are free.
    let handed = for_the_media_library()?;
    let mut keys = key_pipe()?;
    for (file, place) in &handed {
        // SAFETY: nothing of this program uses the number. The copy stays open over `exec`.
        check(unsafe { libc::dup2(file.as_raw_fd(), *place) })?;
    }
    drop(handed);
    let screen_number = fs::metadata(format!("/dev/{SCREEN_DEVICE}"))?.rdev();
    let mut names = Names::find();
    // SAFETY: this program has one thread. The call only changes what it and its children see.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWIPC) })?;
    mount("none", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?;
    let versions = answers::Versions::read();
    cage::shut_in(folder)?;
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
    unsafe { helper.pre_exec(move || cage::screen_space(screen_number, [MEDIA, PICTURES, KEYS])) };
    let mut helper = helper.spawn()?;
    let mut answering = Command::new(MYSELF)
        .arg(ANSWERS)
        .arg(&versions.firmware)
        .env_clear()
        .stdin(Stdio::null())
        .spawn()?;
    // From here on, the next process is the first one in a namespace of its own.
    // SAFETY: as above.
    check(unsafe { libc::unshare(libc::CLONE_NEWPID) })?;
    let mut first = Command::new(MYSELF);
    let name = versions.user_agent().map(|words| {
        [
            format!("--user-agent={words}"),
            "--user-agent-append-or-replace=append".into(),
        ]
    });
    first
        .arg(FIRST)
        .arg(address)
        .args(name.iter().flatten())
        .args(options)
        .env_clear()
        .stdin(Stdio::from(browser_end));
    // SAFETY: one system call in the child.
    unsafe { first.pre_exec(cage::end_with_parent) };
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
    answering.kill()?;
    answering.wait()?;
    drop(words);
    helper.wait()?;
    Ok(())
}

/// What goes to `MEDIA` and `PICTURES`, as copies above all the numbers that are used here, because
/// the base's files can have any number now. A missing one is a connection whose other end is closed:
/// nothing can be sent into it, and it is no memory.
fn for_the_media_library() -> Result<Vec<(OwnedFd, libc::c_int)>> {
    let mut files = Vec::new();
    for (name, place) in HANDED {
        let from = match std::env::var(name) {
            Ok(number) => number.parse().map_err(|_| ErrorKind::InvalidInput)?,
            Err(_) => pair()?.0.into_raw_fd(),
        };
        // SAFETY: the calls make one more number for a file that is open here, and close the old.
        let copy = unsafe {
            let copy = libc::fcntl(from, libc::F_DUPFD_CLOEXEC, KEYS + 1);
            check(copy)?;
            libc::close(from);
            OwnedFd::from_raw_fd(copy)
        };
        files.push((copy, place));
    }
    Ok(files)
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
    cage::cover_the_rest()?;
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
    unsafe {
        browser
            .pre_exec(cage::give_up_rights)
            .pre_exec(cage::end_with_parent)
    };
    let browser = browser.spawn()?.id();
    cage::drop_rights()?;
    // Again, because the change of the user forgot it.
    cage::end_with_parent()?;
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
