// SPDX-License-Identifier: GPL-2.0-or-later
//! Starts private helpers for the receiver: the signer, the screen, the player and the one of `seal`.
//!
//! Each begins in the space that `main` has made for the receiver and gets one of its own from
//! there: no network, no rights, and only the devices that it needs. The receiver has none of these
//! devices. Each helper gets a private socket from the receiver as its standard input.
//! The player and screen can also exchange one uncompressed frame at a time.
use super::{check, device, give_up_rights, mount};
use std::fs;
use std::io::{ErrorKind, Result};
use std::os::fd::{FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

/// Signs with the TV's certificate. The key is wrapped for this one chip, which alone can open it.
/// `hidtvreg` opens every register of the chip and `armorgate` leads to its sealed part. The
/// maker's library asks for a signature through both.
pub const SIGNER: Helper = Helper {
    program: "/cast/oem/lumo-cast-sign",
    arguments: &["/protected/cast_auth/client_priv_key.bin.enc"],
    devices: &["armorgate", "hidtvreg"],
    ..Helper::PLAIN
};
/// Shows the receiver's pictures, see `screen`.
pub const SCREEN: Helper = Helper {
    program: crate::MYSELF,
    arguments: &[crate::screen::ARGUMENT],
    devices: &["hidtv2dge"],
    ..Helper::PLAIN
};

#[cfg(feature = "software-video")]
pub const PLAYER: Helper = Helper {
    program: crate::MYSELF,
    arguments: &[crate::player::ARGUMENT],
    ..Helper::PLAIN
};

pub struct Helper {
    pub program: &'static str,
    pub arguments: &'static [&'static str],
    pub devices: &'static [&'static str],
    /// Its environment, besides the folders of the libraries.
    pub settings: &'static [(&'static str, &'static str)],
    /// What else changes in the space of this one alone. It still has all rights then.
    pub space: fn() -> Result<()>,
}

/// A helper with the numbers of its devices, from before the receiver's `/dev` covers them.
pub struct Ready {
    #[cfg(feature = "gpu-video")]
    pub renderer: Option<crate::gpu::Pipes>,
    helper: Helper,
    devices: Vec<(String, u64)>,
}

/// Keep the launcher's files open for its own use. Only standard
/// streams and the connections selected in each child's pre_exec
/// may cross an exec. The launcher has one thread until then.
pub fn private_files() -> Result<()> {
    for entry in fs::read_dir("/proc/self/fd")? {
        let fd = entry?
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<RawFd>().ok())
            .ok_or(ErrorKind::InvalidData)?;
        if fd > 2 {
            mark_private(fd)?;
        }
    }
    Ok(())
}

fn mark_private(fd: RawFd) -> Result<()> {
    // SAFETY: only query and set descriptor flags in this process.
    // The descriptor table cannot change while we walk it.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        check(flags)?;
        if flags & libc::FD_CLOEXEC == 0 {
            check(libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC))?;
        }
    }
    Ok(())
}

impl Helper {
    const PLAIN: Self = Self {
        program: "",
        arguments: &[],
        devices: &[],
        settings: &[],
        space: || Ok(()),
    };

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
            #[cfg(feature = "gpu-video")]
            renderer: None,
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
        let child = self.spawn(
            ours,
            words,
            #[cfg(feature = "software-video")]
            None,
        )?;
        Ok((child, receivers))
    }

    pub fn spawn(
        self,
        ours: OwnedFd,
        words: Option<OwnedFd>,
        #[cfg(feature = "software-video")] images: Option<crate::pictures::Channel>,
    ) -> Result<Child> {
        let mut command = Command::new(self.helper.program);
        command
            .args(self.helper.arguments)
            .env_clear()
            .env("LD_LIBRARY_PATH", "/cast/oem:/lib")
            .envs(self.helper.settings.iter().copied())
            .current_dir("/")
            .stdin(Stdio::from(ours))
            .stdout(words.map_or_else(Stdio::null, Stdio::from));
        #[cfg(feature = "software-video")]
        if let Some(channel) = &images {
            channel.prepare(&mut command);
        }
        #[cfg(feature = "gpu-video")]
        if let Some(gpu) = &self.renderer {
            gpu.prepare(&mut command);
        }
        let space = move || {
            #[cfg(feature = "gpu-video")]
            if let Some(gpu) = &self.renderer {
                gpu.inherit()?;
            }
            #[cfg(feature = "software-video")]
            if let Some(channel) = &images {
                channel.inherit()?;
            }
            self.shut_in()?;
            give_up_rights()
        };
        // SAFETY: this program has one thread, so no lock is taken at the time of the fork.
        unsafe { command.pre_exec(space) };
        command.spawn()
    }

    fn shut_in(&self) -> Result<()> {
        // SAFETY: the call only changes what this process sees.
        check(unsafe {
            libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWIPC | libc::CLONE_NEWNET)
        })?;
        // The receiver keeps the /dev that it has. This one covers it for the helper alone.
        let quiet = libc::MS_NOSUID | libc::MS_NOEXEC;
        mount("tmpfs", "/dev", "tmpfs", quiet, "size=64k,mode=755")?;
        // Only the compositor's client needs temporary space. Its one
        // unlinked BGRA page is 8,294,400 bytes. Keep it out of both
        // the receiver's files and the helpers' device directories.
        #[cfg(feature = "gpu-video")]
        if self.renderer.is_some() {
            let options = format!(
                "size={},mode=0700,uid={}",
                crate::frames::FRAME,
                crate::USER
            );
            mount("tmpfs", "/tmp", "tmpfs", quiet | libc::MS_NODEV, &options)?;
        }
        self.devices
            .iter()
            .try_for_each(|(path, number)| device(path, *number))?;
        (self.helper.space)()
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;

    #[test]
    fn only_the_launcher_keeps_a_login_file() -> Result<()> {
        let file = fs::File::open("/dev/null")?;
        // SAFETY: F_DUPFD supplies a new owned descriptor with
        // close-on-exec cleared. Keep it away from command stdio.
        let extra = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD, 70) };
        check(extra)?;
        // SAFETY: the duplicate belongs to this test alone.
        let handle = unsafe { OwnedFd::from_raw_fd(extra) };
        let visible = || {
            Command::new("/bin/sh")
                .args(["-c", &format!("test -e /proc/self/fd/{extra}")])
                .status()
                .map(|status| status.success())
        };
        assert!(visible()?);
        mark_private(handle.as_raw_fd())?;
        mark_private(handle.as_raw_fd())?;
        assert!(!visible()?);
        fs::File::from(handle).metadata()?;
        Ok(())
    }
}
