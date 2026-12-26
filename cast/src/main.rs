// SPDX-License-Identifier: GPL-2.0-or-later
//! `lumo-cast FOLDER MINUTES [OPTION...]`: run Google's Cast receiver, shut in, for a while.
//!
//! FOLDER has the receiver in `chrome`, the libraries that it needs besides in `oem`, and its font
//! and app lists in `etc`. The options go to the receiver. Its messages go to `/tmp/cast.log`.
//! It ends after the minutes, or when somebody makes the file `/tmp/cast.stop`.
//!
//! The receiver is a browser from 2020 that the whole home network can talk to. So it gets
//! namespaces of its own, a user without rights and nothing of Lumo's:
//!
//! - `/cast` is FOLDER. `/data` and `/tmp` are empty and in memory, so nothing stays. `/system`
//!   only leads to `xtask` in FOLDER, the programs for the sealed part of the chip, and has a copy of
//!   the list of name servers.
//! - `/dev` has the few devices that `DEVICES` names, and no storage.
//! - `/protected` is the TV's own data for Cast, see `certificate`. Only this program sees it.
//!
//! The first process in there is this program again, see `first`. When it ends, the kernel ends
//! every process of the receiver and takes all of these mounts away.
use std::ffi::CString;
use std::fs::{self, DirBuilder, File};
use std::io::{Error, Result};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown, symlink};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::ptr::null;
use std::time::{Duration, Instant};

