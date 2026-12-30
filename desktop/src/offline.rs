// SPDX-License-Identifier: GPL-2.0-or-later
//! No outside links, resolver, forwarding or upstream sockets. Check the
//! private namespace before the launcher can give any application control.
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;

fn require(ok: bool) -> Result<()> {
    ok.then_some(())
        .ok_or_else(|| ErrorKind::PermissionDenied.into())
}

fn check(n: i32) -> Result<i32> {
    if n < 0 {
        Err(Error::last_os_error())
    } else {
        Ok(n)
    }
}

fn verify(devices: &str, mut flags: impl FnMut(&str) -> Result<i32>) -> Result<()> {
    let mut lo = false;
    let mut sit = false;
    let mut lines = devices.lines();
    require(
        lines
            .next()
            .is_some_and(|line| line.contains("Receive") && line.contains("Transmit")),
    )?;
    require(lines.next().is_some_and(|line| line.contains("bytes")))?;
    for line in lines {
        let (name, _) = line.split_once(':').ok_or(ErrorKind::InvalidData)?;
        match name.trim() {
            "lo" if !lo => {
                let state = flags("lo")?;
                require(state & libc::IFF_LOOPBACK != 0 && state & libc::IFF_UP == 0)?;
                lo = true;
            }
            // 3.10 sometimes creates a dormant IPv6 tunnel on its own.
            "sit0" if !sit => {
                require(flags("sit0")? & libc::IFF_UP == 0)?;
                sit = true;
            }
            _ => return Err(ErrorKind::PermissionDenied.into()),
        }
    }
    require(lo)
}

fn interface(socket: &OwnedFd, name: &str) -> Result<libc::ifreq> {
    // SAFETY: only fixed, short interface names and a NUL-filled request.
    let mut req: libc::ifreq = unsafe { std::mem::zeroed() };
    for (dst, src) in req.ifr_name.iter_mut().zip(name.bytes()) {
        *dst = src as _;
    }
    // SAFETY: the descriptor and the ifreq are live for this ioctl.
    check(unsafe { libc::ioctl(socket.as_raw_fd(), libc::SIOCGIFFLAGS as _, &mut req) })?;
    Ok(req)
}

/// Only in a process with a single thread: the monitor, a tab's child or `repair`. `extra`
/// names more namespaces to leave. Not even the loopback is up afterwards. No interface of
/// the TV changes.
pub(super) fn isolate(extra: i32) -> Result<()> {
    let outer = fs::File::open("/proc/self/ns/net")?;
    // SAFETY: this child has not spawned any workload threads.
    check(unsafe { libc::unshare(extra | libc::CLONE_NEWNET) })?;
    require(outer.metadata()?.ino() != fs::metadata("/proc/self/ns/net")?.ino())?;
    // SAFETY: acquire one new, unbound control socket in this namespace.
    let socket = unsafe {
        OwnedFd::from_raw_fd(check(libc::socket(
            libc::AF_INET,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
            0,
        ))?)
    };
    verify(&fs::read_to_string("/proc/self/net/dev")?, |name| {
        let req = interface(&socket, name)?;
        // SAFETY: SIOCGIFFLAGS filled the flags member.
        Ok(unsafe { req.ifr_ifru.ifru_flags } as i32)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_external_links_and_missing_or_ambiguous_loopback() {
        let read = |name: &str| Ok(if name == "lo" { libc::IFF_LOOPBACK } else { 0 });
        let header = "Inter-| Receive | Transmit\n face |bytes\n";
        let down = format!("{header} lo: 0\n sit0: 0\n");
        assert!(verify(&down, read).is_ok());
        for bad in [
            "",
            " lo: 0\n lo: 0",
            "sit0: 0",
            " lo: 0\n eth0: 0",
            "lo: 0\n wlan0: 0",
            "lo: 0\nmalformed",
        ] {
            assert!(verify(&format!("{header}{bad}"), read).is_err());
        }
        assert!(verify("lo: 0", read).is_err());
        assert!(verify(&down, |_| Ok(0)).is_err());
        assert!(verify(&down, |_| Err(ErrorKind::InvalidData.into())).is_err());
        assert!(
            verify(&down, |n| Ok(if n == "lo" {
                libc::IFF_LOOPBACK
            } else {
                libc::IFF_UP
            }))
            .is_err()
        );
    }

    #[test]
    fn a_loopback_that_is_up_is_refused() {
        let lo = "Inter-| Receive | Transmit\n face |bytes\n lo: 0";
        assert!(verify(lo, |_| Ok(libc::IFF_LOOPBACK)).is_ok());
        assert!(verify(lo, |_| Ok(libc::IFF_LOOPBACK | libc::IFF_UP)).is_err());
    }
}
