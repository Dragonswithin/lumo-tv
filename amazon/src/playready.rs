// SPDX-License-Identifier: GPL-2.0-or-later
//! The PlayReady library that Amazon's player loads by name, `amazon_playready.so`: its functions, each
//! passed on to `lumo-playready`, the process that has the maker's library. The connection is
//! `wire::PROGRAM_FILE`, which `streaming/src/amazon.rs` opens. Without it every step fails, and the
//! player reports that itself.
//!
//! The player goes one way for each film: `init`, the header of the film, `bind`. If there is no licence,
//! `generate_challenge`, whose answer goes to the page and from there to the service, then
//! `process_response` and `bind` again. `commit` begins the film. There is one film at a time.
//!
//! - **No packet is opened here.** The media pipeline hands each one on as it came, with the name of its
//!   key from `getKID`, and Base has it opened in the memory of the decoder. `decrypt` would give the
//!   player open packets in ordinary memory. It is refused, and no film asks for it.
//! - No key and no licence store is here. A licence passes through with its keys closed. Neither it nor
//!   the name of a key is ever written to a log.
//!
//! The answers are the player's: 0 for a success, four small numbers for what it can deal with itself,
//! see `told`, and else the library's own number.
use crate::wire::{self, FAILED, Reader, Writer, ask};
use std::ffi::c_void;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

/// The connection. Tests put theirs here.
pub static FILE: AtomicI32 = AtomicI32::new(wire::PROGRAM_FILE);
/// The name of the key in the last header, in the order that packets have it.
static KEY: Mutex<Option<[u8; wire::KEY_ID]>> = Mutex::new(None);
/// The number of the property that is the header of a film, see `ask::PROPERTY`.
const HEADER: u32 = 7;
/// The one film's decrypt context.
const SLOT: u32 = 1;
/// What a licence is asked for, as PlayReady calls it.
const RIGHT: &str = "Play";

/// The library's number and the rest of the answer. One question and its answer at a time.
fn call(question: Writer) -> (i32, Vec<u8>) {
    static TURN: Mutex<()> = Mutex::new(());
    let (question, failed) = (question.done(), (FAILED, Vec::new()));
    if question.len() > wire::LONGEST {
        return failed;
    }
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let file = FILE.load(Relaxed);
    let mut answer = vec![0; wire::LONGEST];
    // SAFETY: the kernel reads the question and writes within the answer's length.
    let got = unsafe {
        let flags = libc::MSG_NOSIGNAL;
        if libc::send(file, question.as_ptr().cast(), question.len(), flags) < 0 {
            return failed;
        }
        libc::recv(file, answer.as_mut_ptr().cast(), answer.len(), 0)
    };
    answer.truncate(usize::try_from(got).unwrap_or(0));
    match Reader(&answer).word() {
        Some(number) => (number as i32, answer.split_off(4)),
        None => failed,
    }
}

/// The library's number as the player wants to hear it. What is not in the list stays as it is, as
/// with the player's own library: it only reports it.
fn told(result: i32) -> i32 {
    match result as u32 {
        0x8004_c013 => 1,
        0x8004_c006 => 2,
        0x8004_c009 => 3,
        0x8004_c00b => 4,
        _ => result,
    }
}

/// Each step once per call in the log, with its number and nothing else.
fn say(step: &str, result: i32) -> i32 {
    crate::say(&format!("PlayReady: {step}: {:#010x}", result as u32));
    told(result)
}

fn with_right(question: Writer) -> Writer {
    let letters: Vec<u8> = RIGHT.encode_utf16().flat_map(u16::to_le_bytes).collect();
    question.word(1).field(&letters)
}

/// # Safety
/// `at` has `length` bytes, or is null.
unsafe fn bytes<'a>(at: *const u8, length: u64) -> &'a [u8] {
    match usize::try_from(length) {
        // SAFETY: as above.
        Ok(length @ 1..=wire::LONGEST) if !at.is_null() => unsafe {
            std::slice::from_raw_parts(at, length)
        },
        _ => &[],
    }
}

/// `lumo-playready` starts the library before the player begins, so this only asks whether it is there.
#[unsafe(no_mangle)]
pub extern "C" fn amazon_playready_startAPI() -> i32 {
    say("start", call(Writer::new(ask::START)).0)
}

#[unsafe(no_mangle)]
pub extern "C" fn amazon_playready_init() -> i32 {
    told(call(Writer::new(ask::START)).0)
}

/// The film's context goes. The library itself ends with the visit.
#[unsafe(no_mangle)]
pub extern "C" fn amazon_playready_shutdown() -> i32 {
    *KEY.lock().unwrap_or_else(PoisonError::into_inner) = None;
    told(call(Writer::new(ask::UNBIND).word(SLOT)).0)
}

#[unsafe(no_mangle)]
pub extern "C" fn amazon_playready_stopAPI() -> i32 {
    amazon_playready_shutdown()
}

