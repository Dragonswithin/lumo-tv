// SPDX-License-Identifier: GPL-2.0-or-later
//! `lumo-streaming playready-check [FOLDER]`: starts `lumo-playready`, the process with the TV's
//! PlayReady library, with a view of its own, has it start PlayReady and end it, and says what
//! each step answered.
//!
//! What the process does is in `playready/src/sealed.rs`. This gives it what it needs and nothing
//! else: the maker's library with its own libraries and signed program, four devices, copies of this
//! TV's PlayReady certificates and keys in memory that only it can see, and the folder that keeps the
//! library's key file and licence store, see `prkept`. The owner of the TV puts the files into
//! `IDENTITY`, which stays root's alone. Without one of them the check still runs, and the library
//! says what it misses. It takes no licence and talks to nobody. Close the streaming apps
//! and Cast first: the chip has one user at a time.
//!
//! A visit to Netflix or Prime Video starts the same process with `playready serve`, see `start`: it
//! answers the licence calls of Netflix's program or of Amazon's server, and Base's questions to open
//! packets, until one of the two is gone. Its
//! words go where this program's standard error goes. It starts only if the owner has put the files
//! into `IDENTITY`.
use crate::cage::{self, check as done, mount};
use crate::prkept;
use lumo_line::streaming::{self, FOLDER, PLAYREADY_HOME};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, chown};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// What goes between the program and the process.
#[path = "../../playready/src/wire.rs"]
#[allow(dead_code)]
mod wire;
pub use wire::PROGRAM_FILE;

/// The word that asks for the check.
pub const CHECK: &str = "playready-check";
/// The process's own user. No network rule names it.
const USER: u32 = 26211;
/// The maker's libraries that are not in `/lib`, the one with the functions first.
pub const LIBRARIES: [&str; 6] = [
    "libplayready2tee.so",
    "libarmorgate.so",
    "libarmorutil.so",
    "librmchannel.so",
    "libllad.so",
    "libgbus.so",
];
/// Signed by the maker for the sealed part of the chip, which checks that before it runs.
pub const PROGRAM: &str = "xtask_playready.aload";
/// Lumo's library, in the extra's folder.
const OURS: &str = "oem/libplayready_lumo.so";
/// The TV's PlayReady files, as its owner put them there.
const IDENTITY: &str = "/data/lumo-extras/identity/playready";
/// Each file of `IDENTITY` and where the process finds its copy. The library opens `keyfile.dat`
/// itself, in its own folder, and asks for the others, see `playready/src/credential.rs`.
const FILES: [(&str, &str); 5] = [
    ("devcerttemplate.dat.enc", "/data/identity"),
    ("priv.dat.enc", "/data/identity"),
    ("bgroupcert.dat.enc", "/data/identity"),
    ("zgpriv.dat.enc", "/data/identity"),
    ("keyfile.dat", "/data/drm"),
];
const LARGEST: u64 = 64 << 10;
/// Where the process finds the maker's files.
const CHIP: &str = "/system/chip";
const DEVICES: [&str; 4] = ["armorgate", "hidtvreg", "null", "urandom"];
/// Longer than the library and the chip take to start.
const LONGEST: Duration = Duration::from_secs(60);

