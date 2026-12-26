// SPDX-License-Identifier: GPL-2.0-or-later
//! Google's Cast receiver, shut in.
//!
//! - `lumo-cast settings=FOLDER` is how `lumo-base` starts it, as one of its `parts`. It runs the
//!   receiver in `INSTALLED` with the owner's choices, see `daily`. The folder has what `identity`
//!   keeps.
//! - `lumo-cast FOLDER MINUTES [OPTION...]` is a trial at the login. The options go to the receiver,
//!   and its messages to `/tmp/cast.log`. It ends after the minutes, or when somebody makes the
//!   file `/tmp/cast.stop`. Nobody has accepted Google's terms there, so phones do not list it.
//!   Otherwise it is the same device as in daily use.
//!
//! The folder of the receiver has it in `chrome`, the libraries that it needs besides in `oem`, its
//! font and app lists in `etc`. `INSTALLED` is the same in one file, see `image`.
//!
//! The receiver is a browser from 2020 that the whole home network can talk to. So it gets
//! namespaces of its own, a user without rights and nothing of Lumo's:
//!
//! - `/cast` is FOLDER, or what is in the file `INSTALLED`. `/data` and `/tmp` are new and in memory,
//!   so nothing stays but what `identity` takes from there. `/system` only leads to `xtask` in FOLDER,
//!   the programs for the sealed part of the chip, and has a copy of the list of name servers, see
//!   `names`.
//! - `/dev` has the few devices that `DEVICES` names, no storage, not the screen and nothing for the
//!   registers of the chip. Two other processes have those, see `helper`: one makes the signature
//!   that a phone wants to see, and one shows the finished pictures.
//! - `/protected` is the TV's own data for Cast, see `certificate`. Only this program sees it.
//!
//! The first process in there is this program again, see `first`. When it ends, the kernel ends
//! every process of the receiver and takes all of these mounts away.
mod choices;
mod frames;
mod helper;
mod identity;
mod image;
mod names;
mod screen;

use choices::Choices;
use identity::Identity;
use lumo_line::client::Client;
use names::Names;
use std::ffi::CString;
use std::fs::{self, DirBuilder, File};
use std::io::{Error, Result, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown, symlink};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::ptr::null;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The folder of the certificate on the TV's protected partition is closed to everybody but this
/// user, and the partition must not change.
const USER: u32 = 1000;
/// What the receiver may open: the usual empty and random devices, and the chip that draws. That one
/// reaches the screen memory and memory of its own, but no other. The rest is for `helper`. So the
/// receiver cannot play what is protected against copying, which would need the sealed chip.
const DEVICES: [&str; 6] = ["null", "zero", "full", "random", "urandom", "mali"];
/// The number of the receiver's connection to the signer. Its library has the same, see `signature`.
const SIGNER: i32 = 3;
/// The receiver keeps its settings and the pages' files there. It used less than 20 MB in the
/// emulator.
const ROOM: &str = "size=100m,mode=755";
/// The first to go when memory runs out, so that the TV itself goes on. 1000 is the most.
const GO_FIRST: &str = "800";
/// Where the receiver is on a TV that has it as an extra, see `image`. `base/src/parts.rs` looks
/// for the same file.
const INSTALLED: &str = "/data/lumo-extras/cast.img";
const BASE: &str = "/tmp/lumo-base";
/// The folder that the base names in daily use.
const SETTINGS: &str = "/data/lumo-cast";
/// The receiver's home folder, in memory.
const HOME: &str = "/data/chrome";
/// This program. It is the same one for all its processes, whatever is in FOLDER, and there is no
/// other way to it once `/system` is covered.
const MYSELF: &str = "/proc/self/exe";
/// Draw with the graphics chip, in the size of the frames in `frames`. Without the last two the
/// pages would have 720 lines.
const PICTURE: [&str; 6] = [
    "--in-process-gpu",
    "--ozone-platform=cast",
    "--cast-graphics-width=1920",
    "--cast-graphics-height=1080",
    "--cast-initial-screen-width=1920",
    "--cast-initial-screen-height=1080",
];
/// How long the base has for each line of its answer.
const PATIENCE: Duration = Duration::from_secs(3);
/// How often this asks for the choices. Taking the terms back does not wait for it, because the
/// base ends this program then.
const LOOK: Duration = Duration::from_secs(5);

