// SPDX-License-Identifier: GPL-2.0-or-later
//! The way of a film through the player's calls, against the answers of `lumo-playready` with stand-ins
//! for the maker's functions.
use super::*;
use playready_lumo::licence::{Calls, Licences, Policy, Right, Usual};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::ptr::null_mut;

#[path = "../../playready/program/src/tests/sessions.rs"]
mod maker_sessions;

const NO_LICENCE: i32 = 0x8004_c013_u32 as i32;
/// The name of the key as a header has it, and as packets have it.
const LETTERS: &str = "AwIBAAUEBwYICQoLDA0ODw==";
const NAME: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
static LICENCE: AtomicI32 = AtomicI32::new(NO_LICENCE);

unsafe extern "C" fn reinitialize(_: *mut c_void) -> i32 {
    0
}
unsafe extern "C" fn property(_: *mut c_void, id: u32, data: *const u8, length: u32) -> i32 {
    // SAFETY: the data has so many bytes.
    let data = unsafe { std::slice::from_raw_parts(data, length as usize) };
    if (id, data) == (HEADER, b"header") {
        0
    } else {
        -1
    }
}
unsafe extern "C" fn key(_: *mut c_void, id: u32, name: *mut u8, length: *mut u32) -> i32 {
    let letters: Vec<u8> = LETTERS.encode_utf16().flat_map(u16::to_le_bytes).collect();
    // SAFETY: the room is longer than these letters.
    unsafe {
        assert!(id == 0 && *length as usize >= letters.len());
        name.copy_from_nonoverlapping(letters.as_ptr(), letters.len());
        length.write(letters.len() as u32);
    }
    0
}
unsafe extern "C" fn usual_challenge(
    _: *mut c_void,
    rights: *const *const Right,
    count: u32,
    _: *const c_void,
    _: *const u16,
    _: u32,
    to: *mut u8,
    to_length: *mut u32,
    _: *mut u16,
    _: *mut u32,
    made: *mut u8,
    length: *mut u32,
) -> i32 {
    // SAFETY: the sizes are those of the caller.
    unsafe {
        assert_eq!((count, (**rights).length), (1, RIGHT.len() as u32));
        to_length.write(0);
        to.write(0);
        made.copy_from_nonoverlapping(b"question".as_ptr(), 8);
        length.write(8);
    }
    0
}
unsafe extern "C" fn usual_response(
    _: *mut c_void,
    flags: u32,
    _: *const c_void,
    _: *const c_void,
    licence: *const u8,
    length: u32,
    _: *mut u8,
) -> i32 {
    // SAFETY: the licence has so many bytes.
    let licence = unsafe { std::slice::from_raw_parts(licence, length as usize) };
    assert_eq!((flags, licence), (1, &b"licence"[..]));
    LICENCE.store(0, Relaxed);
    0
}
unsafe extern "C" fn usual_bind(
    _: *mut c_void,
    _: *const *const Right,
    _: u32,
    hear: Option<Policy>,
    pv: *const c_void,
    _: *mut c_void,
) -> i32 {
    // SAFETY: a call of a kind without levels.
    assert_eq!(unsafe { hear.unwrap()(std::ptr::null(), 2, pv) }, 0);
    LICENCE.load(Relaxed)
}
unsafe extern "C" fn commit(_: *mut c_void, _: Option<Policy>, _: *const c_void) -> i32 {
    0
}
unsafe extern "C" fn unbind(_: *mut c_void, _: *mut c_void) -> i32 {
    0
}
unsafe extern "C" fn query(_: *mut *mut c_void, _: *const u8, _: u32) -> i32 {
    unreachable!("only Base's questions ask that")
}
unsafe extern "C" fn no_challenge(
    _: *mut c_void,
    _: *const *const Right,
    _: u32,
    _: *const c_void,
    _: *const c_void,
    _: u32,
    _: *mut u8,
    _: *mut u32,
    _: *mut u8,
    _: *mut u32,
    _: *mut u8,
    _: *mut u32,
    _: *const u8,
    _: u32,
) -> i32 {
    unreachable!("Netflix's")
}
unsafe extern "C" fn no_response(
    _: *mut c_void,
    _: *const c_void,
    _: *const c_void,
    _: *const c_void,
    _: *const u8,
    _: u32,
    _: *mut u8,
    _: *mut u8,
) -> i32 {
    unreachable!("Netflix's")
}
unsafe extern "C" fn no_bind(
    _: *mut c_void,
    _: *const *const Right,
    _: u32,
    _: Option<Policy>,
    _: *const c_void,
    _: *const u8,
    _: *mut c_void,
) -> i32 {
    unreachable!("Netflix's")
}

