// SPDX-License-Identifier: GPL-2.0-or-later
//! Starts `lumo-cast-sign`, the only process of the receiver that reaches the chip.
//!
//! It begins in the space that `main` has made for the receiver, with the libraries and the wrapped
//! key, and gets one of its own from there: no network, and the two devices that the receiver does
//! not have. The receiver holds the other end of its only connection. It ends with `lumo-cast`, or
//! when the receiver is gone.
use super::{check, device, give_up_rights, mount};
use std::fs;
use std::io::Result;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

const PROGRAM: &str = "/cast/oem/lumo-cast-sign";
/// Wrapped for this one chip, which alone can open it.
const KEY: &str = "/protected/cast_auth/client_priv_key.bin.enc";
/// `hidtvreg` opens every register of the chip and `armorgate` leads to its sealed part. The
/// maker's library asks for a signature through both.
const DEVICES: [&str; 2] = ["armorgate", "hidtvreg"];

/// The numbers of the devices, from before the receiver's `/dev` covers them.
pub struct Chip(Vec<(String, u64)>);

impl Chip {
    pub fn find() -> Self {
        let number = |name: &&str| {
            let path = format!("/dev/{name}");
            match fs::metadata(&path) {
                Ok(about) => Some((path, about.rdev())),
                Err(error) => {
                    eprintln!("lumo-cast: no {path}: {error}");
                    None
                }
            }
        };
        Self(DEVICES.iter().filter_map(number).collect())
    }

    /// Start it. The answer is its end of the connection for the receiver, too.
    pub fn start(self) -> Result<(Child, OwnedFd)> {
        let (ours, receivers) = connection()?;
        let mut command = Command::new(PROGRAM);
        command
            .arg(KEY)
            .env_clear()
            .env("LD_LIBRARY_PATH", "/cast/oem:/lib")
            .current_dir("/")
            .stdin(Stdio::from(ours))
            .stdout(Stdio::null());
        let space = move || {
            self.shut_in()?;
            give_up_rights()
        };
        // SAFETY: this program has one thread, so no lock is taken at the time of the fork.
        unsafe { command.pre_exec(space) };
        Ok((command.spawn()?, receivers))
    }

    fn shut_in(&self) -> Result<()> {
        // SAFETY: the call only changes what this process sees.
        check(unsafe {
            libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWIPC | libc::CLONE_NEWNET)
        })?;
        // The receiver keeps the /dev that it has. This one covers it for the signer alone.
        let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
        mount("tmpfs", "/dev", "tmpfs", quiet, "size=64k,mode=755")?;
        self.0
            .iter()
            .try_for_each(|(path, number)| device(path, *number))
    }
}

/// Each message arrives as a whole or not at all.
fn connection() -> Result<(OwnedFd, OwnedFd)> {
    let mut ends = [0; 2];
    let kind = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC;
    // SAFETY: the kernel writes two numbers, and nobody else has these files yet.
    unsafe {
        check(libc::socketpair(libc::AF_UNIX, kind, 0, ends.as_mut_ptr()))?;
        Ok((OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])))
    }
}
