// SPDX-License-Identifier: GPL-2.0-or-later
//! What the receiver's Widevine part asks the sealed part of the chip, passed on to another process.
//!
//! That part of the receiver negotiates the licence of a protected movie. It has no key itself. For
//! every step with one, it calls a function of `liboemcrypto_libtee.so`: load the licence as it came
//! from the service, sign a request, say which key comes next. The maker's library of that name works
//! on the registers of the chip itself. This file stands in its place with the same functions, and has
//! nothing but a connection to the process that has the maker's one, see `sealed`. So the receiver
//! needs no device for it.
//!
//! `KNOWN` has every function with what its words are, and `form` does the rest. The numbers in the
//! names belong to the maker's library. What they are for is in the public interface of Widevine, with
//! which every such library has to agree, and also the results: 0 is success.
//!
//! The TV's YouTube program links the same functions, so its library has this file too. That program
//! also asks whether the TV has its box of keys, and only for it `has_session` is kept.
//!
//! Some functions would give the receiver an open picture, or let a page use a key for its own data.
//! They get a no here and do not even have a kind of question, so a receiver in the wrong hands cannot
//! ask for it either.
pub mod form;

use form::Word::{self, Answer, Byte, Bytes, Fill, Inside, Keys, Message, Number, Piece, Room};
use lumo_line::cast::seal::{SOCKET, is_connection};
use std::ffi::{CString, c_char};
#[cfg(no_chromium)]
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, Once, OnceLock};

/// Nothing works without a success of the first function.
const NOT_READY: usize = 1;
/// The answer to what nobody here may ask for: this TV does not have it.
const REFUSED: usize = 25;
/// Something else went wrong.
pub const FAILED: usize = 28;
/// How long the chip may take. It checks and makes signatures with long keys, one after the other,
/// and a picture can be first. Without a limit a fault there would stop the receiver.
const PATIENCE: libc::timeval = libc::timeval {
    tv_sec: 10,
    tv_usec: 0,
};

/// The level of security, the only answer that is a text.
pub const LEVEL: u32 = 23;
/// It has no more letters than this.
pub const LETTERS: usize = 16;

/// A key in a licence: its name, the start for its cipher, the wrapped key, and what it may be used
/// for, with the start for that.
const KEY: &[Word] = &[Piece, Inside(16), Piece, Inside(16), Inside(16)];
/// The same when only its time changes.
const TIME: &[Word] = &[Piece, Inside(16), Inside(16)];

/// Every function that the receiver may use. Most begin with the number of a session.
const KNOWN: [(u32, &[Word]); 32] = [
    // Begin and end.
    (1, &[]),
    (2, &[]),
    // Whether this TV has a good box of keys. It changes nothing.
    (5, &[]),
    // Who this TV is, wrapped for Google, and its public number.
    (4, &[Room]),
    (7, &[Room]),
    (6, &[Fill]),
    // Sessions, and how many there can be and are.
    (9, &[Answer]),
    (10, &[Number]),
    (37, &[Answer]),
    (38, &[Answer]),
    // Keys for the messages of a session. The chip makes them from two texts and keeps them.
    (12, &[Number, Bytes, Bytes]),
    (21, &[Number, Bytes, Bytes, Bytes]),
    // Sign a request. The last one does it with the certificate, in one of two ways.
    (14, &[Number, Answer]),
    (13, &[Number, Bytes, Room]),
    (36, &[Number, Bytes, Room, Number]),
    // A certificate for one web page: wrap it for this chip as it comes from Google, and use it.
    (
        18,
        &[Number, Message, Bytes, Inside(4), Piece, Inside(16), Room],
    ),
    (19, &[Number, Bytes]),
    // A licence with its signature, more time for one, and which of its keys comes next.
    (
        35,
        &[
            Number,
            Message,
            Bytes,
            Inside(16),
            Inside(64),
            Keys(KEY),
            Piece,
        ],
    ),
    (16, &[Number, Message, Bytes, Keys(TIME)]),
    (17, &[Number, Bytes]),
    // The version of the interface, the level of security and what the screen's cable can do.
    (22, &[]),
    (LEVEL, &[]),
    // The same for a program that was built with an older form of the question, as the TV's browser.
    (28, &[Byte, Byte]),
    (44, &[Answer, Answer]),
    // The table of licences that count how often or how long somebody has watched.
    (29, &[]),
    (39, &[]),
    (30, &[]),
    (31, &[Bytes]),
    (32, &[Number, Bytes, Room]),
    (33, &[Number, Bytes, Bytes, Bytes]),
    (34, &[]),
    (43, &[Bytes]),
];

/// What the words of a function are, or nothing if the receiver may not use it.
pub fn kinds(number: u32) -> Option<&'static [Word]> {
    let known = KNOWN.iter().find(|(known, _)| *known == number);
    known.map(|(_, kinds)| *kinds)
}