fn main() -> ExitCode {
    let args = std::env::args().skip(1);
    if std::process::id() == 1 {
        return first(&args.collect::<Vec<_>>());
    }
    let args: Vec<_> = args.collect();
    if args == [screen::ARGUMENT] {
        return match screen::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("lumo-cast: no picture: {error}");
                ExitCode::FAILURE
            }
        };
    }
    let minutes = args.get(1).and_then(|minutes| minutes.parse::<u64>().ok());
    let end = match (args.as_slice(), minutes) {
        ([word], _) if word.starts_with("settings=") => {
            daily(Path::new(&word["settings=".len()..]))
        }
        ([folder, _, options @ ..], Some(minutes)) => trial(
            Path::new(folder),
            Duration::from_secs(minutes * 60),
            options,
        ),
        _ => {
            eprintln!("lumo-cast settings=FOLDER\nlumo-cast FOLDER MINUTES [OPTION...]");
            return ExitCode::from(2);
        }
    };
    match end {
        Ok(end) => println!("lumo-cast: {end}"),
        Err(error) => {
            eprintln!("lumo-cast: {error}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// Run until the owner chooses something else, or until the receiver needs a new start, see
/// `Identity::follow`. Then the base starts this program again, and the receiver gets everything new
/// with its first step.
fn daily(settings: &Path) -> Result<String> {
    let mut builder = DirBuilder::new();
    builder.recursive(true).mode(0o700).create(settings)?;
    let identity = Identity::load(settings);
    // The receiver's space covers the TV's /tmp. A connection from before goes on working, and it
    // needs no second thread, which Linux 3.10 refuses to a program that asks for a namespace.
    let mut base = Client::open(Path::new(BASE), PATIENCE)?;
    // Without the right time the receiver would make a certificate that phones refuse.
    let choices = loop {
        let (choices, has_time) = choices::ask(&mut base)?;
        if !choices.terms {
            return Ok("nobody has accepted Google's terms".into());
        }
        if has_time {
            break choices;
        }
        sleep(LOOK);
    };
    let mut next = Instant::now() + LOOK;
    let look = || {
        if Instant::now() >= next {
            next = Instant::now() + LOOK;
            match choices::ask(&mut base) {
                Ok((now, _)) if now == choices => {}
                Ok(_) => return Next::End("the owner has chosen something else"),
                Err(_) => return Next::End("the base does not answer"),
            }
        }
        match choices::is_on_screen(&mut base) {
            Ok(on) => Next::GoOn { on_screen: on },
            Err(_) => Next::End("the base does not answer"),
        }
    };
    let options = PICTURE.map(String::from);
    run(
        Path::new(INSTALLED),
        &choices,
        identity,
        &options,
        Stdio::inherit(),
        look,
    )
}

fn trial(folder: &Path, time: Duration, options: &[String]) -> Result<String> {
    // Both are for the person at the login, so they come from the /tmp that everybody sees.
    let log = File::create("/tmp/cast.log")?;
    let outside = File::open("/tmp")?;
    let end = Instant::now() + time;
    let look = || {
        if Instant::now() >= end {
            return Next::End("the time is over");
        }
        // SAFETY: the name ends with a 0. The call only succeeds if the file was there.
        let removed = unsafe { libc::unlinkat(outside.as_raw_fd(), c"cast.stop".as_ptr(), 0) };
        match removed {
            0 => Next::End("somebody stopped it"),
            _ => Next::GoOn { on_screen: true },
        }
    };
    let name = |mut base| choices::ask(&mut base).map(|(choices, _)| choices.name);
    let choices = Choices {
        name: Client::open(Path::new(BASE), PATIENCE)
            .and_then(name)
            .unwrap_or_default(),
        ..Choices::default()
    };
    let identity = Identity::load(Path::new(SETTINGS));
    run(folder, &choices, identity, options, log.into(), look)
}

/// What `run` has to do next.
enum Next {
    GoOn {
        /// Whether the receiver's pictures belong on the screen now.
        on_screen: bool,
    },
    End(&'static str),
}

/// Run the receiver until there is a reason to end it.
fn run(
    folder: &Path,
    choices: &Choices,
    mut identity: Identity,
    options: &[String],
    messages: Stdio,
    mut look: impl FnMut() -> Next,
) -> Result<String> {
    // The receiver's user has to get into the folders that this program makes, whatever the login
    // says about new ones.
    // SAFETY: the call changes one number of this process.
    unsafe { libc::umask(0o022) };
    let signer = helper::SIGNER.find();
    let screen = helper::SCREEN.find();
    let mut names = Names::find();
    // SAFETY: this program has one thread. The call only changes what it and its children see.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWIPC) })?;
    // Without this, the mounts would show up for all programs.
    mount("none", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?;
    shut_in(folder, &choices.text(identity.fields()))?;
    names.follow()?;

    let (mut signer, to_signer) = signer.start(None)?;
    let (words, for_screen) = helper::connection()?;
    let (mut screen, to_screen) = screen.start(Some(for_screen))?;
    let mut words = File::from(words);
    let mut was_on = false;
    // From here on, the next process is the first one in a namespace of its own.
    // SAFETY: as above.
    check(unsafe { libc::unshare(libc::CLONE_NEWPID) })?;
    let mut first = Command::new(MYSELF);
    first
        .args(options)
        .stdin(to_signer)
        .stdout(to_screen)
        .stderr(messages);
    // It ends together with this program, however this one ends. A step like this also makes Rust
    // use `fork`. Its faster way shares the memory for a moment, and Linux 3.10 refuses that to a
    // program that has just asked for a new process namespace.
    // SAFETY: the step is one system call.
    unsafe { first.pre_exec(end_with_parent) };
    let running = first.spawn();
    // It still has this end of the connections, and the helpers wait for all of them to close.
    drop(first);
    let mut first = running?;

    let said = loop {
        if let Some(status) = first.try_wait()? {
            break format!("the receiver ended by itself: {status}");
        }
        match look() {
            Next::End(why) => break why.into(),
            Next::GoOn { on_screen } if on_screen != was_on => {
                was_on = on_screen;
                // Without its helper the receiver has no picture, and it ends by itself.
                let _ = words.write_all(&[on_screen.into()]);
            }
            Next::GoOn { .. } => {}
        }
        names.follow()?;
        match identity.follow(Path::new(HOME)) {
            Ok(false) => {}
            Ok(true) => break "the receiver starts again, now with Google's page".into(),
            Err(error) => {
                eprintln!("lumo-cast: phones will see a new device after the next start: {error}");
            }
        }
        sleep(Duration::from_millis(200));
    };
    for process in [&mut first, &mut signer] {
        let _ = process.kill();
        process.wait()?;
    }
    // This one is still to hide its layer, and it does that now that the receiver is gone.
    screen.wait()?;
    Ok(said)
}

/// The first process in the receiver's namespace: it starts the receiver and waits for its end.
///
/// The kernel hands it every process that has lost its parent. It must have one thread only. When
/// the receiver itself was the first process, with its many threads, the TV's Linux 3.10 did not
/// get to the end of it once: it waited in `zap_pid_ns_processes` until the next start of the TV.
fn first(options: &[String]) -> ExitCode {
    // `run` can only hand the connections over as standard input and output. The receiver gets them
    // under numbers of their own, which its library keeps from the programs of its pages.
    // SAFETY: the calls copy an open file to a free number.
    unsafe {
        libc::dup2(0, SIGNER);
        libc::dup2(1, frames::SCREEN);
    }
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
    // Its own processes only. The old view would show those of the TV under other numbers. `run` goes
    // on with that one, because it is not in the new one.
    // SAFETY: this process has one thread, and the call only changes what it and its children see.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS) })?;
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
        .env("HOME", HOME)
        .env("LD_LIBRARY_PATH", "/cast/oem:/lib")
        .env("FONTCONFIG_FILE", "/cast/etc/fonts.conf")
        .env("CAST_CLIENT_CERT", "/protected/cast_auth/client.crt")
        .env(
            "CAST_CLIENT_PRIVKEY",
            "/protected/cast_auth/client_priv_key.bin.enc",
        )
        .current_dir(HOME)
        .stdin(Stdio::null())
        .stdout(std::io::stderr());
    // The second one has to come last, because the kernel forgets it with a change of the user.
    // SAFETY: both make system calls and take no lock.
    unsafe { command.pre_exec(give_up_rights).pre_exec(end_with_parent) };
    command.spawn()
}

/// Build what the receiver sees of the TV.
fn shut_in(folder: &Path, settings: &str) -> Result<()> {
    if let Err(error) = certificate() {
        eprintln!("lumo-cast: no certificate, so phones will refuse the receiver: {error}");
    }
    let folder = folder
        .to_str()
        .ok_or(Error::from_raw_os_error(libc::EINVAL))?;
    match Path::new(folder).is_file() {
        true => image::open(Path::new(folder), "/cast")?,
        false => mount(folder, "/cast", "", libc::MS_BIND, "")?,
    }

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
    for name in [HOME, "/data/chrome/widevine"] {
        DirBuilder::new().mode(0o700).create(name)?;
        chown(name, Some(USER), Some(USER))?;
    }
    // Both folders are new and only in memory, so this is all that the receiver knows.
    let file = Path::new(HOME).join(choices::FILE);
    fs::write(&file, settings)?;
    chown(&file, Some(USER), Some(USER))?;
    // Of the system it gets only the programs that the maker's library loads into the sealed part,
    // where the library looks for them, and the name servers. `/etc` leads to `/system/etc`.
    mount("tmpfs", "/system", "tmpfs", own, "size=64k,mode=755")?;
    fs::create_dir("/system/misc")?;
    symlink("/cast/xtask", "/system/misc/xtask")?;
    fs::create_dir("/system/etc")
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
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))
    }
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
