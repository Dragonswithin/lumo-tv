// SPDX-License-Identifier: GPL-2.0-or-later
//! The small helpers that the programs take from the maker's libraries: a queue between threads, a
//! decoder for base64 and a log.
//!
//! The program has 144 bytes for a queue and only hands their address on. The first word holds the
//! address of the queue made here. A queue lives as long as the program.
use crate::FAILED;
use std::collections::VecDeque;
use std::ffi::{c_char, c_void};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// Entries of `size` bytes, at most `room` of them.
struct Queue {
    entries: Mutex<VecDeque<Box<[u8]>>>,
    changed: Condvar,
    room: usize,
    size: usize,
}
/// What the program keeps.
type Place = *mut *const Queue;

/// Why a call has nothing to give.
const NO_ERROR: i32 = 0;
const TIME_IS_OVER: i32 = 1;

#[unsafe(no_mangle)]
unsafe extern "C" fn QueueInit(queue: Place, room: usize, size: usize) {
    let made = Queue {
        entries: Mutex::default(),
        changed: Condvar::new(),
        room,
        size,
    };
    // SAFETY: here and below, the program passes its own places, with room for what is written.
    unsafe { *queue = Box::into_raw(Box::new(made)) };
}
/// Waits while the queue is full.
#[unsafe(no_mangle)]
unsafe extern "C" fn QueueInsert(queue: Place, entry: *const u8) -> i32 {
    let (queue, entry) = unsafe {
        let queue = &**queue;
        (queue, std::slice::from_raw_parts(entry, queue.size))
    };
    let mut entries = queue.entries.lock().unwrap();
    while entries.len() >= queue.room {
        entries = queue.changed.wait(entries).unwrap();
    }
    entries.push_back(entry.into());
    queue.changed.notify_all();
    1
}
#[unsafe(no_mangle)]
unsafe extern "C" fn QueueItems(queue: Place) -> i32 {
    unsafe { &**queue }.entries.lock().unwrap().len() as i32
}
/// Waits so many milliseconds for an entry, or for ever with a negative number. Gives 1 with one.
#[unsafe(no_mangle)]
unsafe extern "C" fn QueueRemoveTimeout(
    queue: Place,
    out: *mut u8,
    milliseconds: i32,
    error: *mut i32,
) -> i32 {
    let queue = unsafe { &**queue };
    let end = u64::try_from(milliseconds)
        .ok()
        .map(|time| Instant::now() + Duration::from_millis(time));
    let mut entries = queue.entries.lock().unwrap();
    loop {
        if let Some(entry) = entries.pop_front() {
            unsafe {
                out.copy_from_nonoverlapping(entry.as_ptr(), entry.len());
                *error = NO_ERROR;
            }
            queue.changed.notify_all();
            return 1;
        }
        entries = match end.map(|end| end.saturating_duration_since(Instant::now())) {
            Some(Duration::ZERO) => {
                unsafe { *error = TIME_IS_OVER };
                return 0;
            }
            Some(left) => queue.changed.wait_timeout(entries, left).unwrap().0,
            None => queue.changed.wait(entries).unwrap(),
        };
    }
}

/// The bytes of a text in base64, as RFC 4648 has it. Ends of lines count as nothing.
fn decode(text: &[u8]) -> Option<Vec<u8>> {
    let (mut out, mut bits, mut count) = (Vec::new(), 0u32, 0);
    let mut letters = text.iter().filter(|it| !it.is_ascii_whitespace());
    for letter in letters.by_ref() {
        let value = match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | 0 => break,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    // One letter alone is too little for a byte.
    (count != 6 && letters.all(|it| matches!(it, b'=' | 0))).then_some(out)
}

/// `room` has the size of the place and gets the number of bytes.
#[unsafe(no_mangle)]
unsafe extern "C" fn trid_base64_decode(
    text: *const u8,
    length: usize,
    out: *mut u8,
    room: *mut usize,
) -> i32 {
    unsafe {
        match decode(std::slice::from_raw_parts(text, length)) {
            Some(bytes) if bytes.len() <= *room => {
                out.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
                *room = bytes.len();
                0
            }
            _ => FAILED,
        }
    }
}

/// The program asks these two before it logs. 0 is the level at which it says nothing.
#[unsafe(no_mangle)]
static __trid_debug_min: i32 = 0;
#[unsafe(no_mangle)]
static TRID_CAT_DEFAULT: usize = 0;
#[unsafe(no_mangle)]
extern "C" fn trid_debug_init(_: *const c_char) -> i32 {
    0
}
/// The kind of a message, which only `trid_debug_log` would use.
#[unsafe(no_mangle)]
extern "C" fn trid_debug_category_new(_: *const c_char, _: u32, _: *const c_char) -> *const c_void {
    (&raw const TRID_CAT_DEFAULT).cast()
}
#[unsafe(no_mangle)]
extern "C" fn trid_debug_log() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_queue_keeps_the_order_and_waits() {
        let mut place: *const Queue = std::ptr::null();
        let (mut out, mut error) = ([0u8; 2], 7);
        // SAFETY: the entries and the place for one have two bytes.
        unsafe {
            QueueInit(&mut place, 2, 2);
            assert_eq!(
                QueueRemoveTimeout(&mut place, out.as_mut_ptr(), 2, &mut error),
                0
            );
            assert_eq!(error, TIME_IS_OVER);
            QueueInsert(&mut place, [1, 2].as_ptr());
            QueueInsert(&mut place, [3, 4].as_ptr());
            assert_eq!(QueueItems(&mut place), 2);
            // A third one has to wait for room.
            let shared = place.addr();
            let third = std::thread::spawn(move || {
                let mut place = std::ptr::with_exposed_provenance(shared);
                QueueInsert(&mut place, [5, 6].as_ptr())
            });
            for want in [[1, 2], [3, 4], [5, 6]] {
                assert_eq!(
                    QueueRemoveTimeout(&mut place, out.as_mut_ptr(), -1, &mut error),
                    1
                );
                assert_eq!((out, error), (want, NO_ERROR));
            }
            assert_eq!(third.join().unwrap(), 1);
        }
    }

    #[test]
    fn base64_is_that_of_the_standard() {
        // The examples of RFC 4648.
        for (text, want) in [
            ("", ""),
            ("Zg==", "f"),
            ("Zm8=", "fo"),
            ("Zm9v", "foo"),
            ("Zm9v\nYmE=\n", "fooba"),
            ("Zm9vYmFy", "foobar"),
        ] {
            assert_eq!(decode(text.as_bytes()).as_deref(), Some(want.as_bytes()));
        }
        for wrong in ["Z", "Zg=v", "Zm9!"] {
            assert_eq!(decode(wrong.as_bytes()), None);
        }
    }
}
