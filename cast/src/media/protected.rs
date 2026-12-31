// SPDX-License-Identifier: GPL-2.0-or-later
//! What the receiver says about the encryption of a packet, and which films this library takes.
//!
//! The receiver's Widevine part talks to the sealed part of the chip and leaves the pictures to this
//! library: each comes encrypted, with the name of its key, the start of its cipher and its parts,
//! see chromecast/public/media/cast_decrypt_config.h and decrypt_context.h. They go on to the base
//! as they are, each with its `Seal`. Nothing here asks the receiver to open one, although its
//! `Decrypt` could be called.
//!
//! Only the scheme `cenc` passes, with keys of Widevine, for H.264 and HEVC. The chip needs changes
//! inside the packets of VP9 and VP8, and a second queue for the second layer of Dolby Vision. The
//! sound comes another way, see `decryptor`.
//!
//! Amazon's player (`amazon/src/cast.rs`, with `amazon` set) has PlayReady instead. It describes every
//! film as clear, so each one counts as protected if the process for that is there.
use super::Bytes;
use super::video::Config;
use crate::cxx::{Text, This};
use crate::licence;
use lumo_line::cast::seal::{NAME, Part, Seal};

/// The cipher starts with one block, whatever the film has stored of it.
const START: usize = 16;
/// The receiver's numbers for a film in the clear and for `cenc`, see `EncryptionScheme`.
const CLEAR: i32 = 0;
const AES_CTR: i32 = 1;
/// The number of Widevine, or of PlayReady for Amazon's player, see
/// chromecast/public/media/cast_key_system.h.
const SYSTEM: i32 = if cfg!(amazon) { 2 } else { 3 };
/// Its codes H.264 and HEVC. Dolby Vision has one of its own.
const TAKEN: [i32; 2] = [1, 8];

/// `CastDecryptConfig`.
#[repr(C)]
pub(super) struct Terms {
    pub end: unsafe extern "C" fn(This) -> This,
    pub free: unsafe extern "C" fn(This),
    pub key: unsafe extern "C" fn(This) -> *const Text,
    pub start: unsafe extern "C" fn(This) -> *const Text,
    /// So many encrypted blocks, and so many in the clear behind them, over and over. Chrome 72
    /// has this with the description of the film instead.
    #[cfg(not(chrome_72))]
    pub pattern: unsafe extern "C" fn(This) -> *const [u32; 2],
    pub parts: unsafe extern "C" fn(This) -> *const Bytes,
}

/// The beginning of `DecryptContext`.
#[repr(C)]
pub(super) struct Context {
    pub end: unsafe extern "C" fn(This) -> This,
    pub free: unsafe extern "C" fn(This),
    pub system: unsafe extern "C" fn(This) -> i32,
}

/// Whether the chip can open what is encrypted in this scheme.
pub(super) fn licensed(scheme: i32) -> bool {
    scheme == AES_CTR && licence::is_ready()
}

/// Whether the pictures of a film are encrypted, or nothing if nobody here can play it.
pub(super) fn is_protected(config: &Config) -> Option<bool> {
    match config.encryption {
        CLEAR if cfg!(amazon) => Some(TAKEN.contains(&config.codec) && licence::is_ready()),
        CLEAR => Some(false),
        scheme if TAKEN.contains(&config.codec) && licensed(scheme) => Some(true),
        _ => None,
    }
}

/// The seal of a packet of this length, or why the chip could not open it. The reason goes to the
/// messages, so it has numbers and never anything of a key or of a packet.
///
/// # Safety
/// Both are live objects of the receiver, or null.
pub(super) unsafe fn seal(terms: This, context: This, length: usize) -> Result<Seal, String> {
    if terms.is_null() || context.is_null() {
        let what = if terms.is_null() { "terms" } else { "context" };
        return Err(format!("it has no {what}"));
    }
    // SAFETY: every answer is a reference into the live configuration. The copies are made before
    // anything else can happen to it.
    unsafe {
        let calls = &**context.cast::<*const Context>();
        let system = (calls.system)(context);
        if system != SYSTEM {
            return Err(format!("its key system is number {system}"));
        }
        let calls = &**terms.cast::<*const Terms>();
        // A pattern is another scheme.
        #[cfg(not(chrome_72))]
        if *(calls.pattern)(terms) != [0, 0] {
            return Err("it is encrypted in a pattern".into());
        }
        let name = (*(calls.key)(terms)).read(NAME);
        let name = name.ok_or("the name of its key is too long")?;
        let start = (*(calls.start)(terms)).read(START);
        let start = start.ok_or("the start of its cipher is too long")?;
        let bytes = (*(calls.parts)(terms)).read().ok_or("no list of parts")?;
        let (words, []) = bytes.as_chunks::<4>() else {
            return Err(format!("a list of parts of {} bytes", bytes.len()));
        };
        let (pairs, []) = words.as_chunks::<2>() else {
            return Err(format!("a list of parts of {} bytes", bytes.len()));
        };
        let parts: Vec<Part> = pairs
            .iter()
            .map(|&[clear, sealed]| Part {
                clear: u32::from_ne_bytes(clear),
                sealed: u32::from_ne_bytes(sealed),
            })
            .collect();
        let count = parts.len();
        let all: u64 = parts
            .iter()
            .map(|part| u64::from(part.clear) + u64::from(part.sealed))
            .sum();
        let (of_name, of_start) = (name.len(), start.len());
        Seal::new(name, start, parts, length).ok_or_else(|| {
            format!(
                "{length} bytes in {count} parts of {all}, a name of {of_name} and a start of {of_start}"
            )
        })
    }
}
