// SPDX-License-Identifier: GPL-2.0-or-later
//! What stands in for the maker's `libplayready2tee.so` in the TV's Netflix program: the program's
//! PlayReady calls go from here to `lumo-playready`, which has the library, see `../src/wire.rs`. The
//! program has neither the library nor this TV's credentials.
//!
//! - The licence calls are passed on and answer with the library's own number. The policy callback
//!   of the program hears each call that the library made to Lumo's, after the call returns, and if
//!   it refuses, its number is the call's.
//! - `Drm_Reader_DecryptOpaque` opens nothing here and answers that it worked: Base has the pictures
//!   opened, through `lumo-playready`, and no address of the program is used for that.
//! - Every other call answers that it failed, and `lumo-playready` notes its name once, so that the
//!   TV's log shows what the program misses. `Drm_Reader_Decrypt`, which would hand back what it
//!   opened, is among them and stays so.
//!
//! `old_libc`, the Cast receiver's, gives Rust what the TV's glibc lacks.
#![allow(non_snake_case, non_upper_case_globals)]
#[path = "../../src/wire.rs"]
pub mod wire;

#[cfg(target_arch = "arm")]
#[path = "../../../cast/src/old_libc.rs"]
mod old_libc;

use std::ffi::{c_char, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use wire::{FAILED, LEVELS, PROGRAM_FILE, Reader, Writer, ask};

/// The connection to `lumo-playready`. Tests put theirs here.
pub static FILE: AtomicI32 = AtomicI32::new(PROGRAM_FILE);
/// One question and its answer at a time.
static TURN: Mutex<()> = Mutex::new(());
/// What the program gets as a decrypt context when there is one. Nothing reads or writes it.
static CONTEXT: [u64; 4] = [0; 4];

/// `DRM_CONST_STRING`.
#[repr(C)]
pub struct Text {
    letters: *const u16,
    length: u32,
}

type Policy = unsafe extern "C" fn(*const c_void, u32, *const c_void) -> i32;

/// Where the program says that its store is, and what it calls itself. It may write both, and nothing
/// reads them.
#[unsafe(no_mangle)]
pub static mut g_dstrDrmPath: [usize; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static mut g_dstrReqTagPlayReadyClientVersionData: [usize; 4] = [0; 4];

/// The library's number and the rest of the answer.
fn call(question: Writer) -> (i32, Vec<u8>) {
    let question = question.done();
    let failed = (FAILED, Vec::new());
    if question.len() > wire::LONGEST {
        return failed;
    }
    let _turn = TURN.lock().unwrap_or_else(|it| it.into_inner());
    let file = FILE.load(Relaxed);
    // Not for a program that this one starts.
    // SAFETY: only the mark of one number changes.
    unsafe { libc::fcntl(file, libc::F_SETFD, libc::FD_CLOEXEC) };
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
    let number = Reader(&answer).word();
    match number {
        Some(number) => (number as i32, answer.split_off(4)),
        None => failed,
    }
}

fn simple(call_of: u32) -> i32 {
    call(Writer::new(call_of)).0
}

/// # Safety
/// `at` has `length` bytes, or `length` is 0.
unsafe fn bytes<'a>(at: *const u8, length: usize) -> &'a [u8] {
    match at.is_null() || length == 0 || length > wire::LONGEST {
        true => &[],
        // SAFETY: as above.
        false => unsafe { std::slice::from_raw_parts(at, length) },
    }
}

/// Add the rights that a licence is for. Nothing for more than the other side takes.
///
/// # Safety
/// `rights` has `count` pointers to texts, as the library would read them.
unsafe fn with_rights(
    mut question: Writer,
    rights: *const *const Text,
    count: u32,
) -> Option<Writer> {
    if count > 4 || (count != 0 && rights.is_null()) {
        return None;
    }
    question = question.word(count);
    for place in 0..count as usize {
        // SAFETY: as above.
        let text = unsafe { (*rights.add(place)).as_ref()? };
        if text.length > 32 {
            return None;
        }
        // SAFETY: as above.
        let letters = unsafe { bytes(text.letters.cast(), 2 * text.length as usize) };
        question = question.field(letters);
    }
    Some(question)
}

/// Have the program's callback hear what the library told ours. Its first refusal is the answer.
///
/// # Safety
/// `policy` is the program's callback, and `heard` belongs to it.
unsafe fn replay(answer: &mut Reader, policy: Option<Policy>, heard: *const c_void) -> Option<i32> {
    let count = answer.word()?;
    for _ in 0..count {
        let (kind, levels) = (answer.word()?, answer.field()?);
        let Some(policy) = policy else { continue };
        // Zeros behind the levels, and aligned as the library's data.
        let mut data = [0u32; 32];
        // SAFETY: the data is longer than the levels.
        let result = unsafe {
            let length = levels.len().min(LEVELS);
            levels
                .as_ptr()
                .copy_to_nonoverlapping(data.as_mut_ptr().cast(), length);
            policy(data.as_ptr().cast(), kind, heard)
        };
        if result < 0 {
            return Some(result);
        }
    }
    None
}

#[unsafe(no_mangle)]
pub extern "C" fn Drm_Platform_Initialize(_: *const c_void) -> i32 {
    simple(ask::START)
}

/// The library's state, its room and its store are in `lumo-playready`. The program's stay unused.
#[unsafe(no_mangle)]
pub extern "C" fn Drm_Initialize(_: *mut c_void) -> i32 {
    simple(ask::START)
}

#[unsafe(no_mangle)]
pub extern "C" fn Drm_Revocation_SetBuffer(_: *mut c_void) -> i32 {
    simple(ask::START)
}

#[unsafe(no_mangle)]
pub extern "C" fn Drm_Uninitialize(_: *mut c_void) {
    simple(ask::END);
}

#[unsafe(no_mangle)]
pub extern "C" fn Drm_Platform_Uninitialize() -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn Drm_Reinitialize(_: *mut c_void) -> i32 {
    simple(ask::REINITIALIZE)
}

/// # Safety
/// `data` has `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Drm_Content_SetProperty(
    _: *mut c_void,
    id: u32,
    data: *const u8,
    length: u32,
) -> i32 {
    // SAFETY: as above.
    let data = unsafe { bytes(data, length as usize) };
    if data.len() != length as usize {
        return FAILED;
    }
    call(Writer::new(ask::PROPERTY).word(id).field(data)).0
}

/// The arguments between the rights and the challenge are custom data and addresses, which the
/// program leaves empty.
///
/// # Safety
/// As the library's: `challenge` has `*size` bytes or is null, and `key` 16 or is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Drm_LicenseAcq_GenerateChallenge_Netflix(
    _: *mut c_void,
    rights: *const *const Text,
    count: u32,
    _: *const c_void,
    _: *const c_void,
    _: u32,
    _: *mut u8,
    _: *mut u32,
    _: *mut u8,
    _: *mut u32,
    challenge: *mut u8,
    size: *mut u32,
    key: *const u8,
    short: u32,
) -> i32 {
    if size.is_null() {
        return FAILED;
    }
    // SAFETY: as above.
    let question = unsafe { with_rights(Writer::new(ask::CHALLENGE), rights, count) };
    let Some(question) = question else {
        return FAILED;
    };
    // SAFETY: as above.
    let (key, room) = unsafe {
        let key = bytes(key, if key.is_null() { 0 } else { wire::KEY_ID });
        let room = if challenge.is_null() { 0 } else { *size };
        (key, room.min(wire::LONGEST as u32 / 2))
    };
    let (result, answer) = call(question.field(key).word(short).word(room));
    let mut answer = Reader(&answer);
    let (Some(length), Some(made)) = (answer.word(), answer.field()) else {
        return if result < 0 { result } else { FAILED };
    };
    // SAFETY: as above.
    unsafe {
        *size = length;
        if result >= 0 && made.len() <= room as usize {
            made.as_ptr().copy_to_nonoverlapping(challenge, made.len());
        }
    }
    result
}

