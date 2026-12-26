// SPDX-License-Identifier: GPL-2.0-or-later
//! Starts the two processes that reach a device for the receiver: one signs, one shows pictures.
//!
//! Each begins in the space that `main` has made for the receiver and gets one of its own from
//! there: no network, no rights, and only the devices that it needs. The receiver has none of these
//! devices. It holds the other end of the helper's only connection, which is the helper's standard
//! input. A helper ends by itself when the receiver is gone.
use super::{check, device, give_up_rights, mount};
use std::fs;
use std::io::Result;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

/// Signs with the TV's certificate. The key is wrapped for this one chip, which alone can open it.
/// `hidtvreg` opens every register of the chip and `armorgate` leads to its sealed part. The
/// maker's library asks for a signature through both.
pub const SIGNER: Helper = Helper {
    program: "/cast/oem/lumo-cast-sign",
    argument: "/protected/cast_auth/client_priv_key.bin.enc",
    devices: &["armorgate", "hidtvreg"],
};
/// Shows the receiver's pictures, see `screen`.
pub const SCREEN: Helper = Helper {
    program: crate::MYSELF,
    argument: crate::screen::ARGUMENT,
    devices: &["hidtv2dge"],
};

pub struct Helper {
    program: &'static str,
    argument: &'static str,
    devices: &'static [&'static str],
}

/// A helper with the numbers of its devices, from before the receiver's `/dev` covers them.
pub struct Ready {
    helper: Helper,
    devices: Vec<(String, u64)>,
}

impl Helper {
    pub fn find(self) -> Ready {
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
        let devices = self.devices.iter().filter_map(number).collect();
        Ready {
            helper: self,
            devices,
        }
    }
}

impl Ready {
    /// Start it. The answer is its end of the connection for the receiver, too. `words` is a
    /// second connection, over which this program speaks with it, and becomes its standard output.
    pub fn start(self, words: Option<OwnedFd>) -> Result<(Child, OwnedFd)> {
        let (ours, receivers) = connection()?;
        let mut command = Command::new(self.helper.program);
        command
            .arg(self.helper.argument)
            .env_clear()
            .env("LD_LIBRARY_PATH", "/cast/oem:/lib")
            .current_dir("/")
            .stdin(Stdio::from(ours))
            .stdout(words.map_or_else(Stdio::null, Stdio::from));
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
        // The receiver keeps the /dev that it has. This one covers it for the helper alone.
        let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
        mount("tmpfs", "/dev", "tmpfs", quiet, "size=64k,mode=755")?;
        self.devices
            .iter()
            .try_for_each(|(path, number)| device(path, *number))
    }
}

/// Each message arrives as a whole or not at all.
pub fn connection() -> Result<(OwnedFd, OwnedFd)> {
    let mut ends = [0; 2];
    let kind = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC;
    // SAFETY: the kernel writes two numbers, and nobody else has these files yet.
    unsafe {
        check(libc::socketpair(libc::AF_UNIX, kind, 0, ends.as_mut_ptr()))?;
        Ok((OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])))
    }
}