/// The player wants a new store of licences after a failure. The store is `lumo-playready`'s, and other
/// services have licences in it, so it stays.
#[unsafe(no_mangle)]
pub extern "C" fn amazon_playready_reset() -> i32 {
    say("reset, which keeps the store", 0)
}

/// # Safety
/// `header` has `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amazon_playready_set_protection_header(
    header: *const u8,
    length: u64,
) -> i32 {
    // SAFETY: as above.
    let header = unsafe { bytes(header, length) };
    let mut key = KEY.lock().unwrap_or_else(PoisonError::into_inner);
    *key = None;
    let mut result = call(Writer::new(ask::REINITIALIZE)).0;
    if result >= 0 {
        result = call(Writer::new(ask::PROPERTY).word(HEADER).field(header)).0;
    }
    if result >= 0 {
        let (number, name) = call(Writer::new(ask::HEADER_KEY));
        *key = Reader(&name).field().and_then(key_name);
        result = if number >= 0 && key.is_none() {
            FAILED
        } else {
            number
        };
    }
    say("header", result)
}

/// The name of a key as packets have it, from the letters in a header. PlayReady stores the first three
/// numbers of the name with their last byte first, and packets have them the other way round.
fn key_name(letters: &[u8]) -> Option<[u8; wire::KEY_ID]> {
    let mut name = Vec::new();
    let (mut bits, mut count) = (0u32, 0);
    for &[letter, high] in letters.as_chunks::<2>().0 {
        let six = match letter {
            _ if high != 0 => return None,
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | 0 => break,
            _ => return None,
        };
        (bits, count) = ((bits << 6) | u32::from(six), count + 6);
        if count >= 8 {
            count -= 8;
            name.push((bits >> count) as u8);
        }
    }
    let mut name: [u8; wire::KEY_ID] = name.try_into().ok()?;
    for number in [0..4, 4..6, 6..8] {
        name[number].reverse();
    }
    Some(name)
}

/// # Safety
/// `name` has 16 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amazon_playready_getKID(name: *mut u8) -> i32 {
    let key = KEY.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(key) = key.filter(|_| !name.is_null()) else {
        return FAILED;
    };
    // SAFETY: as above.
    unsafe { name.copy_from_nonoverlapping(key.as_ptr(), key.len()) };
    0
}

/// `to` is where the service is, which the page knows better, and `made` the question for it. A
/// buffer that is null has no room, and the answer then says how much it would take.
///
/// # Safety
/// Both have as many bytes as the number says that goes with them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amazon_playready_generate_challenge(
    to: *mut u8,
    to_length: *mut u32,
    made: *mut u8,
    length: *mut u32,
) -> i32 {
    if to_length.is_null() || length.is_null() {
        return FAILED;
    }
    // SAFETY: as above.
    let rooms = unsafe {
        [
            if to.is_null() { 0 } else { *to_length },
            if made.is_null() { 0 } else { *length },
        ]
    };
    let question = with_right(Writer::new(ask::USUAL_CHALLENGE));
    let (result, answer) = call(question.word(rooms[0]).word(rooms[1]));
    let mut answer = Reader(&answer);
    let (Some(first), Some(second)) = (answer.word(), answer.word()) else {
        return say("question for a licence", result.min(FAILED));
    };
    for ((place, number), (room, needed)) in [(to, to_length), (made, length)]
        .into_iter()
        .zip(rooms.into_iter().zip([first, second]))
    {
        let part = answer.field().unwrap_or_default();
        // SAFETY: as above, and no more than the room is written.
        unsafe {
            number.write(needed);
            if !place.is_null() {
                place.copy_from_nonoverlapping(part.as_ptr(), part.len().min(room as usize));
            }
        }
    }
    say("question for a licence", result)
}

/// # Safety
/// `licence` has `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amazon_playready_process_response(licence: *const u8, length: u64) -> i32 {
    // SAFETY: as above.
    let licence = unsafe { bytes(licence, length) };
    say(
        "licence",
        call(Writer::new(ask::USUAL_RESPONSE).field(licence)).0,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn amazon_playready_bind() -> i32 {
    let question = Writer::new(ask::USUAL_BIND).word(SLOT);
    say("bind", call(with_right(question)).0)
}

#[unsafe(no_mangle)]
pub extern "C" fn amazon_playready_commit() -> i32 {
    say("commit", call(Writer::new(ask::COMMIT).word(1)).0)
}

/// See the header of this file. The name goes to the log, so that a film that asks can be seen.
#[unsafe(no_mangle)]
pub extern "C" fn amazon_playready_decrypt(_: *mut c_void) -> i32 {
    call(Writer::new(ask::REFUSED).field(b"amazon_playready_decrypt"));
    FAILED
}

#[cfg(test)]
#[path = "playready_tests.rs"]
mod tests;
