// SPDX-License-Identifier: GPL-2.0-or-later
//! The messages between the browser's window, `/usr/local/bin/browser-ui` in the image, and
//! `lumo-desktop`. The window runs as the desktop's user, so nothing it says is trusted: it
//! can name a slot, a turn and a page by number, never an address, a path or a program.
//!
//! | From the window | Bytes |
//! | --- | --- |
//! | Request | what, slot, turn, argument |
//!
//! | To the window | Bytes |
//! | --- | --- |
//! | Reply | slot, turn, four letters, and for `LIVE` the page's socket beside them |
//!
//! A turn counts the pages that a slot has opened. An answer for an older one is out of date
//! and the window drops it. Neither direction ever waits: a window that doesn't take its few
//! bytes has stopped working, and that is an error.
use super::PAGES;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;

/// As many tabs as the window can show.
pub(super) const SLOTS: usize = 3;
/// The slot of a request or reply that belongs to the window itself.
const WINDOW: u8 = u8::MAX;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Request {
    /// The window has a new picture on its way (true) or has shown it.
    Frame(u8, bool),
    Tab(usize, u8, Act),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Act {
    Open(&'static str),
    /// This tab is the one on screen now.
    Show,
    Stop,
    Close,
    /// The answer to `Notice::NetLost`: load the same page once more, or not.
    Again(bool),
}

#[derive(Debug)]
pub(super) enum Notice {
    Live(OwnedFd),
    Dead,
    /// It ran out of memory, or there was too little to begin with.
    Full,
    /// It made room for another tab. Showing it loads it again.
    Sleep,
    /// The page should free its caches.
    Trim,
    /// The network process ended before the page's first picture.
    NetLost,
    Certificate,
    /// The window's own picture took more than two seconds.
    FrameTimeout,
}

#[derive(Debug)]
pub(super) struct Reply {
    pub slot: u8,
    pub turn: u8,
    pub notice: Notice,
}

impl Reply {
    pub fn to_window(turn: u8, notice: Notice) -> Self {
        let slot = WINDOW;
        Self { slot, turn, notice }
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Heard {
    Request(Request),
    Nothing,
    /// The window has ended.
    Gone,
}

pub(super) struct Toolbar {
    stream: UnixStream,
    /// A request can arrive in pieces, because the window sends them over a stream.
    part: [u8; 4],
    used: usize,
}

impl Toolbar {
    pub fn new(stream: UnixStream) -> Self {
        Self {
            stream,
            part: [0; 4],
            used: 0,
        }
    }

    pub fn fd(&self) -> i32 {
        self.stream.as_raw_fd()
    }

    /// The next whole request, if one is there.
    pub fn hear(&mut self) -> Result<Heard> {
        loop {
            let rest = &mut self.part[self.used..];
            // SAFETY: writes at most `rest` into a buffer that lives on.
            let n = unsafe {
                libc::recv(
                    self.stream.as_raw_fd(),
                    rest.as_mut_ptr().cast(),
                    rest.len(),
                    libc::MSG_DONTWAIT,
                )
            };
            if n < 0 {
                let error = Error::last_os_error();
                match error.kind() {
                    ErrorKind::Interrupted => continue,
                    ErrorKind::WouldBlock => return Ok(Heard::Nothing),
                    ErrorKind::ConnectionReset => return Ok(Heard::Gone),
                    _ => return Err(error),
                }
            }
            if n == 0 {
                return Ok(Heard::Gone);
            }
            self.used += n as usize;
            if self.used == self.part.len() {
                self.used = 0;
                return parse(self.part).map(Heard::Request);
            }
        }
    }

    /// False if the window has ended. The page's socket goes along with the first byte and
    /// is closed on this side in any case.
    pub fn tell(&self, reply: Reply) -> Result<bool> {
        let (tag, socket) = match reply.notice {
            Notice::Live(socket) => (b"LIVE", Some(socket)),
            Notice::Dead => (b"DEAD", None),
            Notice::Full => (b"FULL", None),
            Notice::Sleep => (b"SLEP", None),
            Notice::Trim => (b"TRIM", None),
            Notice::NetLost => (b"NLOS", None),
            Notice::Certificate => (b"CERT", None),
            Notice::FrameTimeout => (b"FRAM", None),
        };
        let mut bytes = [reply.slot, reply.turn, 0, 0, 0, 0];
        bytes[2..].copy_from_slice(tag);
        let mut data = libc::iovec {
            iov_base: bytes.as_mut_ptr().cast(),
            iov_len: bytes.len(),
        };
        let mut control = [0usize; 8];
        // SAFETY: `control` is aligned and large enough for one descriptor. All buffers and
        // the descriptor live until sendmsg has returned.
        let sent = unsafe {
            let mut message: libc::msghdr = std::mem::zeroed();
            message.msg_iov = &mut data;
            message.msg_iovlen = 1;
            if let Some(socket) = &socket {
                let size = size_of::<libc::c_int>() as u32;
                message.msg_control = control.as_mut_ptr().cast();
                message.msg_controllen = libc::CMSG_SPACE(size) as _;
                let head = libc::CMSG_FIRSTHDR(&message);
                (*head).cmsg_level = libc::SOL_SOCKET;
                (*head).cmsg_type = libc::SCM_RIGHTS;
                (*head).cmsg_len = libc::CMSG_LEN(size) as _;
                libc::CMSG_DATA(head)
                    .cast::<libc::c_int>()
                    .write_unaligned(socket.as_raw_fd());
            }
            let flags = libc::MSG_NOSIGNAL | libc::MSG_DONTWAIT;
            libc::sendmsg(self.stream.as_raw_fd(), &message, flags)
        };
        if sent == bytes.len() as isize {
            return Ok(true);
        }
        if sent >= 0 {
            return Err(ErrorKind::WriteZero.into());
        }
        let error = Error::last_os_error();
        match error.kind() {
            ErrorKind::BrokenPipe | ErrorKind::ConnectionReset => Ok(false),
            _ => Err(error),
        }
    }
}

fn parse([what, slot, turn, argument]: [u8; 4]) -> Result<Request> {
    let id = usize::from(slot);
    let act = match (what, argument) {
        (b'W', 0 | 1) if slot == WINDOW => return Ok(Request::Frame(turn, argument == 1)),
        (b'O', page) => Act::Open(
            PAGES
                .get(usize::from(page))
                .ok_or(ErrorKind::InvalidInput)?,
        ),
        (b'A', _) => Act::Show,
        (b'S', _) => Act::Stop,
        (b'C', _) => Act::Close,
        (b'R', _) => Act::Again(true),
        (b'D', _) => Act::Again(false),
        _ => return Err(ErrorKind::InvalidData.into()),
    };
    if id >= SLOTS {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(Request::Tab(id, turn, act))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::fd::FromRawFd;

    #[test]
    fn requests_name_only_slots_and_pages_that_exist() {
        assert_eq!(
            parse([b'O', 2, 9, 4]).unwrap(),
            Request::Tab(2, 9, Act::Open("desk"))
        );
        assert_eq!(parse([b'W', 255, 3, 1]).unwrap(), Request::Frame(3, true));
        // The image has the same numbers.
        let start = Request::Tab(0, 1, Act::Open("start"));
        assert_eq!(parse([b'O', 0, 1, 5]).unwrap(), start);
        for bad in [
            [b'O', 0, 1, 6],
            [b'O', 3, 1, 0],
            [b'W', 0, 1, 1],
            [b'W', 255, 1, 2],
            [b'C', 255, 1, 0],
            [b'x', 0, 1, 0],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_request_in_pieces_never_waits() -> Result<()> {
        let (mut window, ours) = UnixStream::pair()?;
        let mut toolbar = Toolbar::new(ours);
        assert_eq!(toolbar.hear()?, Heard::Nothing);
        window.write_all(&[b'A', 1])?;
        assert_eq!(toolbar.hear()?, Heard::Nothing);
        window.write_all(&[7, 0, b'C', 1, 7, 0])?;
        assert_eq!(
            toolbar.hear()?,
            Heard::Request(Request::Tab(1, 7, Act::Show))
        );
        assert_eq!(
            toolbar.hear()?,
            Heard::Request(Request::Tab(1, 7, Act::Close))
        );
        drop(window);
        assert_eq!(toolbar.hear()?, Heard::Gone);
        Ok(())
    }

    #[test]
    fn only_live_carries_a_socket_and_it_works() -> Result<()> {
        let (window, ours) = UnixStream::pair()?;
        let toolbar = Toolbar::new(ours);
        let (mut page, engine) = UnixStream::pair()?;
        let reply = |turn, notice| Reply {
            slot: 1,
            turn,
            notice,
        };
        assert!(toolbar.tell(reply(4, Notice::Live(engine.into())))?);
        assert!(toolbar.tell(reply(5, Notice::Sleep))?);
        let take = || {
            let mut bytes = [0u8; 6];
            let mut control = [0usize; 8];
            let mut data = libc::iovec {
                iov_base: bytes.as_mut_ptr().cast(),
                iov_len: bytes.len(),
            };
            // SAFETY: the buffers live through the call, and the kernel has made the
            // descriptor that comes out of it for this process alone.
            unsafe {
                let mut message: libc::msghdr = std::mem::zeroed();
                message.msg_iov = &mut data;
                message.msg_iovlen = 1;
                message.msg_control = control.as_mut_ptr().cast();
                message.msg_controllen = size_of_val(&control) as _;
                assert_eq!(libc::recvmsg(window.as_raw_fd(), &mut message, 0), 6);
                let head = libc::CMSG_FIRSTHDR(&message);
                let socket = (!head.is_null()).then(|| {
                    let fd = libc::CMSG_DATA(head).cast::<libc::c_int>();
                    UnixStream::from_raw_fd(fd.read_unaligned())
                });
                (bytes, socket)
            }
        };
        let (bytes, socket) = take();
        assert_eq!(&bytes, b"\x01\x04LIVE");
        socket.unwrap().write_all(b"!")?;
        let mut mark = [0];
        page.read_exact(&mut mark)?;
        assert_eq!(&mark, b"!");
        let (bytes, socket) = take();
        assert_eq!(&bytes, b"\x01\x05SLEP");
        assert!(socket.is_none());
        drop(window);
        assert!(!toolbar.tell(reply(6, Notice::Dead))?);
        Ok(())
    }

    #[test]
    fn a_window_that_reads_nothing_is_an_error() -> Result<()> {
        let (_window, ours) = UnixStream::pair()?;
        let toolbar = Toolbar::new(ours);
        for _ in 0..100_000 {
            if toolbar
                .tell(Reply::to_window(1, Notice::FrameTimeout))
                .is_err()
            {
                return Ok(());
            }
        }
        panic!("the replies went nowhere without an error");
    }
}