/// Whether this function answers with a result. Three answer with a number or a yes, and one with a text.
pub fn is_result(number: u32) -> bool {
    !matches!(number, 22 | LEVEL | 29 | 39)
}

/// The number at the end of a name.
const fn number_of(name: &str) -> u32 {
    let [.., tens, ones] = name.as_bytes() else {
        panic!("no number")
    };
    ((*tens - b'0') * 10 + (*ones - b'0')) as u32
}

macro_rules! functions {
    ($($name:ident($($word:ident)*);)*) => {
        $(
            #[unsafe(no_mangle)]
            unsafe extern "C" fn $name($($word: usize),*) -> usize {
                // SAFETY: the receiver calls this function with its own words.
                unsafe { ask(const { number_of(stringify!($name)) }, &[$($word),*]) }
            }
        )*
        /// Each function and how many words it takes.
        #[cfg(test)]
        const FUNCTIONS: &[(&str, usize)] =
            &[$((stringify!($name), <[&str]>::len(&[$(stringify!($word)),*]))),*];
    };
}

functions! {
    _oecc01();
    _oecc02();
    _oecc04(a b);
    _oecc05();
    _oecc06(a b);
    _oecc07(a b);
    _oecc09(a);
    _oecc10(a);
    _oecc12(a b c d e);
    _oecc13(a b c d e);
    _oecc14(a b);
    _oecc16(a b c d e f g);
    _oecc17(a b c);
    _oecc18(a b c d e f g h i j k);
    _oecc19(a b c);
    _oecc21(a b c d e f g);
    _oecc22();
    _oecc23();
    _oecc28(a b);
    _oecc29();
    _oecc30();
    _oecc31(a b);
    _oecc32(a b c d e);
    _oecc33(a b c d e f g);
    _oecc34();
    _oecc35(a b c d e f g h i j k);
    _oecc36(a b c d e f);
    _oecc37(a);
    _oecc38(a);
    _oecc39();
    _oecc43(a b);
    _oecc44(a b);
    // An open picture or open sound for the receiver, with and without a cipher.
    _oecc11();
    _oecc40();
    // Ciphers and signatures for the data of a page, with a key from a licence.
    _oecc24();
    _oecc25();
    _oecc26();
    _oecc27();
}

/// Whether a process is there that has the sealed part. Without one no protected movie can play.
pub fn is_ready() -> bool {
    // The tests of such movies have none, and they do not open anything.
    if cfg!(test) {
        return true;
    }
    let mut state = libc::pollfd {
        fd: SOCKET,
        events: 0,
        revents: 0,
    };
    // Without a question for events, the kernel only tells whether the other end is gone.
    // SAFETY: it reads and writes this one entry.
    is_connection(SOCKET) && unsafe { libc::poll(&mut state, 1, 0) } == 0
}

/// How many sessions the program has open.
#[cfg(no_chromium)]
static SESSIONS: AtomicU32 = AtomicU32::new(0);

/// Whether the program has a session, which it opens before the first licence of a page. Its film can
/// then be a protected one even if the first packets are not.
#[cfg(no_chromium)]
pub fn has_session() -> bool {
    SESSIONS.load(Relaxed) != 0
}

/// Keep the number of sessions after a function with this result.
#[cfg(no_chromium)]
fn count(number: u32, result: usize) {
    match number {
        2 => SESSIONS.store(0, Relaxed),
        9 if result == 0 => {
            SESSIONS.fetch_add(1, Relaxed);
        }
        // The chip closes a session only once.
        10 if result == 0 && has_session() => {
            SESSIONS.fetch_sub(1, Relaxed);
        }
        _ => {}
    }
}

/// Keep the connection away from programs that the receiver starts, such as those for its pages.
pub fn keep() {
    // SAFETY: the call changes one flag of a file, or fails if there is no such file.
    unsafe { libc::fcntl(SOCKET, libc::F_SETFD, libc::FD_CLOEXEC) };
}

/// Have another process call the maker's function with this number.
///
/// SAFETY: these are the words of such a call.
unsafe fn ask(number: u32, words: &[usize]) -> usize {
    let Some(kinds) = kinds(number) else {
        return REFUSED;
    };
    // SAFETY: the table says what this function takes.
    let answer = unsafe { form::question(number, kinds, words) }.and_then(|m| exchange(&m));
    if number == LEVEL {
        return level(answer.as_deref()) as usize;
    }
    // SAFETY: as above, and the receiver waits for what this writes.
    let result = answer.and_then(|answer| unsafe { form::give(&answer, kinds, words) });
    let result = result.map_or_else(|| without(number), |result| result as usize);
    #[cfg(no_chromium)]
    count(number, result);
    result
}

