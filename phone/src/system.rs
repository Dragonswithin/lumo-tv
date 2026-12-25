// SPDX-License-Identifier: GPL-2.0-or-later
//! The few calls to the kernel that Rust's own library does not have. All of the
//! program's `unsafe` is here.
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::mem::MaybeUninit;
use std::net::{Ipv4Addr, UdpSocket};
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::process::parent_id;
use std::time::Duration;

/// Sleep until one of the files is ready or the time is over. Each file comes with
/// whether the program wants to write to it, and not to read from it. A file whose other
/// end is gone counts as ready.
pub fn wait(files: &[(BorrowedFd, bool)], time: Duration) -> Result<Vec<bool>> {
    let entry = |(file, write): &(BorrowedFd, bool)| libc::pollfd {
        fd: file.as_raw_fd(),
        events: if *write { libc::POLLOUT } else { libc::POLLIN },
        revents: 0,
    };
    let mut list: Vec<libc::pollfd> = files.iter().map(entry).collect();
    // One more millisecond, so that a timer is really over afterwards.
    let time = i32::try_from(time.as_millis() + 1).unwrap_or(i32::MAX);
    // SAFETY: The kernel reads and writes exactly the entries of `list`.
    let count = unsafe { libc::poll(list.as_mut_ptr(), list.len() as _, time) };
    let error = Error::last_os_error();
    if count < 0 && error.kind() != ErrorKind::Interrupted {
        return Err(error);
    }
    Ok(list.iter().map(|entry| entry.revents != 0).collect())
}

/// A file that becomes readable when somebody asks the program to end (`SIGTERM` or
/// `SIGINT`). To be called before any other thread starts.
pub fn end_signal() -> Result<OwnedFd> {
    let mut set = MaybeUninit::uninit();
    // SAFETY: `sigemptyset` fills `set`, and the other calls only read or change it.
    let fd = unsafe {
        libc::sigemptyset(set.as_mut_ptr());
        libc::sigaddset(set.as_mut_ptr(), libc::SIGTERM);
        libc::sigaddset(set.as_mut_ptr(), libc::SIGINT);
        libc::sigprocmask(libc::SIG_BLOCK, set.as_ptr(), std::ptr::null_mut());
        libc::signalfd(-1, set.as_ptr(), libc::SFD_CLOEXEC)
    };
    if fd < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: `fd` is new and nobody else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// A socket for messages to a group of devices, and only in the network that has given the
/// TV this address. Another program on the TV can have the same port.
pub fn group_socket(group: Ipv4Addr, port: u16, address: Ipv4Addr) -> Result<UdpSocket> {
    let kind = libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
    // SAFETY: The kernel only gets numbers.
    let fd = unsafe { libc::socket(libc::AF_INET, kind, 0) };
    if fd < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: `fd` is new and nobody else owns it.
    let socket = unsafe { UdpSocket::from_raw_fd(fd) };
    for (level, name, value) in [
        (libc::SOL_SOCKET, libc::SO_REUSEADDR, 1i32.to_ne_bytes()),
        // Only what this socket has joined, and not what others on the TV have.
        (libc::IPPROTO_IP, libc::IP_MULTICAST_ALL, [0; 4]),
        (libc::IPPROTO_IP, libc::IP_MULTICAST_IF, address.octets()),
    ] {
        let size = value.len() as u32;
        // SAFETY: The kernel reads `size` bytes of `value`, which lives long enough.
        if unsafe { libc::setsockopt(fd, level, name, value.as_ptr().cast(), size) } < 0 {
            return Err(Error::last_os_error());
        }
    }
    let everywhere = libc::sockaddr_in {
        sin_family: libc::AF_INET as u16,
        sin_port: port.to_be(),
        sin_addr: libc::in_addr { s_addr: 0 },
        sin_zero: [0; 8],
    };
    let size = size_of_val(&everywhere) as u32;
    // SAFETY: The kernel reads `size` bytes of `everywhere`, which lives long enough.
    if unsafe { libc::bind(fd, (&raw const everywhere).cast(), size) } < 0 {
        return Err(Error::last_os_error());
    }
    socket.join_multicast_v4(&group, &address)?;
    socket.set_multicast_loop_v4(false)?;
    // Receivers can see by this number that a message has not crossed a router.
    socket.set_multicast_ttl_v4(255)?;
    socket.set_ttl(255)?;
    Ok(socket)
}

/// Whether the program may do everything on the TV.
pub fn is_root() -> bool {
    // SAFETY: This only reads a number.
    unsafe { libc::geteuid() == 0 }
}

/// Go on as this user and in this group alone, for good. Only root can do that.
pub fn become_user(user: u32, group: u32) -> Result<()> {
    let check = |result: libc::c_int| match result {
        0.. => Ok(()),
        _ => Err(Error::last_os_error()),
    };
    let parent = parent_id();
    let mut signal: libc::c_int = 0;
    // SAFETY: The kernel gets numbers and an empty list, and writes one number to `signal`.
    unsafe {
        check(libc::prctl(libc::PR_GET_PDEATHSIG, &raw mut signal))?;
        check(libc::setgroups(0, std::ptr::null()))?;
        check(libc::setgid(group))?;
        check(libc::setuid(user))?;
        // With the change of the user the kernel forgets that the program has to end
        // together with the one that started it.
        check(libc::prctl(libc::PR_SET_PDEATHSIG, signal as libc::c_ulong))?;
    }
    if parent_id() != parent {
        return Err(Error::other("the program that started this one has ended"));
    }
    Ok(())
}

/// Give the kernel a sum of chance events for its random numbers, and say how many bits of
/// chance are in it. `pool` is `/dev/urandom`. Only root may do that.
pub fn add_chance(pool: &File, sum: &[u8], bits: i32) -> Result<()> {
    const RNDADDENTROPY: libc::Ioctl = 0x4008_5203;
    let mut order = [bits.to_ne_bytes(), (sum.len() as i32).to_ne_bytes()].concat();
    order.extend(sum);
    // SAFETY: The kernel reads two numbers and then as many bytes as the second one says.
    let result = unsafe { libc::ioctl(pool.as_raw_fd(), RNDADDENTROPY, order.as_ptr()) };
    if result < 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;

    #[test]
    fn a_file_is_ready_for_reading_or_for_writing() {
        let (mut near, mut far) = UnixStream::pair().unwrap();
        near.set_nonblocking(true).unwrap();
        let ready = |file: &UnixStream| {
            let files = [(file.as_fd(), false), (file.as_fd(), true)];
            wait(&files, Duration::ZERO).unwrap()
        };
        assert_eq!(ready(&near), [false, true]);
        while near.write(&[0; 4096]).is_ok() {}
        assert_eq!(ready(&near), [false, false]);
        far.write_all(b"x").unwrap();
        assert_eq!(ready(&near), [true, false]);
        far.set_nonblocking(true).unwrap();
        while far.read(&mut [0; 4096]).is_ok() {}
        assert_eq!(ready(&near), [true, true]);
    }
}