/// Start PlayReady in its own process and wait for it to end it again.
#[allow(
    clippy::print_stdout,
    reason = "somebody at a login asks, not the base"
)]
pub fn check(folder: Option<&str>) -> Result<()> {
    // SAFETY: this program has one thread. The calls only change what it and its children see.
    done(unsafe { libc::unshare(libc::CLONE_NEWNS) })?;
    mount("none", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?;
    let mut command = process(folder.unwrap_or(FOLDER), "check", &[])?;
    command.stdin(Stdio::null());
    let mut child = command.spawn()?;
    let late = Instant::now() + LONGEST;
    let ended = loop {
        if let Some(ended) = child.try_wait()? {
            break ended;
        }
        if Instant::now() >= late {
            child.kill()?;
            child.wait()?;
            return Err(Error::other(
                "the process for PlayReady did not end in time",
            ));
        }
        sleep(Duration::from_millis(50));
    };
    println!("the process ended: {ended}");
    if !ended.success() {
        return Err(Error::other("PlayReady did not start"));
    }
    Ok(())
}

/// Start the process for a visit. `program` is its end of the connection to the program that shows
/// the film, `base` the one of Base's `Opener`, and `others` are files that it must not have. Nothing
/// if the owner has not put PlayReady files on the TV.
pub fn start(
    folder: &str,
    program: OwnedFd,
    base: OwnedFd,
    others: &[libc::c_int],
) -> Result<Option<Child>> {
    if !Path::new(IDENTITY).is_dir() {
        return Ok(None);
    }
    let mut command = process(folder, "serve", others)?;
    // It takes both over before it has the maker's library print anything, see `sealed`.
    command
        .stdin(Stdio::from(base))
        .stdout(Stdio::from(std::io::stderr().as_fd().try_clone_to_owned()?))
        .stderr(Stdio::from(program));
    command.spawn().map(Some)
}

/// The process as `WORD` asks for it, in a view and as a user of its own.
fn process(folder: &str, word: &str, others: &[libc::c_int]) -> Result<Command> {
    let original = Path::new(streaming::original());
    let mut files: Vec<PathBuf> = LIBRARIES
        .iter()
        .map(|name| original.join("lib").join(name))
        .collect();
    files.push(original.join("misc/xtask").join(PROGRAM));
    files.push(Path::new(folder).join(OURS));
    if let Some(file) = files.iter().find(|file| !file.is_file()) {
        let why = format!("{} is not there", file.display());
        return Err(Error::new(ErrorKind::NotFound, why));
    }
    let mut identity = identity(Path::new(IDENTITY))?;
    // The key file does not go into memory: it starts the folder that stays, see `prkept`.
    let keys = identity
        .iter()
        .position(|(at, _)| at.ends_with("/keyfile.dat"))
        .map(|at| identity.swap_remove(at).1);
    let home = Path::new(FOLDER).join(PLAYREADY_HOME);
    let kept = prkept::ready(&home, keys.as_deref(), USER)?.then_some(home);
    let mut command = Command::new("/lib/ld-linux-armhf.so.3");
    command
        .arg(format!("{CHIP}/libplayready_lumo.so"))
        .args(["playready", word])
        .arg(format!("{CHIP}/{}", LIBRARIES[0]))
        .env_clear()
        .env("LD_LIBRARY_PATH", format!("{CHIP}:/lib"))
        // The names are the maker's.
        .env("_XTASK_PATH_ENV_VAR_", CHIP)
        .env("_DRM_ROPATH_ENV_VAR_", "/data/drm")
        .current_dir("/");
    let others = others.to_vec();
    let space = move || {
        for file in &others {
            // SAFETY: nothing of this process uses these files.
            unsafe { libc::close(*file) };
        }
        shut_in(&files, &identity, kept.as_deref())?;
        cage::change_user(USER)
    };
    // SAFETY: this program has one thread, so no lock is taken at the time of the fork.
    unsafe { command.pre_exec(space) };
    Ok(command)
}

/// The files that are there, read while this program still has the right to, and where each goes.
fn identity(from: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let mut all = Vec::new();
    for (name, folder) in FILES {
        let file = match File::open(from.join(name)) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                eprintln!("lumo-streaming: not there: {name}");
                continue;
            }
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        file.take(LARGEST + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LARGEST {
            return Err(Error::other(format!("{name} is too long")));
        }
        all.push((format!("{folder}/{name}"), bytes));
    }
    Ok(all)
}

/// Build what the process sees. It has all rights still.
fn shut_in(files: &[PathBuf], identity: &[(String, Vec<u8>)], kept: Option<&Path>) -> Result<()> {
    // SAFETY: the call only changes what this process sees.
    done(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWNET | libc::CLONE_NEWIPC) })?;
    // The files are taken hold of here, before the folders that they are in get covered.
    let held = files.iter().map(File::open).collect::<Result<Vec<_>>>()?;
    let kept = kept.map(File::open).transpose()?;
    let numbers = DEVICES.map(|name| fs::metadata(format!("/dev/{name}")).map(|it| it.rdev()));
    let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
    let own = quiet | libc::MS_NODEV;
    let seen = libc::MS_NOSUID | libc::MS_NODEV;
    mount("tmpfs", "/system", "tmpfs", seen, "size=64k,mode=755")?;
    fs::create_dir(CHIP)?;
    for (path, file) in files.iter().zip(&held) {
        let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
        let at = format!("{CHIP}/{}", name.display());
        File::create(&at)?;
        cage::read_only(&format!("/proc/self/fd/{}", file.as_raw_fd()), &at)?;
    }
    mount("tmpfs", "/dev", "tmpfs", quiet, "size=64k,mode=755")?;
    for (name, number) in DEVICES.iter().zip(numbers) {
        match number {
            Ok(number) => cage::device(&format!("/dev/{name}"), number, USER)?,
            Err(error) => eprintln!("lumo-streaming: no /dev/{name}: {error}"),
        }
    }
    mount("tmpfs", "/tmp", "tmpfs", own, "size=64k,mode=1777")?;
    // Copies of the TV's files, gone with the process.
    mount("tmpfs", "/data", "tmpfs", own, "size=2m,mode=755")?;
    for folder in ["/data/identity", "/data/drm"] {
        DirBuilder::new().mode(0o700).create(folder)?;
        chown(folder, Some(USER), Some(USER))?;
    }
    for (at, bytes) in identity {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(0o400);
        options.open(at)?.write_all(bytes)?;
        chown(at, Some(USER), Some(USER))?;
    }
    if let Some(home) = kept {
        let source = format!("/proc/self/fd/{}", home.as_raw_fd());
        mount(&source, "/data/drm", "", libc::MS_BIND, "")?;
        mount(
            "",
            "/data/drm",
            "",
            libc::MS_BIND | libc::MS_REMOUNT | own,
            "",
        )?;
    }
    // Every other folder of the TV, `/protected` among them.
    cage::cover_the_rest()
}
