// SPDX-License-Identifier: GPL-2.0-or-later
//! An empty network for the desktop, `repair` and each tab: no outside links, resolver,
//! forwarding or upstream sockets. It is checked before any application gets control.
//! `loopback` then turns on the one of a tab that has a relay (`browser::child`). All
//! others stay without one.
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

/// Only the loopback may be there, and it is `up` or not. Nothing else is up.
fn verify(devices: &str, up: bool, mut flags: impl FnMut(&str) -> Result<i32>) -> Result<()> {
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
                require(state & libc::IFF_LOOPBACK != 0 && (state & libc::IFF_UP != 0) == up)?;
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
    verify_own(&control()?, false)
}

/// Turns the loopback of this process's network on. Only after `isolate`, in the same
/// process. Afterwards it is the only interface that is up.
pub(super) fn loopback() -> Result<()> {
    let socket = control()?;
    verify_own(&socket, false)?;
    let mut req = interface(&socket, "lo")?;
    // SAFETY: SIOCGIFFLAGS filled the flags member, and this ioctl reads the same request.
    unsafe {
        req.ifr_ifru.ifru_flags |= libc::IFF_UP as libc::c_short;
        check(libc::ioctl(
            socket.as_raw_fd(),
            libc::SIOCSIFFLAGS as _,
            &req,
        ))?;
    }
    verify_own(&socket, true)
}

/// One new, unbound socket in this network, only for questions about its interfaces.
fn control() -> Result<OwnedFd> {
    // SAFETY: the descriptor is new, and nothing else owns it.
    unsafe {
        Ok(OwnedFd::from_raw_fd(check(libc::socket(
            libc::AF_INET,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
            0,
        ))?))
    }
}

fn verify_own(socket: &OwnedFd, up: bool) -> Result<()> {
    verify(&fs::read_to_string("/proc/self/net/dev")?, up, |name| {
        let req = interface(socket, name)?;
        // SAFETY: SIOCGIFFLAGS filled the flags member.
        Ok(unsafe { req.ifr_ifru.ifru_flags } as i32)
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::process::Command;

    /// Run the test with this name once more in an empty network of its own, where it has all
    /// rights and reaches nobody. Whether this is that run.
    pub(crate) fn is_alone(name: &str) -> bool {
        const MARK: &str = "LUMO_TEST_IS_ALONE";
        if std::env::var_os(MARK).is_some() {
            return true;
        }
        let output = Command::new("unshare")
            .args(["--user", "--map-root-user", "--net"])
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .env(MARK, "")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(said.contains(" 1 passed"), "{said}");
        false
    }

    #[test]
    fn reject_external_links_and_missing_or_ambiguous_loopback() {
        let read = |name: &str| Ok(if name == "lo" { libc::IFF_LOOPBACK } else { 0 });
        let header = "Inter-| Receive | Transmit\n face |bytes\n";
        let down = format!("{header} lo: 0\n sit0: 0\n");
        assert!(verify(&down, false, read).is_ok());
        for bad in [
            "",
            " lo: 0\n lo: 0",
            "sit0: 0",
            " lo: 0\n eth0: 0",
            "lo: 0\n wlan0: 0",
            "lo: 0\nmalformed",
        ] {
            assert!(verify(&format!("{header}{bad}"), false, read).is_err());
        }
        assert!(verify("lo: 0", false, read).is_err());
        assert!(verify(&down, false, |_| Ok(0)).is_err());
        assert!(verify(&down, false, |_| Err(ErrorKind::InvalidData.into())).is_err());
        assert!(
            verify(&down, false, |n| Ok(if n == "lo" {
                libc::IFF_LOOPBACK
            } else {
                libc::IFF_UP
            }))
            .is_err()
        );
    }

    #[test]
    fn the_loopback_is_up_only_where_it_should_be() {
        let lo = "Inter-| Receive | Transmit\n face |bytes\n lo: 0\n sit0: 0";
        let (down, on) = (libc::IFF_LOOPBACK, libc::IFF_LOOPBACK | libc::IFF_UP);
        let with = |lo_flags, sit| move |name: &str| Ok(if name == "lo" { lo_flags } else { sit });
        assert!(verify(lo, false, with(down, 0)).is_ok());
        assert!(verify(lo, false, with(on, 0)).is_err());
        assert!(verify(lo, true, with(on, 0)).is_ok());
        assert!(verify(lo, true, with(down, 0)).is_err());
        assert!(verify(lo, true, with(on, libc::IFF_UP)).is_err());
        // Something that is up but no loopback must not pass for one.
        assert!(verify(lo, true, with(libc::IFF_UP, 0)).is_err());
    }
    #[test]
    fn only_the_loopback_comes_up() {
        if !is_alone("offline::tests::only_the_loopback_comes_up") {
            return;
        }
        let anywhere = |ip: Ipv4Addr| TcpStream::connect((ip, 1080));
        assert!(anywhere(Ipv4Addr::LOCALHOST).is_err());
        loopback().unwrap();
        let _port = TcpListener::bind((Ipv4Addr::LOCALHOST, 1080)).unwrap();
        assert!(anywhere(Ipv4Addr::LOCALHOST).is_ok());
        assert!(anywhere(Ipv4Addr::new(192, 0, 2, 1)).is_err());
        // It has to be down before, as `isolate` leaves it.
        assert!(loopback().is_err());
    }
}
