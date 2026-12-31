// SPDX-License-Identifier: GPL-2.0-or-later
//! Answering Base's questions to have pictures opened, one after the other.
//!
//! The socket is one end of an `Opener`, whose other end Base has. Only its questions give a list's
//! address: the program that shows the film has no say in it. A question names one key, and this has
//! the maker's `Reader` open the next order of the list with it. The answer is a number, never a
//! picture. A message of any other form ends this, and so does the end of Base's side.
use crate::maker::Reader;
use lumo_line::cast::seal::{OpenNamed, Opened};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd, BorrowedFd};

/// Until Base ends its side.
///
/// # Safety
/// As `Reader::open`: PlayReady is started, and the other end of `socket` is Base's.
pub unsafe fn serve(socket: BorrowedFd, reader: &Reader) -> Result<()> {
    // One byte more than the longest question shows a message that is too long.
    let mut room = [0; OpenNamed::LONGEST + 1];
    loop {
        let number = socket.as_raw_fd();
        // SAFETY: the kernel writes only within the length that it gets.
        let got = unsafe { libc::recv(number, room.as_mut_ptr().cast(), room.len(), 0) };
        let length = match usize::try_from(got) {
            Ok(0) => return Ok(()),
            Ok(length) => length,
            Err(_) => return Err(Error::last_os_error()),
        };
        let question = OpenNamed::read(&room[..length]).ok_or(ErrorKind::InvalidData)?;
        // SAFETY: as this function's, and the question is from Base.
        let result = unsafe { reader.open(question.open.list, question.name) };
        let answer = Opened::new(result, &[]).to_bytes();
        let flags = libc::MSG_NOSIGNAL;
        // SAFETY: the kernel only reads the bytes.
        let sent = unsafe { libc::send(number, answer.as_ptr().cast(), answer.len(), flags) };
        if sent < 0 {
            return Err(Error::last_os_error());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::cast::seal::{Open, Opener};
    use std::ffi::c_void;
    use std::os::fd::AsFd;
    use std::sync::Mutex;

    /// What the stand-in was asked to open: the context, the list and the word.
    static ASKED: Mutex<Vec<(usize, u32, u32)>> = Mutex::new(Vec::new());

    unsafe extern "C" fn query(context: *mut *mut c_void, name: *const u8, length: u32) -> i32 {
        // SAFETY: the caller's name has so many bytes.
        let name = unsafe { std::slice::from_raw_parts(name, length as usize) };
        let found = match name {
            b"known" => 8usize,
            b"nothing" => 0,
            _ => return -7,
        };
        // SAFETY: the caller's place for it.
        unsafe { context.write(found as *mut c_void) };
        0
    }

    unsafe extern "C" fn decrypt(
        context: *mut c_void,
        counter: *mut u8,
        list: *const u32,
        block: *mut u32,
        last: u32,
    ) -> i32 {
        // SAFETY: the sizes are those of `Reader::open`.
        unsafe {
            assert_eq!(std::slice::from_raw_parts(counter, 24), [0; 24]);
            assert_eq!(last, 0);
            ASKED
                .lock()
                .unwrap()
                .push((context as usize, *list, *block));
            // A success can be above zero.
            if *list == 1 { 1 } else { -5 }
        }
    }

    fn answer(opener: &mut Opener) -> Opened {
        loop {
            if let Some(answer) = opener.answer().unwrap() {
                return answer;
            }
            std::thread::yield_now();
        }
    }

    #[test]
    fn each_question_opens_with_its_own_key_until_base_is_gone() {
        let (mut opener, other) = Opener::pair().unwrap();
        let serving = std::thread::spawn(move || {
            let reader = Reader { query, decrypt };
            // SAFETY: the stand-ins keep the contract.
            unsafe { serve(other.as_fd(), &reader) }
        });
        for (list, name, expected) in [
            (1, &b"known"[..], Opened::All),
            (2, b"known", Opened::Failed(-5i32 as u32)),
            (1, b"another", Opened::Failed(-7i32 as u32)),
            (1, b"nothing", Opened::Failed(0x8000_4005)),
        ] {
            let open = Open { list, end: 0 };
            opener.ask_named(OpenNamed { open, name }).unwrap();
            assert_eq!(answer(&mut opener), expected);
        }
        assert_eq!(*ASKED.lock().unwrap(), [(8, 1, 30), (8, 2, 30)]);
        drop(opener);
        serving.join().unwrap().unwrap();
    }
}