/// # Safety
/// As the library's: the licence has `length` bytes, `stop` 16 and `response` 924, or are null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Drm_LicenseAcq_ProcessResponse_Netflix(
    _: *mut c_void,
    _: *const c_void,
    _: *const c_void,
    _: *const c_void,
    licence: *const u8,
    length: u32,
    stop: *mut u8,
    response: *mut u8,
) -> i32 {
    // SAFETY: as above.
    let licence = unsafe { bytes(licence, length as usize) };
    if licence.is_empty() {
        return FAILED;
    }
    let (result, answer) = call(Writer::new(ask::RESPONSE).field(licence));
    let mut answer = Reader(&answer);
    for (place, room) in [(stop, wire::STOP_ID), (response, wire::RESPONSE)] {
        if let Some(made) = answer.field()
            && !place.is_null()
        {
            // SAFETY: as above.
            unsafe {
                made.as_ptr()
                    .copy_to_nonoverlapping(place, made.len().min(room));
            }
        }
    }
    result
}

/// # Safety
/// As the library's: `key` has 16 bytes, and `context` is the program's memory for this film.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Drm_Reader_Bind_Netflix(
    _: *mut c_void,
    rights: *const *const Text,
    count: u32,
    policy: Option<Policy>,
    heard: *const c_void,
    key: *const u8,
    context: *mut c_void,
) -> i32 {
    let slot = context as usize as u32;
    // SAFETY: as above.
    let question = unsafe { with_rights(Writer::new(ask::BIND).word(slot), rights, count) };
    let Some(question) = question else {
        return FAILED;
    };
    if key.is_null() || context.is_null() {
        return FAILED;
    }
    // SAFETY: as above.
    let key = unsafe { bytes(key, wire::KEY_ID) };
    let (result, answer) = call(question.field(key).word(policy.is_some().into()));
    // SAFETY: the callback is the program's.
    if let Some(refused) = unsafe { replay(&mut Reader(&answer), policy, heard) } {
        call(Writer::new(ask::UNBIND).word(slot));
        return refused;
    }
    result
}