/// The folder of the certificate on the TV's protected partition is closed to everybody but this
/// user, and the partition must not change.
const USER: u32 = 1000;
/// What the receiver may open: the usual empty and random devices, and the two through which the maker's
/// library reaches the sealed part of the chip, which signs for the TV when a phone asks.
///
/// `hidtvreg` opens every register of the chip, and that is too much for a browser that the network
/// can talk to. It will do for a trial of some minutes. Before the receiver runs every day, the
/// library has to move into a process of its own.
const DEVICES: [&str; 7] = [
    "null",
    "zero",
    "full",
    "random",
    "urandom",
    "armorgate",
    "hidtvreg",
];
/// The name servers of the network, for every program of the TV.
const NAMES: &str = "/etc/resolv.conf";
/// The receiver keeps its settings and the pages' files there. It used less than 20 MB in the
/// emulator.
const ROOM: &str = "size=100m,mode=755";
/// The first to go when memory runs out, so that the TV itself goes on. 1000 is the most.
const GO_FIRST: &str = "800";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    if std::process::id() == 1 {
        return first(&args.collect::<Vec<_>>());
    }
    let (Some(folder), Some(Ok(minutes))) = (args.next(), args.next().map(|m| m.parse())) else {
        eprintln!("lumo-cast FOLDER MINUTES [OPTION...]");
        return ExitCode::from(2);
    };
    match run(Path::new(&folder), minutes, &args.collect::<Vec<_>>()) {
        Ok(end) => println!("lumo-cast: {end}"),
        Err(error) => {
            eprintln!("lumo-cast: {error}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn run(folder: &Path, minutes: u64, options: &[String]) -> Result<String> {
    // Both are for the person at the login, so they come from the /tmp that everybody sees.
    let log = File::create("/tmp/cast.log")?;
    let outside = File::open("/tmp")?;
    // The receiver's user has to get into the folders that this program makes, whatever the login
    // says about new ones.
    // SAFETY: the call changes one number of this process.
    unsafe { libc::umask(0o022) };
    // SAFETY: this program has one thread. The call only changes what it and its children see.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWPID | libc::CLONE_NEWIPC) })?;
    // Without this, the mounts would show up for all programs.
    mount("none", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?;
    shut_in(folder)?;

    let mut first = Command::new("/cast/lumo-cast");
    first.args(options).stdin(Stdio::null()).stderr(log);
    // It ends together with this program, however this one ends. A step like this also makes Rust
    // use `fork`. Its faster way shares the memory for a moment, and Linux 3.10 refuses that to a
    // program that has just asked for a new process namespace.
    // SAFETY: the step is one system call.
    unsafe { first.pre_exec(end_with_parent) };
    let mut first = first.spawn()?;

    let end = Instant::now() + Duration::from_secs(minutes * 60);
    let said = loop {
        if let Some(status) = first.try_wait()? {
            break format!("the receiver ended by itself: {status}");
        }
        if Instant::now() >= end {
            break "the time is over".into();
        }
        // SAFETY: the name ends with a 0. The call only succeeds if the file was there.
        if unsafe { libc::unlinkat(outside.as_raw_fd(), c"cast.stop".as_ptr(), 0) } == 0 {
            break "somebody stopped it".into();
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let _ = first.kill();
    first.wait()?;
    Ok(said)
}

/// The first process in the receiver's namespace: it starts the receiver and waits for its end.
///
/// The kernel hands it every process that has lost its parent. It must have one thread only. When
/// the receiver itself was the first process, with its many threads, the TV's Linux 3.10 did not
/// get to the end of it once: it waited in `zap_pid_ns_processes` until the next start of the TV.
fn first(options: &[String]) -> ExitCode {
    let receiver = match start(options) {
        Ok(child) => child.id(),
        Err(error) => {
            eprintln!("lumo-cast: the receiver does not start: {error}");
            return ExitCode::FAILURE;
        }
    };
    loop {
        let mut status = 0;
        // SAFETY: the kernel writes one number to `status`.
        let ended = unsafe { libc::wait(&raw mut status) };
        if ended < 0 || ended as u32 == receiver {
            eprintln!(
                "lumo-cast: the receiver ended with {:?}",
                ExitStatus::from_raw(status)
            );
            return ExitCode::FAILURE;
        }
    }
}

fn start(options: &[String]) -> Result<Child> {
    let flags = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    // Its own processes only. The old view would show those of the TV under other numbers.
    mount("proc", "/proc", "proc", flags, "")?;
    let mut command = Command::new("/cast/chrome/cast_shell");
    command
        .args([
            "--no-sandbox",
            "--no-zygote",
            "--no-wifi",
            "--setup-oem-app-only",
        ])
        .args([
            "--default-eureka-name-prefix=Lumo-TV-",
            "--app-config-path=/cast/etc/apps.json",
        ])
        // Phones only talk to it encrypted, for which it makes a certificate that is valid from now
        // on. By itself it waits for word that the clock is right, and nothing here sends that. So
        // start it only after `lumo-net` has set the clock.
        .args(["--initialize-tls-cert-immediately"])
        .args(["--enable-logging=stderr"])
        .args(options)
        .env_clear()
        .env("PATH", "/sbin")
        .env("HOME", "/data/chrome")
        .env("LD_LIBRARY_PATH", "/cast/oem:/lib")
        .env("FONTCONFIG_FILE", "/cast/etc/fonts.conf")
        .env("CAST_CLIENT_CERT", "/protected/cast_auth/client.crt")
        .env(
            "CAST_CLIENT_PRIVKEY",
            "/protected/cast_auth/client_priv_key.bin.enc",
        )
        .current_dir("/data/chrome")
        .stdin(Stdio::null())
        .stdout(std::io::stderr());
    // SAFETY: `give_up_rights` makes system calls and takes no lock.
    unsafe { command.pre_exec(give_up_rights) };
    command.spawn()
}

/// Build what the receiver sees of the TV.
fn shut_in(folder: &Path) -> Result<()> {
    // The real list is in Lumo's part of /tmp, which gets covered below. `lumo-net` makes a new file
    // when the network changes. This copy does not follow, which will do for a trial of some minutes.
    let names = fs::read(NAMES);
    if let Err(error) = certificate() {
        eprintln!("lumo-cast: no certificate, so phones will refuse the receiver: {error}");
    }
    let folder = folder
        .to_str()
        .ok_or(Error::from_raw_os_error(libc::EINVAL))?;
    mount(folder, "/cast", "", libc::MS_BIND, "")?;

    // The numbers of the devices have to be read before the new /dev covers them.
    let numbers =
        DEVICES.map(|name| fs::metadata(format!("/dev/{name}")).map(|about| about.rdev()));
    let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
    mount("tmpfs", "/dev", "tmpfs", quiet, "size=64k,mode=755")?;
    for (name, number) in DEVICES.iter().zip(numbers) {
        match number {
            Ok(number) => device(&format!("/dev/{name}"), number)?,
            Err(error) => eprintln!("lumo-cast: no /dev/{name}: {error}"),
        }
    }
    fs::create_dir("/dev/shm")?;
    mount(
        "tmpfs",
        "/dev/shm",
        "tmpfs",
        quiet | libc::MS_NODEV,
        "size=64m,mode=1777",
    )?;

    let own = quiet | libc::MS_NODEV;
    mount("tmpfs", "/tmp", "tmpfs", own, "size=16m,mode=1777")?;
    mount("tmpfs", "/data", "tmpfs", own, ROOM)?;
    for name in ["/data/chrome", "/data/chrome/widevine"] {
        DirBuilder::new().mode(0o700).create(name)?;
        chown(name, Some(USER), Some(USER))?;
    }
    // Of the system it gets only the programs that the maker's library loads into the sealed part,
    // where the library looks for them, and the name servers. `/etc` leads to `/system/etc`.
    mount("tmpfs", "/system", "tmpfs", own, "size=64k,mode=755")?;
    fs::create_dir("/system/misc")?;
    symlink("/cast/xtask", "/system/misc/xtask")?;
    fs::create_dir("/system/etc")?;
    match names {
        Ok(names) => fs::write(NAMES, names)?,
        Err(error) => eprintln!("lumo-cast: no name servers, so no internet: {error}"),
    }
    Ok(())
}

/// Show the TV's data for Cast. The partition belongs to this one TV and must never change.
///
/// It was in use when the TV was last switched off, so it has an open journal. An ordinary
/// read-only mount writes that into the partition first. So the kernel gets the order to refuse
/// every write to it, which holds until the next start, and the mount leaves the journal alone.
fn certificate() -> Result<()> {
    const PARTITION: &str = "/dev/block/platform/sigma-sdhci.0/by-name/protected";
    /// `BLKROSET` of linux/fs.h.
    const FORBID_WRITING: libc::c_int = 0x125d;
    let partition = File::open(PARTITION)?;
    let yes: libc::c_int = 1;
    // SAFETY: the kernel reads one number.
    check(unsafe { libc::ioctl(partition.as_raw_fd(), FORBID_WRITING as _, &raw const yes) })?;
    let flags = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    mount(PARTITION, "/protected", "ext4", flags, "noload")
}

fn device(path: &str, number: u64) -> Result<()> {
    let name = CString::new(path)?;
    // SAFETY: the name ends with a 0.
    check(unsafe { libc::mknod(name.as_ptr(), libc::S_IFCHR | 0o600, number as _) })?;
    chown(path, Some(USER), Some(USER))
}

fn end_with_parent() -> Result<()> {
    // SAFETY: the call changes one number of this process.
    check(unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) })
}

/// The last steps in the new process, before it becomes the receiver.
fn give_up_rights() -> Result<()> {
    fs::write("/proc/self/oom_score_adj", GO_FIRST)?;
    // SAFETY: these calls only take rights away from this process.
    unsafe {
        check(libc::setgroups(0, null()))?;
        check(libc::setgid(USER))?;
        check(libc::setuid(USER))?;
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))?;
    }
    // This comes last, because the kernel forgets it with a change of the user.
    end_with_parent()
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
