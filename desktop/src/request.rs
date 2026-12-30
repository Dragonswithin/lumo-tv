// SPDX-License-Identifier: GPL-2.0-or-later
//! How a program of the desktop asks for something that only `lumo-desktop` outside can do.
//! So far that is one thing, the start menu's **Browser**.
//!
//! The helper owns the socket `lumo-owner` in the desktop's private runtime folder. One
//! packet is one byte, and anything else is ignored. Any program of the desktop can send
//! there, so a request has no text, gets no answer and may not come more than once a second.
//! `lumo-desktop` decides what happens. The person sees it on the screen.
use crate::bridge::display;
use std::io::{ErrorKind, Result};
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const BROWSER: u8 = b'B';
const PAUSE: Duration = Duration::from_secs(1);

fn place() -> Result<PathBuf> {
    Ok(display()?.with_file_name("lumo-owner"))
}

/// Ask for the browser. A helper that is busy or gone is an error, never a wait.
pub fn browser() -> Result<()> {
    ask(&place()?)
}

fn ask(path: &Path) -> Result<()> {
    let socket = UnixDatagram::unbound()?;
    socket.set_nonblocking(true)?;
    socket.send_to(&[BROWSER], path).map(drop)
}

/// The helper's end.
pub(crate) struct Requests {
    pub socket: UnixDatagram,
    last: Option<Instant>,
}

impl Requests {
    pub fn open() -> Result<Self> {
        Self::at(&place()?)
    }

    fn at(path: &Path) -> Result<Self> {
        let socket = UnixDatagram::bind(path)?;
        socket.set_nonblocking(true)?;
        Ok(Self { socket, last: None })
    }

    /// Take everything that waits. True if the browser should come now.
    pub fn browser(&mut self, now: Instant) -> Result<bool> {
        let mut is_asked = false;
        // More than one byte doesn't fit in one, so a longer packet is seen as such.
        let mut packet = [0; 2];
        // A program that floods the socket must not keep the helper here.
        for _ in 0..32 {
            match self.socket.recv(&mut packet) {
                Ok(length) => is_asked |= packet[..length] == [BROWSER],
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) => return Err(error),
            }
        }
        let is_early = self.last.is_some_and(|last| now < last + PAUSE);
        if !is_asked || is_early {
            return Ok(false);
        }
        self.last = Some(now);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_request_a_second_and_nothing_else() -> Result<()> {
        let name = format!("lumo-owner-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        assert!(ask(&path).is_err(), "nobody is there");
        let mut requests = Requests::at(&path)?;
        let now = Instant::now();
        assert!(!requests.browser(now)?);
        let other = UnixDatagram::unbound()?;
        for packet in [&b""[..], b"BB", b"b", b"B and more"] {
            other.send_to(packet, &path)?;
        }
        assert!(!requests.browser(now)?);
        ask(&path)?;
        ask(&path)?;
        assert!(requests.browser(now)?);
        ask(&path)?;
        assert!(!requests.browser(now + PAUSE / 2)?, "a double click");
        assert!(!requests.browser(now + PAUSE)?, "an old one doesn't wait");
        ask(&path)?;
        assert!(requests.browser(now + PAUSE)?);
        std::fs::remove_file(path)
    }
}
