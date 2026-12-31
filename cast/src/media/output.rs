// SPDX-License-Identifier: GPL-2.0-or-later
//! The library's end of the connection to the player. All movies of the receiver share it, one after
//! the other, on the media thread.
//!
//! `main` leaves the receiver the socket and the memory for the pictures under fixed numbers. Without
//! that memory, everything goes through the socket. See `lumo_line::cast::memory`.
use super::SOCKET;
use crate::graphics::COMPOSED;
use lumo_line::cast::media::{Link, Message};
use lumo_line::cast::memory::{MEMORY, Memory};
use std::cell::RefCell;
use std::os::fd::{BorrowedFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;

pub(super) type Shared = Rc<RefCell<Output>>;

pub(super) struct Output {
    pub link: Link,
    /// The number of the latest stream.
    pub number: u32,
    /// Where the page has the movie, whichever stream that is. The receiver only says it when that
    /// changes.
    pub area: Option<[i16; 4]>,
    /// The last stream whose movie Lumo puts under the page by software, or 0. The pages are made
    /// for that since then.
    pub composed: u32,
    /// Whether there was a frame of AAC that the TV does not take, see `Session::by_itself`.
    pub has_refused_aac: bool,
}

impl Output {
    pub fn new(link: Link) -> Shared {
        Rc::new(RefCell::new(Self {
            link,
            number: 0,
            area: None,
            composed: 0,
            has_refused_aac: false,
        }))
    }

    /// The base learns it at once, or with the next stream. The answer is false if it knows already.
    pub fn move_to(&mut self, area: [i16; 4]) -> bool {
        let is_new = self.area.replace(area) != Some(area);
        if is_new && self.number != 0 {
            // The next message of the stream finds out about a broken connection. After the end of
            // the stream, nobody takes this.
            let _ = self.link.send(&Message::of_area(self.number, area));
        }
        is_new
    }

    /// Pages stay this way from one stream to the next: between them, the controls are still
    /// there.
    pub fn set_composed(&mut self, number: u32) {
        self.composed = number;
        COMPOSED.store(number != 0, Relaxed);
    }
}

fn open() -> Option<Shared> {
    // SAFETY: duplicate the launcher's descriptor. Only this copy belongs to
    // the library. Standalone trials have /dev/null, not a playback connection.
    let fd = unsafe { libc::fcntl(SOCKET, libc::F_DUPFD_CLOEXEC, SOCKET + 1) };
    if fd < 0 {
        return None;
    }
    // SAFETY: fd is a new owned descriptor. Check the peer before any I/O.
    let socket = unsafe { UnixStream::from_raw_fd(fd) };
    socket.peer_addr().ok()?;
    let link = Link::new(socket).ok()?;
    // SAFETY: the launcher opens this number together with the other one, and nobody closes it.
    let memory = Memory::open(unsafe { BorrowedFd::borrow_raw(MEMORY) });
    Some(Output::new(match memory {
        Ok(memory) => link.sharing(memory),
        Err(_) => link,
    }))
}

#[cfg(not(any(chrome_72, amazon)))]
thread_local! {
    static OUTPUT: Option<Shared> = open();
}

/// The connection, if this receiver has one.
#[cfg(not(any(chrome_72, amazon)))]
pub(super) fn shared() -> Option<Shared> {
    OUTPUT.with(Clone::clone)
}

/// The same for all threads of Chrome 72 and of Amazon's player. A second connection on the same socket would mix up both.
#[cfg(any(chrome_72, amazon))]
pub(super) fn shared() -> Option<Shared> {
    struct All(Option<Shared>);
    // SAFETY: only calls from the browser get here, and `super::alone` lets in one at a time. Each of
    // its copies is used and dropped under it, too.
    unsafe impl Send for All {}
    // SAFETY: the same.
    unsafe impl Sync for All {}
    static OUTPUT: std::sync::OnceLock<All> = std::sync::OnceLock::new();
    OUTPUT.get_or_init(|| All(open())).0.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_base_hears_once_about_each_place_of_a_movie() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let output = Output::new(Link::new(ours).unwrap());
        let (mut output, mut base) = (output.borrow_mut(), Link::new(theirs).unwrap());
        // Before the first stream there is nobody to tell.
        assert!(output.move_to([0; 4]) && base.take().unwrap().is_none());
        output.number = 3;
        for area in [[192, 216, 768, 432], [0, 0, 1920, 1080], [0; 4]] {
            assert!(output.move_to(area) && !output.move_to(area));
            assert_eq!(base.take().unwrap(), Some(Message::of_area(3, area)));
            assert_eq!(base.take().unwrap(), None);
        }
    }
}