/// # Safety
/// As the library's.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Drm_Reader_Commit(
    _: *mut c_void,
    policy: Option<Policy>,
    heard: *const c_void,
) -> i32 {
    let (result, answer) = call(Writer::new(ask::COMMIT).word(policy.is_some().into()));
    // SAFETY: the callback is the program's.
    unsafe { replay(&mut Reader(&answer), policy, heard) }.unwrap_or(result)
}

/// # Safety
/// `name` has `length` bytes, and `context` is a place for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Drm_Reader_QueryDecryptContext(
    context: *mut *const c_void,
    name: *const u8,
    length: u32,
) -> i32 {
    if context.is_null() {
        return FAILED;
    }
    // SAFETY: as above.
    let name = unsafe { bytes(name, length as usize) };
    let (result, answer) = call(Writer::new(ask::QUERY).field(name));
    let is_there = result >= 0 && Reader(&answer).word() == Some(1);
    // SAFETY: as above.
    unsafe {
        context.write(match is_there {
            true => CONTEXT.as_ptr().cast(),
            false => std::ptr::null(),
        });
    }
    result
}

/// See the header: nothing is opened on the program's word.
#[unsafe(no_mangle)]
pub extern "C" fn Drm_Reader_DecryptOpaque() -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn Drm_Reader_Unbind(_: *mut c_void, context: *mut c_void) -> i32 {
    call(Writer::new(ask::UNBIND).word(context as usize as u32)).0
}

// The program hands the library its own ways to certificates, a serial number and a cipher.
// `lumo-playready` has its own way to the certificates and gives no serial number, so these are
// taken and not used.
#[unsafe(no_mangle)]
pub extern "C" fn Oem_RegisterGetSetCredentialFunc(_: *const c_char) {}
#[unsafe(no_mangle)]
pub extern "C" fn Oem_RegisterGetUniqueSerialNumberFunc(_: *const c_char) {}
#[unsafe(no_mangle)]
pub extern "C" fn Oem_RegisterAES128ECBEncryptFunc(_: *const c_char) {}

/// A question of yes or no: there are no secure stops.
#[unsafe(no_mangle)]
pub extern "C" fn Drm_SupportSecureStop() -> i32 {
    note("Drm_SupportSecureStop");
    0
}

fn note(name: &str) -> i32 {
    call(Writer::new(ask::REFUSED).field(name.as_bytes()));
    FAILED
}

macro_rules! refused {
    ($($name:ident)*) => {
        $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $name() -> i32 {
                note(stringify!($name))
            }
        )*
    };
}

refused! {
    DRM_HDR_GetHeaderVersion DRM_UTL_DemoteUNICODEtoASCII DRM_UTL_GetZuluTimeFromStringAsUI64
    Drm_CommitSecureStop Drm_DeleteKeyStore Drm_DeleteSecureStore Drm_GetKeyStoreHash
    Drm_GetSecureStop Drm_GetSecureStopIds Drm_GetSecureStoreHash
    Drm_LicenseAcq_CancelChallenge_Netflix Drm_LicenseAcq_GenerateChallenge
    Drm_LicenseAcq_GetLdlSessionsLimit_Netflix Drm_LicenseAcq_ProcessResponse Drm_Reader_Bind
    Drm_Reader_Decrypt Drm_Reader_InitDecrypt Drm_ResetSecureStops Drm_SecureClock_GetValue
    Drm_StoreMgmt_CleanupStore Drm_StoreMgmt_DeleteLicenses Drm_TurnSecureStop
}

#[cfg(test)]
mod tests;
