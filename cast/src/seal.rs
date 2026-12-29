// SPDX-License-Identifier: GPL-2.0-or-later
//! Protected movies: starts `lumo-cast-seal`, the process with the sealed part of the chip.
//!
//! What it does is in the receiver's library, see `sealed.rs`. This gives it what it needs and nothing
//! else: the two devices, the maker's library with Widevine's signed program, this TV's own box of keys
//! as the maker has wrapped it, only to read, and an empty folder in memory for its table of licences. So
//! nothing of it stays on the TV. The receiver and the base each have a connection to it.
//!
//! It only starts if the base has left its connection and the receiver's folder has both of the maker's
//! files. Then the receiver finds Lumo's library in the place of the maker's one, see `licence.rs`. An
//! older base or folder, or a trial, has no protected movies, and everything is as it was.
//!
//! Without this process all other movies go on. So nobody starts it again if it ends too early.
use super::{USER, cover, ends_by, mount};
use crate::helper::{Helper, Ready};
use lumo_line::cast::seal::{OPENER, adopt};
use std::fs::{self, DirBuilder, File};
use std::io::Result;
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt, chown};
use std::path::Path;
use std::process::Child;
use std::time::{Duration, Instant};

/// Lumo's library, in the version of this program. The loader of the TV starts it as a program, too.
const OURS: &str = "/cast/oem/libcast_lumo.so";
/// The maker's one, where the receiver looks for it, and once more for the process.
const MAKERS: &str = "/cast/oem/liboemcrypto_libtee.so";
const LIBRARY: &str = "/cast/chip/liboemcrypto_libtee.so";
/// Signed by the maker for the sealed part of the chip, which checks that before it runs.
const PROGRAM: &str = "/cast/xtask/xtask_widevine.aload";
/// Wrapped for this one chip, which alone can open it.
const KEYS: &str = "/protected/widevine/kbox.bin.enc";
/// Where the process finds the keys, and the folder for its table.
const BOX: &str = "/data/box";
const TABLE: &str = "/data/table";
/// The table has 12,000 bytes at most.
const ROOM: &str = "size=256k,mode=755";
/// It writes the table once more and tells the chip that this was all.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// The maker's library asks for all that it needs through these two devices.
const HELPER: Helper = Helper {
    program: "/lib/ld-linux-armhf.so.3",
    arguments: &[OURS, "seal", LIBRARY],
    devices: &["armorgate", "hidtvreg", "null"],
    // The names are the maker's. The last one needs its slash.
    settings: &[
        ("WV_XTASK_FILE", PROGRAM),
        ("WV_KBOX_PATH", BOX),
        ("WV_UT_PATH", "/data/table/"),
    ],
    space,
};

/// The base's connection and the numbers of the devices, from before the receiver's `/dev` covers them.
pub struct Found {
    opener: OwnedFd,
    helper: Ready,
}

pub fn find() -> Option<Found> {
    let number = std::env::var(OPENER).ok()?.parse().ok()?;
    Some(Found {
        opener: adopt(number)?,
        helper: HELPER.find(),
    })
}

pub struct Running(Child);

impl Found {
    /// Start the process once the receiver's space is there. The file is for the receiver.
    pub fn start(self) -> Option<(Running, OwnedFd)> {
        let is_missing = |file: &&&str| !Path::new(file).is_file();
        if let Some(file) = [LIBRARY, PROGRAM, KEYS].iter().find(is_missing) {
            eprintln!("lumo-cast: no protected movies without {file}");
            return None;
        }
        let started = cover(MAKERS, OURS).and_then(|()| self.helper.start(Some(self.opener)));
        match started {
            Ok((child, connection)) => Some((Running(child), connection)),
            Err(error) => {
                eprintln!("lumo-cast: no protected movies: {error}");
                None
            }
        }
    }
}

impl Running {
    /// Wait for its end, after the receiver is gone.
    pub fn end(mut self) -> Result<()> {
        if !ends_by(&mut self.0, Instant::now() + LAST_WORDS)? {
            eprintln!("lumo-cast: the process for protected movies did not end in time");
            self.0.kill()?;
            self.0.wait()?;
        }
        Ok(())
    }
}

/// What the process sees besides: its two folders instead of the receiver's data, and nothing more of
/// the TV's own data than the keys.
fn space() -> Result<()> {
    let own = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    mount("tmpfs", "/data", "tmpfs", own, ROOM)?;
    fs::create_dir(BOX)?;
    let keys = Path::new(BOX).join("kbox.bin.enc");
    File::create(&keys)?;
    cover(keys.to_str().unwrap_or_default(), KEYS)?;
    DirBuilder::new().mode(0o700).create(TABLE)?;
    chown(TABLE, Some(USER), Some(USER))?;
    let empty = own | libc::MS_RDONLY;
    mount("tmpfs", "/protected", "tmpfs", empty, "size=4k,mode=755")
}