const CALLS: Calls = Calls {
    reinitialize,
    property,
    challenge: no_challenge,
    response: no_response,
    bind: no_bind,
    commit,
    query,
    unbind,
    usual: Usual {
        key,
        challenge: usual_challenge,
        response: usual_response,
        bind: usual_bind,
    },
    sessions: maker_sessions::SESSIONS,
};

/// `lumo-playready` as far as it answers the player, until the player is gone. The result is its log.
fn answering(other: OwnedFd) -> std::thread::JoinHandle<Vec<String>> {
    std::thread::spawn(move || {
        let said = Mutex::new(Vec::new());
        let log = |line: &str| said.lock().unwrap().push(line.to_string());
        // SAFETY: the stand-ins keep the contract, and the kernel stays within the room.
        unsafe {
            let mut licences = Licences::new(&CALLS, null_mut(), &log);
            let mut room = vec![0; wire::LONGEST];
            while let Ok(length @ 1..) = usize::try_from(libc::recv(
                other.as_raw_fd(),
                room.as_mut_ptr().cast(),
                room.len(),
                0,
            )) {
                let answer = licences.answer(&room[..length]);
                libc::send(
                    other.as_raw_fd(),
                    answer.as_ptr().cast(),
                    answer.len(),
                    libc::MSG_NOSIGNAL,
                );
            }
        }
        said.into_inner().unwrap()
    })
}

#[test]
fn a_film_gets_its_licence_and_no_packet_is_opened_here() {
    let mut ends = [0; 2];
    // SAFETY: the kernel writes two new numbers.
    let [mine, other] = unsafe {
        let made = libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET, 0, ends.as_mut_ptr());
        assert_eq!(made, 0);
        ends.map(|end| OwnedFd::from_raw_fd(end))
    };
    let answering = answering(other);
    FILE.store(mine.as_raw_fd(), Relaxed);
    let mut name = [0; 16];
    // SAFETY, for all below: each place has the size that goes with it.
    unsafe {
        assert_eq!(amazon_playready_startAPI(), 0);
        assert_eq!(amazon_playready_init(), 0);
        assert!(amazon_playready_getKID(name.as_mut_ptr()) < 0);
        assert_eq!(
            amazon_playready_set_protection_header(b"header".as_ptr(), 6),
            0
        );
        assert_eq!(amazon_playready_getKID(name.as_mut_ptr()), 0);
        assert_eq!(name, NAME);

        assert_eq!(amazon_playready_bind(), 1, "it has no licence yet");
        let (mut to, mut made) = ([0; 64], [0; 64]);
        let (mut to_length, mut length) = (64, 64);
        let result = amazon_playready_generate_challenge(
            to.as_mut_ptr(),
            &mut to_length,
            made.as_mut_ptr(),
            &mut length,
        );
        assert_eq!((result, length, &made[..8]), (0, 8, &b"question"[..]));
        assert_eq!(amazon_playready_process_response(b"licence".as_ptr(), 7), 0);
        assert_eq!(amazon_playready_bind(), 0);
        assert_eq!(amazon_playready_commit(), 0);

        assert!(amazon_playready_decrypt(null_mut()) < 0);
        // A header that the library does not take leaves no key behind.
        assert!(amazon_playready_set_protection_header(b"other".as_ptr(), 5) < 0);
        assert!(amazon_playready_getKID(name.as_mut_ptr()) < 0);
        assert_eq!(amazon_playready_stopAPI(), 0);
    }
    drop(mine);
    assert_eq!(
        answering.join().unwrap(),
        ["refused: amazon_playready_decrypt"]
    );
}

#[test]
fn only_a_whole_name_of_a_key_counts() {
    let letters =
        |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    assert_eq!(key_name(&letters(LETTERS)), Some(NAME));
    for wrong in [
        "",
        "AwIBAAUE",
        "AwIBAAUEBwYICQoLDA0ODxAR",
        "AwIBAAUEBwYICQoLDA0OD?==",
    ] {
        assert_eq!(key_name(&letters(wrong)), None, "{wrong}");
    }
}
