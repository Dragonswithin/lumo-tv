// SPDX-License-Identifier: GPL-2.0-or-later
//! Brings things from other threads to one that waits for files.
//!
//! A mailbox has such a file, too: it rings when something is in the box.
use std::io::{Read, Result, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, Sender, channel};

/// Once all of its slots are gone, its file seems to have something to read for ever. So
/// whoever waits for it lets go of it when its last thread ends.
pub struct Mailbox<T> {
    content: Receiver<T>,
    bell: UnixStream,
}

/// The slot of a mailbox. Each thread has its own.
pub struct Slot<T> {
    content: Sender<T>,
    bell: UnixStream,
}

pub fn mailbox<T>() -> Result<(Slot<T>, Mailbox<T>)> {
    let (sender, receiver) = channel();
    let (far, near) = UnixStream::pair()?;
    far.set_nonblocking(true)?;
    near.set_nonblocking(true)?;
    let slot = Slot {
        content: sender,
        bell: far,
    };
    let mailbox = Mailbox {
        content: receiver,
        bell: near,
    };
    Ok((slot, mailbox))
}

impl<T> Slot<T> {
    /// Put something in. It is lost if nobody has the mailbox any more.
    pub fn put(&mut self, content: T) {
        let _ = self.content.send(content);
        // A bell that cannot ring once more is ringing already.
        let _ = self.bell.write(&[1]);
    }
}

impl<T> Mailbox<T> {
    /// Take the oldest thing out. Go on until there is none, because the bell does not ring
    /// again for the rest.
    pub fn take(&mut self) -> Option<T> {
        let mut rings = [0; 64];
        while matches!(self.bell.read(&mut rings), Ok(1..)) {}
        self.content.try_recv().ok()
    }
}

impl<T> AsFd for Mailbox<T> {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.bell.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wait;
    use std::time::Duration;

    #[test]
    fn it_rings_until_it_is_empty() {
        let (mut slot, mut mailbox) = mailbox().unwrap();
        let rings = |mailbox: &Mailbox<i32>| wait(&[mailbox.as_fd()], Duration::ZERO).unwrap()[0];
        assert!(!rings(&mailbox));
        std::thread::spawn(move || {
            slot.put(1);
            slot.put(2);
        })
        .join()
        .unwrap();
        assert!(rings(&mailbox));
        assert_eq!([mailbox.take(), mailbox.take()], [Some(1), Some(2)]);
        assert_eq!(mailbox.take(), None);
    }
}
