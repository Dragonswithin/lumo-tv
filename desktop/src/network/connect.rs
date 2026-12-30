// SPDX-License-Identifier: GPL-2.0-or-later
//! Pinned numeric destinations only. The single deadline covers all
//! candidates. A disconnected client or a revoked grant wakes every wait.
//!
//! Every outgoing socket closes hard from the start: what the kernel has not sent yet is
//! thrown away and the other end gets a reset. Otherwise the kernel would go on sending
//! after the relay is gone, without a user that a rule of `lumo-net` could go by, and by
//! then the address may belong to the home. Only `settle` takes that off again, once a
//! connection has ended normally and the other end has everything.
use super::Grant;
use std::io::{self, Error, ErrorKind};
use std::mem::size_of_val;
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd};
use std::time::{Duration, Instant};

pub(super) fn wait(
    fd: BorrowedFd<'_>,
    events: i16,
    grant: &Grant,
    peer: Option<BorrowedFd<'_>>,
    until: Instant,
) -> io::Result<()> {
    let mut fds = [
        libc::pollfd {
            fd: fd.as_raw_fd(),
            events,
            revents: 0,
        },
        libc::pollfd {
            fd: grant.cancellation().as_raw_fd(),
            events: libc::POLLIN | libc::POLLRDHUP,
            revents: 0,
        },
        libc::pollfd {
            fd: peer.map_or(-1, |p| p.as_raw_fd()),
            events: libc::POLLRDHUP,
            revents: 0,
        },
    ];
    loop {
        let remaining = until
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or(ErrorKind::TimedOut)?;
        let ms = remaining
            .as_nanos()
            .div_ceil(1_000_000)
            .min(i32::MAX as u128) as i32;
        // SAFETY: all nonnegative descriptors remain borrowed for this call.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, ms) };
        if n < 0 {
            let e = Error::last_os_error();
            if e.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if fds[1].revents != 0 {
            return Err(ErrorKind::PermissionDenied.into());
        }
        if fds[2].revents != 0 {
            return Err(ErrorKind::BrokenPipe.into());
        }
        if n == 0 || Instant::now() >= until {
            return Err(ErrorKind::TimedOut.into());
        }
        if fds[0].revents & libc::POLLNVAL != 0 {
            return Err(ErrorKind::InvalidInput.into());
        }
        return Ok(());
    }
}

/// How long a connection that has ended may take to deliver its last bytes.
const SETTLE: Duration = Duration::from_secs(2);
const LOOK: Duration = Duration::from_millis(20);

fn linger(socket: BorrowedFd<'_>, hard: bool) -> io::Result<()> {
    let value = libc::linger {
        l_onoff: hard.into(),
        l_linger: 0,
    };
    // SAFETY: Linux copies one `linger` for this option and the descriptor stays borrowed.
    let rc = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_LINGER,
            (&raw const value).cast(),
            size_of_val(&value) as _,
        )
    };
    if rc != 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

/// For each outgoing TCP socket, right after it has been opened.
pub(super) fn close_hard(socket: BorrowedFd<'_>) -> io::Result<()> {
    linger(socket, true)
}

