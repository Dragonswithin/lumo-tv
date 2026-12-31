// SPDX-License-Identifier: GPL-2.0-or-later
//! The calls of Netflix's program besides those for the licence of a film: short licences, the store,
//! the secure stops and the library's version. Each goes to `lumo-playready` as it is and comes back
//! with the library's own answer, see `playready/src/licence/sessions.rs`.
use super::{FAILED, Text, bytes, call, g_dstrReqTagPlayReadyClientVersionData, simple};
use crate::wire::{self, Reader, Writer, ask};
use std::ffi::c_void;
use std::sync::Once;

/// Ask, and put the word behind the library's number at this place.
///
/// # Safety
/// `place` is null or has room for one `T`.
unsafe fn count<T: TryFrom<u32>>(question: u32, place: *mut T) -> i32 {
    if place.is_null() {
        return FAILED;
    }
    let (result, answer) = call(Writer::new(question));
    let word = Reader(&answer).word().and_then(|word| word.try_into().ok());
    let Some(word) = word else {
        return if result < 0 { result } else { FAILED };
    };
    // SAFETY: as above.
    unsafe { place.write(word) };
    result
}

/// # Safety
/// `id` is null or has 16 bytes.
unsafe fn about(question: u32, id: *const u8) -> i32 {
    if id.is_null() {
        return FAILED;
    }
    // SAFETY: as above.
    let id = unsafe { bytes(id, wire::STOP_ID) };
    call(Writer::new(question).field(id)).0
}

/// How many short licences can be open at once.
///
/// # Safety
/// `limit` is a place for a number, here and in the other calls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Drm_LicenseAcq_GetLdlSessionsLimit_Netflix(
    _: *mut c_void,
    limit: *mut u32,
) -> i32 {
    // SAFETY: as above.
    unsafe { count(ask::LIMIT, limit) }
}

/// The program asked for a licence and does not want it anymore.
///
/// # Safety
/// `key` has the 16 bytes that the program asked with.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Drm_LicenseAcq_CancelChallenge_Netflix(
    _: *mut c_void,
    key: *const u8,
) -> i32 {
    // SAFETY: as above.
    unsafe { about(ask::CANCEL, key) }
}

/// The licences of the film that the program has named last. It names none here.
///
/// # Safety
/// As above.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Drm_StoreMgmt_DeleteLicenses(
    _: *mut c_void,
    header: *const c_void,
    deleted: *mut u32,
) -> i32 {
    if !header.is_null() {
        return FAILED;
    }
    // SAFETY: as above.
    unsafe { count(ask::DELETE, deleted) }
}

/// Old licences leave the store. The program does not want to hear how far that is.
#[unsafe(no_mangle)]
pub extern "C" fn Drm_StoreMgmt_CleanupStore(
    _: *mut c_void,
    what: u32,
    _: *const c_void,
    _: u32,
    _: *const c_void,
) -> i32 {
    call(Writer::new(ask::CLEAN).word(what)).0
}

/// A question of yes or no, so a failure on the way must not pass for a yes.
#[unsafe(no_mangle)]
pub extern "C" fn Drm_SupportSecureStop() -> i32 {
    simple(ask::HAS_STOPS).max(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn Drm_TurnSecureStop(is_on: u32) -> i32 {
    call(Writer::new(ask::TURN_STOPS).word(is_on)).0
}

/// # Safety
/// `ids` has room for `wire::STOPS` names of 16 bytes, as the program's has.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Drm_GetSecureStopIds(
    _: *mut c_void,
    ids: *mut u8,
    count: *mut u32,
) -> i32 {
    if ids.is_null() || count.is_null() {
        return FAILED;
    }
    let (result, answer) = call(Writer::new(ask::STOP_IDS));
    let Some(made) = Reader(&answer).field().filter(|_| result >= 0) else {
        return if result < 0 { result } else { FAILED };
    };
    let made = &made[..made.len().min(wire::STOPS * wire::STOP_ID)];
    // SAFETY: as above.
    unsafe {
        ids.copy_from_nonoverlapping(made.as_ptr(), made.len());
        count.write((made.len() / wire::STOP_ID) as u32);
    }
    result
}

/// The signed word itself. With too little room the answer is the library's, and `length` says how
/// much it needs.
///
/// # Safety
/// `id` has 16 bytes, and `stop` has `*length` or is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Drm_GetSecureStop(
    _: *mut c_void,
    id: *const u8,
    stop: *mut u8,
    length: *mut u16,
) -> i32 {
    if id.is_null() || length.is_null() {
        return FAILED;
    }
    // SAFETY: as above.
    let (id, room) = unsafe { (bytes(id, wire::STOP_ID), *length) };
    let room = if stop.is_null() { 0 } else { room };
    let (result, answer) = call(Writer::new(ask::STOP).field(id).word(room.into()));
    let mut answer = Reader(&answer);
    let (Some(needed), Some(made)) = (answer.word(), answer.field()) else {
        return if result < 0 { result } else { FAILED };
    };
    if made.len() > room.into() {
        return FAILED;
    }
    // SAFETY: as above.
    unsafe {
        if !made.is_empty() {
            stop.copy_from_nonoverlapping(made.as_ptr(), made.len());
        }
        length.write(needed as u16);
    }
    result
}

/// The service has the signed word, so the library can forget it.
///
/// # Safety
/// `id` has 16 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Drm_CommitSecureStop(_: *mut c_void, id: *const u8) -> i32 {
    // SAFETY: as above.
    unsafe { about(ask::COMMIT_STOP, id) }
}

/// # Safety
/// As above.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Drm_ResetSecureStops(_: *mut c_void, forgotten: *mut u16) -> i32 {
    // SAFETY: as above.
    unsafe { count(ask::RESET_STOPS, forgotten) }
}

/// The library has its version as a text that the program reads by its name. Fetch it once.
pub(super) fn fetch_version() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let (_, answer) = call(Writer::new(ask::VERSION));
        let version = Reader(&answer).field().unwrap_or_default();
        let letters = version.as_chunks::<2>().0.iter();
        let letters: Vec<u16> = letters
            .map(|&two| u16::from_le_bytes(two))
            .chain([0])
            .collect();
        let letters = letters.leak();
        let text = Text {
            letters: letters.as_ptr(),
            length: letters.len() as u32 - 1,
        };
        // SAFETY: the place is longer than a text, and the program reads it only after the start.
        unsafe {
            (&raw mut g_dstrReqTagPlayReadyClientVersionData)
                .cast::<Text>()
                .write(text);
        }
    });
}

/// Letters of 16 bits as letters of 8, up to the end of the text or of the room.
///
/// # Safety
/// `text` ends with a zero or has `room` letters, and `out` has room for as many.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn DRM_UTL_DemoteUNICODEtoASCII(text: *const u16, out: *mut u8, room: i32) {
    if text.is_null() || out.is_null() {
        return;
    }
    for place in 0..room.max(0) as usize {
        // SAFETY: as above.
        unsafe {
            let letter = text.add(place).read();
            out.add(place).write(match letter {
                0..=0x7f => letter as u8,
                _ => b'?',
            });
            if letter == 0 {
                return;
            }
        }
    }
}