/// The result of a function if there is no answer.
fn without(number: u32) -> usize {
    match number {
        1 => NOT_READY,
        _ if is_result(number) => FAILED,
        // There is no number, and it is no yes.
        _ => 0,
    }
}

/// The receiver never gives this text back, so there is one for the whole time.
fn level(answer: Option<&[u8]>) -> *const c_char {
    static LEVEL: OnceLock<CString> = OnceLock::new();
    let text = answer.and_then(|answer| CString::new(answer.get(4..)?).ok());
    match text {
        Some(text) => LEVEL.get_or_init(|| text).as_ptr(),
        None => LEVEL.get().map_or(c"".as_ptr(), |text| text.as_ptr()),
    }
}

fn exchange(question: &[u8]) -> Option<Vec<u8>> {
    /// One question at a time, because the answers have no names. The memory for them stays.
    static TURN: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    let mut room = TURN.lock().ok()?;
    // Longer than any answer, with the words between its parts.
    room.resize(form::LONGEST + 1024, 0);
    let limit = PATIENCE;
    // SAFETY: the kernel reads and writes only within the lengths that it gets.
    let got = unsafe {
        let size = size_of::<libc::timeval>() as libc::socklen_t;
        let time = (&raw const limit).cast();
        libc::setsockopt(SOCKET, libc::SOL_SOCKET, libc::SO_RCVTIMEO, time, size);
        let bytes = question.as_ptr().cast();
        if libc::send(SOCKET, bytes, question.len(), libc::MSG_NOSIGNAL) < 0 {
            static ONCE: Once = Once::new();
            ONCE.call_once(|| crate::say("nobody is there who could ask the chip for a licence"));
            return None;
        }
        libc::recv(SOCKET, room.as_mut_ptr().cast(), room.len(), 0)
    };
    match usize::try_from(got) {
        Ok(length @ 1..) => Some(room[..length].to_vec()),
        _ => {
            // A late answer must not become the one to the next question. So this was the last one,
            // until the next start. SAFETY: the call ends the connection.
            unsafe { libc::shutdown(SOCKET, libc::SHUT_RDWR) };
            crate::say("nobody answers for protected movies any more");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(kinds: &[Word]) -> usize {
        let one = |kind: &Word| match kind {
            Number | Inside(_) | Answer | Byte => 1,
            Bytes | Message | Piece | Room | Fill | Keys(_) => 2,
        };
        kinds.iter().map(one).sum()
    }

    #[test]
    fn every_function_has_its_words_in_the_table_or_is_refused() {
        let mut asked = 0;
        for (name, count) in FUNCTIONS {
            let number = number_of(name);
            match kinds(number) {
                Some(kinds) => {
                    assert_eq!(*count, words(kinds), "{name}");
                    asked += 1;
                }
                None => assert!([11, 24, 25, 26, 27, 40].contains(&number), "{name}"),
            }
        }
        assert_eq!((asked, FUNCTIONS.len()), (KNOWN.len(), 38));
        // Another number twice in the table would never be found.
        for (i, (number, _)) in KNOWN.iter().enumerate() {
            assert!(KNOWN[..i].iter().all(|(other, _)| other != number));
        }
    }

    #[test]
    fn an_open_picture_or_a_key_for_a_page_is_refused_without_a_question() {
        // SAFETY: these functions look at none of their words.
        unsafe {
            for refused in [_oecc11, _oecc24, _oecc25, _oecc26, _oecc27, _oecc40] {
                assert_eq!(refused(), REFUSED);
            }
        }
    }

    #[cfg(no_chromium)]
    #[test]
    fn a_program_has_a_session_from_its_opening_to_its_end() {
        for (number, result, is_open) in [
            (9, FAILED, false),
            (9, 0, true),
            (9, 0, true),
            (10, 0, true),
            (10, FAILED, true),
            (10, 0, false),
            (9, 0, true),
            (2, 0, false),
        ] {
            count(number, result);
            assert_eq!(has_session(), is_open, "{number} {result}");
        }
    }

    #[test]
    fn nobody_hears_that_something_works_without_an_answer() {
        assert_eq!(without(1), NOT_READY);
        assert!(without(35) == FAILED && without(9) == FAILED);
        assert!([22, 29, 39].iter().all(|number| without(*number) == 0));
        // SAFETY: both are texts with a 0 at their end.
        unsafe {
            use std::ffi::CStr;
            assert_eq!(CStr::from_ptr(level(None)), c"");
            assert_eq!(CStr::from_ptr(level(Some(b"\0\0\0\0L1"))), c"L1");
            // The first answer stays, also when somebody asks again after the end.
            assert_eq!(CStr::from_ptr(level(None)), c"L1");
        }
    }
}
