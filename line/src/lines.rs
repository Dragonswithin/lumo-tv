// SPDX-License-Identifier: GPL-2.0-or-later
//! One side of a connection, line by line and without waiting for the other one. Only a very large
//! line, a page with a whole library, waits up to `ROOM` while the other side takes it.
use std::io::{ErrorKind, Read, Result, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

/// How often one side is read before others have their turn. This is enough for a longest
/// order.
const TURNS: usize = 8;
/// A longer line, such as a page with a whole library, does not fit into the socket at once. The
/// other side gets this long to take it while it reads.
const ROOM: Duration = Duration::from_secs(1);
const LARGE: usize = 64 << 10;

pub struct Lines {
    stream: UnixStream,
    /// The beginning of a line whose end has not arrived.
    rest: Vec<u8>,
    longest: usize,
    is_over: bool,
}

impl Lines {
    /// The connection ends with a line that has more than `longest` bytes.
    pub fn new(stream: UnixStream, longest: usize) -> Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            rest: Vec::new(),
            longest,
            is_over: false,
        })
    }

    /// The lines that have come in since the last call. If there is very much, the rest
    /// comes with the next calls.
    pub fn take(&mut self) -> Vec<String> {
        let mut buffer = [0; 1024];
        let mut lines = Vec::new();
        for _ in 0..TURNS {
            match self.stream.read(&mut buffer) {
                Ok(0) => self.is_over = true,
                Ok(length) => {
                    self.rest.extend(&buffer[..length]);
                    while let Some(end) = self.rest.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = self.rest.drain(..=end).collect();
                        lines.push(String::from_utf8_lossy(&line[..end]).into_owned());
                    }
                    self.is_over |= self.rest.len() > self.longest;
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => self.is_over = true,
            }
            if self.is_over {
                break;
            }
        }
        lines
    }

    /// The connection is over if the other side has no room for the line. Only for a large one
    /// this waits a moment.
    pub fn say(&mut self, line: &str) {
        let line = format!("{line}\n");
        let sent = if line.len() > LARGE {
            self.send_large(line.as_bytes())
        } else {
            self.stream.write_all(line.as_bytes())
        };
        self.is_over |= sent.is_err();
    }

    fn send_large(&mut self, line: &[u8]) -> Result<()> {
        self.stream.set_nonblocking(false)?;
        let until = Instant::now() + ROOM;
        let mut rest = line;
        let sent = loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break Err(ErrorKind::TimedOut.into());
            }
            if let Err(error) = self.stream.set_write_timeout(Some(left)) {
                break Err(error);
            }
            match self.stream.write(rest) {
                Ok(0) => break Err(ErrorKind::WriteZero.into()),
                Ok(length) => rest = &rest[length..],
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => break Err(e),
            }
            if rest.is_empty() {
                break Ok(());
            }
        };
        self.stream.set_nonblocking(true)?;
        sent
    }

    /// Whether nothing more can come from the other side.
    pub fn is_over(&self) -> bool {
        self.is_over
    }
}

impl AsFd for Lines {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_line_arrives_whole() {
        let (near, far) = UnixStream::pair().unwrap();
        let mut lines = Lines::new(near, 100).unwrap();
        let reader = std::thread::spawn(move || {
            let mut all = Vec::new();
            (&far).take(1 << 21).read_to_end(&mut all).unwrap();
            all.len()
        });
        lines.say(&"x".repeat(1 << 20));
        assert!(!lines.is_over());
        drop(lines);
        assert_eq!(reader.join().unwrap(), (1 << 20) + 1);
    }

    #[test]
    fn much_comes_in_parts() {
        let (near, mut far) = UnixStream::pair().unwrap();
        let mut lines = Lines::new(near, 100).unwrap();
        far.set_nonblocking(true).unwrap();
        let mut said = 0;
        while let Ok(length) = far.write(&b"x\n".repeat(512)) {
            said += length / 2;
        }
        let first = lines.take().len();
        assert_eq!(first, TURNS * 512);
        drop(far);
        let mut heard = first;
        while !lines.is_over() {
            heard += lines.take().len();
        }
        assert_eq!(heard, said);
    }
}
