// SPDX-License-Identifier: GPL-2.0-or-later
//! One side of a connection, line by line and without waiting for the other one.
use std::io::{ErrorKind, Read, Result, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;

/// How often one side is read before others have their turn. This is enough for a longest
/// order.
const TURNS: usize = 8;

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

    /// The connection is over if the other side has no room for the line.
    pub fn say(&mut self, line: &str) {
        let line = format!("{line}\n");
        self.is_over |= self.stream.write_all(line.as_bytes()).is_err();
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
