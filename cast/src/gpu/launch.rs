// SPDX-License-Identifier: GPL-2.0-or-later
//! Start the optional renderer in its own copy of the launcher's private
//! mount namespace. The receiver never sees the staging files or sockets.
use super::Pipes;
use crate::{check, mount};
use std::fs::{self, File};
use std::io::{ErrorKind, Result, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

#[cfg(all(target_arch = "arm", cast_gpu_assets))]
const FILES: [&[u8]; 3] = [
    include_bytes!(concat!(env!("LUMO_CAST_GPU"), "/boot")),
    include_bytes!(concat!(env!("LUMO_CAST_GPU"), "/renderer")),
    include_bytes!(concat!(env!("LUMO_CAST_GPU"), "/liblumo_window.so")),
];
#[cfg(not(all(target_arch = "arm", cast_gpu_assets)))]
const FILES: [&[u8]; 3] = [&[]; 3];

const FOLDER: &str = "/data/lumo/gpu";
const DRIVER: &str = "/cast/oem/libMali.so";
const TARGET: &str = "/data/lumo/gpu/libMali.so";
const PRIVATE: libc::c_ulong = libc::MS_NOSUID | libc::MS_NODEV;

pub struct Service(Child);

impl Drop for Service {
    fn drop(&mut self) {
        let child = &mut self.0;
        // Match the Web renderer's 250 ms grace for EGL cleanup on EOF.
        for _ in 0..25 {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // SAFETY: this is our own unreaped child. Its PID cannot be
        // reused. The supervisor keeps its locks until it reaps EGL.
        unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
        let _ = child.wait();
    }
}

fn stage() -> Result<(Service, Pipes)> {
    fs::create_dir("/data/lumo")?;
    fs::create_dir(FOLDER)?;
    for (name, bytes) in ["boot", "renderer", "liblumo_window.so"]
        .into_iter()
        .zip(FILES)
    {
        File::options()
            .write(true)
            .create_new(true)
            .mode(0o555)
            .open(format!("{FOLDER}/{name}"))?
            .write_all(bytes)?;
    }
    // The source is a regular file in the read-only Cast image. Only
    // create an empty mount point here. Never copy the owner's library.
    File::create_new(TARGET)?;
    mount(DRIVER, TARGET, "", libc::MS_BIND, "").map_err(|e| e.kind())?;
    let flags = libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | PRIVATE;
    mount("", TARGET, "", flags, "").map_err(|e| e.kind())?;

    // boot verifies the lease against ../.., holds it while the renderer
    // is alive and closes it before the driver is loaded in the new root.
    let lease = File::open("/data")?;
    let fd = lease.as_raw_fd();
    if fd <= 2 {
        return Err(ErrorKind::InvalidInput.into());
    }
    let (wire, input) = UnixStream::pair()?;
    let (flips, adapter) = UnixStream::pair()?;
    let mut command = Command::new("/data/lumo/gpu/boot");
    command
        .arg(fd.to_string())
        .current_dir(FOLDER)
        .env_clear()
        .stdin(OwnedFd::from(input))
        .stdout(OwnedFd::from(adapter))
        .stderr(Stdio::null());
    let parent = std::process::id();
    // SAFETY: one thread before fork. Only system calls on the child's
    // own namespace, session and descriptor table before exec. The exec
    // handshake completes before the launcher covers /dev and /data.
    unsafe {
        command.pre_exec(move || {
            crate::end_with_parent()?;
            if libc::getppid() as u32 != parent {
                return Err(std::io::Error::from_raw_os_error(libc::EPIPE));
            }
            check(libc::unshare(libc::CLONE_NEWNS))?;
            check(libc::setsid())?;
            // private_files covered the login before staging. Only
            // the lease survives alongside the renderer's stdio.
            check(libc::fcntl(fd, libc::F_SETFD, 0))
        });
    }
    let service = Service(command.spawn()?);
    Ok((
        service,
        Pipes {
            wire,
            flips,
            previous: None,
        },
    ))
}

pub fn start() -> Result<(Service, Pipes)> {
    if FILES.iter().any(|bytes| bytes.is_empty()) {
        return Err(ErrorKind::Unsupported.into());
    }
    if !fs::symlink_metadata("/cast/oem")?.is_dir() || !fs::symlink_metadata(DRIVER)?.is_file() {
        return Err(ErrorKind::InvalidData.into());
    }
    // The launcher already made the mount tree private. Limit temporary
    // storage to the three embedded files rounded to the TV's page size.
    let size: usize = FILES
        .iter()
        .map(|bytes| bytes.len().next_multiple_of(4096))
        .sum();
    let options = format!("size={size},mode=0700");
    mount("tmpfs", "/data", "tmpfs", PRIVATE, &options)?;
    let result = stage();
    // SAFETY: only detach the temporary mount just created here, even
    // after a staging error. A successful child already has its own copy.
    check(unsafe { libc::umount2(c"/data".as_ptr(), libc::MNT_DETACH) })?;
    result
}
