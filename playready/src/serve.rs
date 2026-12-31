// SPDX-License-Identifier: GPL-2.0-or-later
//! Answering the two that may ask: the program that shows the film, with its licence calls, see
//! `licence`, and Base, to have pictures opened.
//!
//! Base's socket is one end of an `Opener`. Only its questions give a list's address: the program has
//! no say in it. A question names one key, and this has the maker's `Reader` open the next order of
//! the list with it. The answer is a number, never a picture. Both are answered one after the other,
//! as the library wants. A message of a wrong form from Base ends this, and so does the end of either
//! side.
use crate::licence::Licences;
use crate::maker::Reader;
use crate::wire;
use lumo_line::cast::seal::{OpenNamed, Opened};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd, BorrowedFd};

/// Until one side ends.
///
/// # Safety
/// As `Reader::open`: PlayReady is started, and the other end of `base` is Base's.
pub unsafe fn serve(
    base: BorrowedFd,
    program: BorrowedFd,
    reader: &Reader,
    licences: &mut Licences,
) -> Result<()> {
    // One byte more than the longest question shows a message that is too long.
    let mut room = vec![0; wire::LONGEST + 1];
    let mut waiting = [base, program].map(|socket| libc::pollfd {
        fd: socket.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    });
    loop {
        // SAFETY: the kernel reads and writes the two entries.
        if unsafe { libc::poll(waiting.as_mut_ptr(), 2, -1) } < 0 {
            let error = Error::last_os_error();
            if error.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        for (place, socket) in waiting.iter().enumerate() {
            if socket.revents == 0 {
                continue;
            }
            let Some(message) = receive(socket.fd, &mut room)? else {
                return Ok(());
            };
            let answer = if place == 0 {
                let question = OpenNamed::read(message).ok_or(ErrorKind::InvalidData)?;
                // SAFETY: as this function's, and the question is from Base.
                let result = unsafe { reader.open(question.open.list, question.name) };
                Opened::new(result, &[]).to_bytes()
            } else {
                licences.answer(message)
            };
            send(socket.fd, &answer)?;
        }
    }
}

/// Nothing if the other side is gone.
fn receive(number: i32, room: &mut [u8]) -> Result<Option<&[u8]>> {
    // SAFETY: the kernel writes only within the length that it gets.
    let got = unsafe { libc::recv(number, room.as_mut_ptr().cast(), room.len(), 0) };
    match usize::try_from(got) {
        Ok(0) => Ok(None),
        Ok(length) => Ok(Some(&room[..length])),
        Err(_) => Err(Error::last_os_error()),
    }
}

fn send(number: i32, bytes: &[u8]) -> Result<()> {
    let flags = libc::MSG_NOSIGNAL;
    // SAFETY: the kernel only reads the bytes.
    let sent = unsafe { libc::send(number, bytes.as_ptr().cast(), bytes.len(), flags) };
    if sent < 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}
