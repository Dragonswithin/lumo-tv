// SPDX-License-Identifier: GPL-2.0-or-later
//! The two Linux calls that Lumo needs and Rust's library does not offer yet.
//! They are apart from their users so that those can forbid unsafe code.
//!
//! `readable` and `ready` sleep until a local descriptor needs service or a deadline
//! expires. No worker thread, timer tick or descriptor ownership transfer.
//! `Group` in group.rs ends a program with everything that it has started.
mod group;

pub use group::Group;
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::time::Instant;

/// An elapsed deadline wins over input. Otherwise return the first ready
/// index. A closed peer is readable so the caller can drain data or see EOF.
pub fn readable<const N: usize>(
    inputs: [BorrowedFd<'_>; N],
    until: Option<Instant>,
) -> io::Result<Option<usize>> {
    ready(inputs.map(|input| (input, false)), until)
}

/// The same, but a descriptor with `true` next to it is also ready when it takes more
/// output. The caller then has to try both.
pub fn ready<const N: usize>(
    links: [(BorrowedFd<'_>, bool); N],
    until: Option<Instant>,
) -> io::Result<Option<usize>> {
    if N == 0 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut fds = links.map(|(fd, output)| libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN | if output { libc::POLLOUT } else { 0 },
        revents: 0,
    });
    loop {
        let timeout = if let Some(end) = until {
            let remaining = end.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            remaining
                .as_nanos()
                .div_ceil(1_000_000)
                .min(i32::MAX as u128) as i32
        } else {
            -1
        };
        // SAFETY: each descriptor remains borrowed through this call.
        // fds provides exactly N writable, initialized pollfd entries.
        let found = unsafe { libc::poll(fds.as_mut_ptr(), N as libc::nfds_t, timeout) };
        if found < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if found == 0 {
            continue;
        }
        if until.is_some_and(|end| Instant::now() >= end) {
            return Ok(None);
        }
        for (index, fd) in fds.iter().enumerate() {
            if fd.revents & (libc::POLLIN | libc::POLLOUT | libc::POLLHUP) != 0 {
                return Ok(Some(index));
            }
            if fd.revents != 0 {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
        }
    }
}
