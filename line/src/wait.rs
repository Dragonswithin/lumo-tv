// SPDX-License-Identifier: GPL-2.0-or-later
//! Waiting for several files at once, which Rust's own library does not have.
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd, BorrowedFd};
use std::time::Duration;

/// Sleep until one of the files has something to read or the time is over. The answer
/// says for each file whether it has. A file whose other end is gone counts as well.
pub fn wait(files: &[BorrowedFd], time: Duration) -> Result<Vec<bool>> {
    let entry = |file: &BorrowedFd| libc::pollfd {
        fd: file.as_raw_fd(),
        events: libc::POLLIN,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;
    use std::time::Instant;

    #[test]
    fn only_a_file_with_something_to_read_is_ready() {
        let (one, mut far) = UnixStream::pair().unwrap();
        let (two, _open) = UnixStream::pair().unwrap();
        let files = [one.as_fd(), two.as_fd()];
        let time = Duration::from_millis(20);
        let start = Instant::now();
        assert_eq!(wait(&files, time).unwrap(), [false, false]);
        assert!(start.elapsed() >= time);
        far.write_all(b"x").unwrap();
        let long = Duration::from_secs(60);
        assert_eq!(wait(&files, long).unwrap(), [true, false]);
    }
}
