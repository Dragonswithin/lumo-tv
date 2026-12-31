// SPDX-License-Identifier: GPL-2.0-or-later
//! The keys of a page. The browser asks the platform for a file to wait on, and reads one key
//! whenever something is there. Lumo gives it the end of a pipe that `lumo-streaming` holds as
//! number `FILE`, so the browser opens no device and gets the keys that Lumo passes on, no others.
//!
//! A record is two bytes: the letter of the key, as the base sends it to an app (`line::web`),
//! and 1 for pressed or 0 for released. The browser wants the numbers that web pages see.

use crate::shared::cxx::This;
use core::ffi::{c_int, c_void};

/// Where `lumo-streaming` puts the pipe, after `frames::SCREEN`, the two of the media library and
/// the connection of `licence`.
pub const FILE: c_int = 8;
/// Chromium's numbers for a key that went down and one that came up.
const PRESSED: c_int = 7;
const RELEASED: c_int = 8;

/// The number a page reads in `keyCode`, which is the Windows virtual key code.
fn code(letter: u8) -> Option<c_int> {
    Some(match letter {
        b'L' => 37,
        b'U' => 38,
        b'R' => 39,
        b'D' => 40,
        b'O' => 13,
        // Backspace, which pages for TVs take as "back".
        b'B' => 8,
        _ => return None,
    })
}

/// A copy, because the browser may close what it gets.
pub unsafe extern "C" fn open(_: This) -> c_int {
    // SAFETY: the call reads one number.
    unsafe { libc::fcntl(FILE, libc::F_DUPFD_CLOEXEC, FILE + 1) }
}

pub unsafe extern "C" fn read(_: This, file: c_int, key: *mut c_int, state: *mut c_int) -> bool {
    let mut record = [0u8; 2];
    // SAFETY: two bytes are read into two.
    let count = unsafe { libc::read(file, record.as_mut_ptr().cast::<c_void>(), 2) };
    let Some(number) = code(record[0]).filter(|_| count == 2) else {
        return false;
    };
    // SAFETY: the browser gives a place for each answer.
    unsafe {
        *key = number;
        *state = if record[1] == 1 { PRESSED } else { RELEASED };
    }
    true
}