/// Call only when both directions have ended by themselves. The socket may close softly
/// once the other end has acknowledged everything. After `SETTLE`, or if the grant is gone,
/// it still closes hard.
pub(super) fn settle(socket: BorrowedFd<'_>, grant: &Grant) -> io::Result<()> {
    let until = Instant::now() + SETTLE;
    loop {
        if !grant.valid() {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let mut waiting: libc::c_int = 0;
        // SAFETY: the kernel writes one integer, the bytes that nobody has acknowledged.
        if unsafe { libc::ioctl(socket.as_raw_fd(), libc::TIOCOUTQ as _, &mut waiting) } != 0 {
            return Err(Error::last_os_error());
        }
        if waiting == 0 {
            return linger(socket, false);
        }
        if Instant::now() >= until {
            return Err(ErrorKind::TimedOut.into());
        }
        std::thread::sleep(LOOK);
    }
}

fn single(
    addr: SocketAddr,
    grant: &Grant,
    peer: BorrowedFd<'_>,
    until: Instant,
) -> io::Result<TcpStream> {
    let family = if addr.is_ipv4() {
        libc::AF_INET
    } else {
        libc::AF_INET6
    };
    // SAFETY: create a dedicated stream, with no sharing across exec.
    let fd = unsafe {
        libc::socket(
            family,
            libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            0,
        )
    };
    if fd < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: sole owner of the new fd, closed on every error or timeout.
    let socket = unsafe { TcpStream::from_raw_fd(fd) };
    close_hard(socket.as_fd())?;
    if !grant.valid() {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let rc = match addr.ip() {
        IpAddr::V4(ip) => {
            // SAFETY: fully zeroed IPv4 structure with no pointers.
            let mut a: libc::sockaddr_in = unsafe { std::mem::zeroed() };
            a.sin_family = libc::AF_INET as _;
            a.sin_port = addr.port().to_be();
            a.sin_addr.s_addr = u32::from_ne_bytes(ip.octets());
            // SAFETY: a lives through the syscall and matches the socket family.
            unsafe { libc::connect(fd, (&raw const a).cast(), size_of_val(&a) as _) }
        }
        IpAddr::V6(ip) => {
            // SAFETY: no flow or scope id for these unicast destinations.
            let mut a: libc::sockaddr_in6 = unsafe { std::mem::zeroed() };
            a.sin6_family = libc::AF_INET6 as _;
            a.sin6_port = addr.port().to_be();
            a.sin6_addr.s6_addr = ip.octets();
            // SAFETY: a lives through the syscall and matches the socket family.
            unsafe { libc::connect(fd, (&raw const a).cast(), size_of_val(&a) as _) }
        }
    };
    if rc != 0 {
        let e = Error::last_os_error();
        if e.raw_os_error() != Some(libc::EINPROGRESS) {
            return Err(e);
        }
        wait(socket.as_fd(), libc::POLLOUT, grant, Some(peer), until)?;
        if let Some(e) = socket.take_error()? {
            return Err(e);
        }
    }
    if !grant.valid() || socket.peer_addr()? != addr {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(socket)
}

pub(super) fn open(
    set: &[IpAddr],
    port: u16,
    grant: &Grant,
    peer: BorrowedFd<'_>,
) -> io::Result<TcpStream> {
    let until = Instant::now() + Duration::from_secs(10);
    let count = set.len().min(3);
    let mut error = Error::from(ErrorKind::NetworkUnreachable);
    for (i, &ip) in set.iter().take(count).enumerate() {
        let now = Instant::now();
        let left = until
            .checked_duration_since(now)
            .ok_or(ErrorKind::TimedOut)?;
        let slice = left / (count - i) as u32;
        match single((ip, port).into(), grant, peer, now + slice) {
            Ok(s) => return Ok(s),
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::PermissionDenied | ErrorKind::BrokenPipe
                ) =>
            {
                return Err(e);
            }
            Err(e) => error = e,
        }
    }
    Err(error)
}

pub(super) fn keepalive(socket: &TcpStream) -> io::Result<()> {
    for (level, option, value) in [
        (libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1i32),
        (libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, 60),
        (libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, 15),
        (libc::IPPROTO_TCP, libc::TCP_KEEPCNT, 4),
    ] {
        // SAFETY: Linux takes one native integer for each of these options.
        let rc = unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                level,
                option,
                (&raw const value).cast(),
                size_of_val(&value) as _,
            )
        };
        if rc != 0 {
            return Err(Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::{Client, Consent, Dialog};
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener};
    use std::os::unix::net::UnixStream;

    /// A connection of the relay, the other end of it, and what allows it.
    fn connection() -> (Consent, Grant, TcpStream, TcpStream) {
        let mut consent = Consent::default();
        consent.dialog(Dialog::FirstUse, b"A\0").unwrap();
        let grant = consent.grant(Client::Browser).unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let (page, _tab) = UnixStream::pair().unwrap();
        let port = listener.local_addr().unwrap().port();
        let out = open(&[Ipv4Addr::LOCALHOST.into()], port, &grant, page.as_fd()).unwrap();
        let (site, _) = listener.accept().unwrap();
        site.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        (consent, grant, out, site)
    }

    /// More than the other end has room for, so that some of it waits in the kernel.
    fn fill(mut out: &TcpStream) -> usize {
        let mut sent = 0;
        loop {
            match out.write(&[7; 65536]) {
                Ok(n) => sent += n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return sent,
                Err(e) => panic!("{e}"),
            }
        }
    }

    /// The bytes that arrive, and how it ends.
    fn drain(mut site: TcpStream) -> (usize, io::Result<()>) {
        let (mut arrived, mut buffer) = (0, vec![0; 65536]);
        loop {
            match site.read(&mut buffer) {
                Ok(0) => return (arrived, Ok(())),
                Ok(n) => arrived += n,
                Err(e) => return (arrived, Err(e)),
            }
        }
    }

    #[test]
    fn nothing_is_sent_after_a_relay_has_gone() {
        let (_consent, _grant, out, site) = connection();
        let sent = fill(&out);
        drop(out);
        let (arrived, end) = drain(site);
        assert_eq!(end.unwrap_err().kind(), ErrorKind::ConnectionReset);
        assert!(arrived < sent, "{arrived} of {sent} arrived");
    }

    #[test]
    fn a_normal_end_delivers_everything() {
        let (_consent, grant, out, site) = connection();
        let sent = fill(&out);
        let reader = std::thread::spawn(move || drain(site));
        out.shutdown(std::net::Shutdown::Write).unwrap();
        settle(out.as_fd(), &grant).unwrap();
        drop(out);
        let (arrived, end) = reader.join().unwrap();
        assert!(end.is_ok());
        assert_eq!(arrived, sent);
    }

    #[test]
    fn neither_a_slow_end_nor_a_lost_permission_closes_softly() {
        for revoke in [false, true] {
            let (mut consent, grant, out, site) = connection();
            let sent = fill(&out);
            out.shutdown(std::net::Shutdown::Write).unwrap();
            if revoke {
                consent.invalidate();
            }
            let begun = Instant::now();
            let error = settle(out.as_fd(), &grant).unwrap_err().kind();
            if revoke {
                assert_eq!(error, ErrorKind::PermissionDenied);
                assert!(begun.elapsed() < SETTLE);
            } else {
                assert_eq!(error, ErrorKind::TimedOut);
            }
            drop(out);
            let (arrived, end) = drain(site);
            assert_eq!(end.unwrap_err().kind(), ErrorKind::ConnectionReset);
            assert!(arrived < sent);
        }
    }
}
