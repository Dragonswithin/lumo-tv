// SPDX-License-Identifier: GPL-2.0-or-later
//! Protected films: starts `lumo-cast-seal`, the only process that asks the sealed part of the chip,
//! with a view of its own.
//!
//! It works for the browser and for Cobalt, which both ask the same functions. What it does is in the
//! browser's library, which has `cast/src/sealed.rs`, the same as for the Cast receiver, see there.
//! This gives it what it needs and nothing else: the maker's library with its own libraries and
//! Widevine's signed program, this TV's box of keys as the maker has wrapped it, only to read, two
//! devices of the chip, and an empty folder in memory for its table of licences. The program gets
//! one end of a connection and never sees any of these.
//!
//! All of the maker's files are read where the original has them. Without one of them, or without the
//! base's connection, there are no protected films and everything else is as it was.
//!
//! The box of keys lies on the TV's protected partition, which the TV does not mount. The process
//! gets it mounted in its own mount space, only to read, takes the one file and lets go of the rest,
//! see `cast/src/protected.rs`. The browser and its helpers never have the partition.
//!
//! The receiver's process of this kind can only run after this one is gone. The base lets only one of
//! the two apps run.
use crate::cage::{self, check, mount};
use crate::protected;
use lumo_line::streaming;
use std::fs::{self, DirBuilder, File};
use std::io::{ErrorKind, Result};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Its own user, so that the browser can neither signal nor look into it.
const USER: u32 = 26206;
/// The maker's libraries that are not in `/lib`, the one with the functions first.
pub const LIBRARIES: [&str; 6] = [
    "liboemcrypto_libtee.so",
    "libarmorgate.so",
    "libarmorutil.so",
    "libgbus.so",
    "libllad.so",
    "librmchannel.so",
];
/// Signed by the maker for the sealed part of the chip, which checks that before it runs.
pub const PROGRAM: &str = "xtask_widevine.aload";
/// Wrapped for this one chip, which alone can open it.
const KEYS: &str = "/protected/widevine/kbox.bin.enc";
/// Lumo's library, in the extra's folder.
const OURS: &str = "oem/libstreaming.so";
/// Where the process finds the files, the keys and the folder for its table. All are its own.
const CHIP: &str = "/system/chip";
const BOX: &str = "/data/box";
const TABLE: &str = "/data/table";
/// The table has 12,000 bytes at most.
const ROOM: &str = "size=256k,mode=755";
/// The maker's library asks for all that it needs through the first two.
const DEVICES: [&str; 3] = ["armorgate", "hidtvreg", "null"];
/// It writes the table once more and tells the chip that this was all.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// A helper for a sealed part, which ends with its connection.
pub struct Running(pub Child);

/// Start the process in the TV's own view of its files, before the browser's cage hides them.
/// `questions` is its end of the browser's connection, `opener` that of the base's, and `others`
/// are the browser's files, which it must not have.
pub fn start(
    folder: &str,
    questions: OwnedFd,
    opener: OwnedFd,
    others: [libc::c_int; 4],
) -> Option<Running> {
    let original = Path::new(streaming::original());
    let mut files: Vec<_> = LIBRARIES
        .iter()
        .map(|name| original.join("lib").join(name))
        .collect();
    files.push(original.join("misc/xtask").join(PROGRAM));
    files.push(Path::new(folder).join(OURS));
    if let Some(file) = files.iter().find(|file| !file.is_file()) {
        eprintln!(
            "lumo-streaming: no protected films without {}",
            file.display()
        );
        return None;
    }
    let mut command = Command::new("/lib/ld-linux-armhf.so.3");
    command
        .arg(format!("{CHIP}/libstreaming.so"))
        .arg("seal")
        .arg(format!("{CHIP}/{}", LIBRARIES[0]))
        .env_clear()
        .env("LD_LIBRARY_PATH", format!("{CHIP}:/lib"))
        // The names are the maker's. The last one needs its slash.
        .env("WV_XTASK_FILE", format!("{CHIP}/{PROGRAM}"))
        .env("WV_KBOX_PATH", BOX)
        .env("WV_UT_PATH", format!("{TABLE}/"))
        .current_dir("/")
        .stdin(Stdio::from(questions))
        .stdout(Stdio::from(opener));
    let space = move || {
        // SAFETY: nothing of this process uses these files.
        for file in others {
            unsafe { libc::close(file) };
        }
        shut_in(&files)?;
        cage::change_user(USER)
    };
    // SAFETY: this program has one thread, so no lock is taken at the time of the fork.
    unsafe { command.pre_exec(space) };
    match command.spawn() {
        Ok(child) => Some(Running(child)),
        Err(error) => {
            eprintln!("lumo-streaming: no protected films: {error}");
            None
        }
    }
}

/// Build what the process sees. It has all rights still.
fn shut_in(files: &[std::path::PathBuf]) -> Result<()> {
    // SAFETY: the call only changes what this process sees.
    check(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWNET | libc::CLONE_NEWIPC) })?;
    // The files are taken hold of here, because a mount cannot come from another space, and before
    // the folders that they are in get covered.
    let held = files.iter().map(File::open).collect::<Result<Vec<_>>>()?;
    let is_mounted = !Path::new(KEYS).is_file();
    if is_mounted {
        protected::show()?;
    }
    let keys = File::open(KEYS)?;
    let numbers = DEVICES.map(|name| fs::metadata(format!("/dev/{name}")).map(|it| it.rdev()));
    let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
    let own = quiet | libc::MS_NODEV;
    mount(
        "tmpfs",
        "/system",
        "tmpfs",
        libc::MS_NOSUID | libc::MS_NODEV,
        "size=64k,mode=755",
    )?;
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
    mount("tmpfs", "/tmp", "tmpfs", own, "size=16k,mode=755")?;
    mount("tmpfs", "/data", "tmpfs", own, ROOM)?;
    fs::create_dir(BOX)?;
    let at = format!("{BOX}/kbox.bin.enc");
    File::create(&at)?;
    cage::read_only(&format!("/proc/self/fd/{}", keys.as_raw_fd()), &at)?;
    if is_mounted {
        // The one file stays, and the rest of the partition is gone from here.
        // SAFETY: the name ends with a 0.
        check(unsafe { libc::umount2(c"/protected".as_ptr(), libc::MNT_DETACH) })?;
    }
    DirBuilder::new().mode(0o700).create(TABLE)?;
    chown(TABLE, Some(USER), Some(USER))?;
    // Every other folder of the TV, `/protected` among them.
    cage::cover_the_rest()
}

impl Running {
    /// Wait for its end, after the browser is gone.
    pub fn end(mut self) -> Result<()> {
        let late = Instant::now() + LAST_WORDS;
        while self.0.try_wait()?.is_none() {
            if Instant::now() >= late {
                eprintln!("lumo-streaming: the process for protected films did not end in time");
                self.0.kill()?;
                self.0.wait()?;
                break;
            }
            sleep(Duration::from_millis(20));
        }
        Ok(())
    }
}
