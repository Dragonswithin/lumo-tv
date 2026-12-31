// SPDX-License-Identifier: GPL-2.0-or-later
//! Netflix's sealed part: starts `lumo-webcrypto`, the helper between the TV's Netflix program and its
//! signed program in the chip, with a view of its own, and checks on a TV that it works.
//!
//! What the helper does is in `webcrypto/src/sealed.rs`. This gives it what it needs and nothing else:
//! the maker's libraries and the signed program, read where the original has them, and four devices.
//! The program's end of the connection belongs at `lumo_webcrypto::client::FILE`, and its launcher
//! shows it `libwebcrypto.so` under the maker's four names. The identity is not the helper's: the
//! program reads that file itself, still encrypted, so its launcher shows it, read-only.
//!
//! `lumo-streaming webcrypto-check [FOLDER]` starts the helper, has the signed program loaded and taken out
//! again, and says what each step answers. It reads no identity and nothing protected, and sends
//! nothing to the signed program. Close the streaming apps first: the chip has one user at a time.
use crate::cage::{self, check as done, mount};
use crate::seal::Running;
use lumo_line::streaming::{self, FOLDER};
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use webcrypto::client::{Client, Connection};
use webcrypto::wire::{OK, SLOT};

/// The word that asks for the check.
pub const CHECK: &str = "webcrypto-check";
/// The helper's own user. No network rule names it.
const USER: u32 = 26209;
/// The maker's libraries that are not in `/lib`.
pub const LIBRARIES: [&str; 8] = [
    "libarmorgate.so",
    "libarmorutil.so",
    "librmchannel.so",
    "libllad.so",
    "libgbus.so",
    "libCPUComm.so",
    "libUtility.so",
    PROPERTIES,
];
/// `libUtility.so` opens this one while it starts, by its full path in the original's folder. What it
/// needs itself is in `/lib`.
const PROPERTIES: &str = "libcutils.so";
/// Signed by the maker for the sealed part of the chip, which checks that before it runs.
pub const PROGRAM: &str = "xtask_webcrypto_NativeNf.aload";
/// Lumo's library, in the extra's folder.
const OURS: &str = "oem/libwebcrypto.so";
/// Where the helper finds the files.
const CHIP: &str = "/system/chip";
const ORIGINALS: &str = "/system/lib";
const DEVICES: [&str; 4] = ["armorgate", "hidtvreg", "cpu_comm", "null"];

/// Start the helper in the TV's own view of its files. `connection` is its end of the program's
/// connection, one that keeps messages apart. `others` are the program's files, which the helper
/// must not have.
pub fn start(folder: &str, connection: OwnedFd, others: &[libc::c_int]) -> Result<Running> {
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
    let mut command = Command::new("/lib/ld-linux-armhf.so.3");
    command
        .arg(format!("{CHIP}/libwebcrypto.so"))
        .arg("webcrypto")
        .arg(CHIP)
        .arg(format!("{CHIP}/{PROGRAM}"))
        .env_clear()
        .env("LD_LIBRARY_PATH", format!("{CHIP}:/lib"))
        .current_dir("/")
        .stdin(Stdio::from(connection))
        .stdout(Stdio::null());
    let others = others.to_vec();
    let space = move || {
        for file in &others {
            // SAFETY: nothing of this process uses these files.
            unsafe { libc::close(*file) };
        }
        shut_in(&files)?;
        cage::change_user(USER)
    };
    // SAFETY: this program has one thread, so no lock is taken at the time of the fork.
    unsafe { command.pre_exec(space) };
    command.spawn().map(Running)
}

/// Build what the helper sees. It has all rights still.
fn shut_in(files: &[PathBuf]) -> Result<()> {
    // SAFETY: the call only changes what this process sees.
    done(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWNET | libc::CLONE_NEWIPC) })?;
    // The files are taken hold of here, before the folders that they are in get covered.
    let held = files.iter().map(File::open).collect::<Result<Vec<_>>>()?;
    let numbers = DEVICES.map(|name| fs::metadata(format!("/dev/{name}")).map(|it| it.rdev()));
    let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
    let seen = libc::MS_NOSUID | libc::MS_NODEV;
    mount("tmpfs", "/system", "tmpfs", seen, "size=64k,mode=755")?;
    for folder in [CHIP, ORIGINALS] {
        fs::create_dir(folder)?;
    }
    for (path, file) in files.iter().zip(&held) {
        let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
        let folder = if name == PROPERTIES { ORIGINALS } else { CHIP };
        let at = format!("{folder}/{}", name.display());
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
    // The memory's library keeps a file of its own here.
    let own = quiet | libc::MS_NODEV;
    mount("tmpfs", "/tmp", "tmpfs", own, "size=16k,mode=1777")?;
    mount("tmpfs", "/data", "tmpfs", own, "size=4k,mode=755")?;
    // Every other folder of the TV, `/protected` among them.
    cage::cover_the_rest()
}

/// Load the signed program and take it out again, and print what each step answers.
#[allow(
    clippy::print_stdout,
    reason = "somebody at a login asks, not the base"
)]
pub fn check(folder: Option<&str>) -> Result<()> {
    // SAFETY: this program has one thread. The calls only change what it and its children see.
    done(unsafe { libc::unshare(libc::CLONE_NEWNS) })?;
    mount("none", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?;
    let mut ends = [0; 2];
    // SAFETY: the kernel writes two numbers, which are new files of this process.
    let (ours, theirs) = unsafe {
        let kind = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC;
        done(libc::socketpair(libc::AF_UNIX, kind, 0, ends.as_mut_ptr()))?;
        (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1]))
    };
    let mut helper = start(folder.unwrap_or(FOLDER), theirs, &[])?;
    let mut client = Client::new(Connection(ours));
    let memory = client.malloc(4096);
    println!(
        "memory of the chip: {}",
        if memory.is_some() { "yes" } else { "no" }
    );
    let loaded = client.load(SLOT);
    println!("load_xtask answers {loaded}, {OK} is success");
    let unloaded = client.unload(SLOT);
    println!("unload_xtask answers {unloaded}, {OK} is success");
    drop(client);
    println!("the helper ended: {}", helper.0.wait()?);
    Ok(())
}
