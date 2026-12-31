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
/// Its number for Widevine, see chromecast/public/media/cast_key_system.h.
const WIDEVINE: i32 = 3;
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
        CLEAR => Some(false),
        scheme if TAKEN.contains(&config.codec) && licensed(scheme) => Some(true),
        _ => None,
    }
}

/// The seal of a packet of this length, or nothing if the chip could not open it.
///
/// # Safety
/// Both are live objects of the receiver, or null.
pub(super) unsafe fn seal(terms: This, context: This, length: usize) -> Option<Seal> {
    if terms.is_null() || context.is_null() {
        return None;
    }
    // SAFETY: every answer is a reference into the live configuration. The copies are made before
    // anything else can happen to it.
    unsafe {
        let calls = &**context.cast::<*const Context>();
        if (calls.system)(context) != WIDEVINE {
            return None;
        }
        let calls = &**terms.cast::<*const Terms>();
        // A pattern is another scheme.
        #[cfg(not(chrome_72))]
        if *(calls.pattern)(terms) != [0, 0] {
            return None;
        }
        let name = (*(calls.key)(terms)).read(NAME)?;
        let start = (*(calls.start)(terms)).read(START)?;
        let (words, []) = (*(calls.parts)(terms)).read()?.as_chunks::<4>() else {
            return None;
        };
        let (pairs, []) = words.as_chunks::<2>() else {
            return None;
        };
        let parts = pairs.iter().map(|&[clear, sealed]| Part {
            clear: u32::from_ne_bytes(clear),
            sealed: u32::from_ne_bytes(sealed),
        });
        Seal::new(name, start, parts.collect(), length)
    }
}
