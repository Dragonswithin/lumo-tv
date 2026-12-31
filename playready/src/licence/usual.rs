// SPDX-License-Identifier: GPL-2.0-or-later
//! The library's usual licence calls, which Amazon's player makes, see `amazon/src/playready.rs`.
//!
//! Netflix's program has calls of its own for the same steps, see `super`. There each call names its
//! key. Here the library takes the key from the header that `ask::PROPERTY` gave it last, and `key`
//! asks it for that key's name, because the player names it with each packet.
//!
//! The policy of a licence is accepted, as the player's own library does with each one, see `accept`.
//! Nothing of it is kept: what a licence restricts is enforced by the maker's library and the chip.
use super::{CONTEXT_WORDS, Licences, Policy, Right, Rights};
use crate::wire::{self, Reader, Writer, ask};
use std::ffi::c_void;
use std::ptr::{null, null_mut};

/// The library's number for the name of the key in a header, and more than its length: 16 bytes in
/// letters for messages, two bytes each. 1 is the header's version, a number of 4 bytes.
const HEADER_KEY: u32 = 0;
const NAME_ROOM: usize = 1024;
/// The licence needs no signature of the service around it. The player's library says so, too.
const NO_SIGNATURE: u32 = 1;
/// The domain that a licence is asked for: none. Two names of 16 bytes and a revision, all zero, as
/// the player's library passes them.
static NO_DOMAIN: [u32; 9] = [0; 9];

/// The policy callback of a bind. The player's library answers 0 to every call, however many a
/// licence brings.
unsafe extern "C" fn accept(_: *const c_void, _: u32, _: *const c_void) -> i32 {
    0
}

/// The maker's functions, by what the player calls them for.
pub struct Usual {
    pub key: unsafe extern "C" fn(*mut c_void, u32, *mut u8, *mut u32) -> i32,
    #[allow(clippy::type_complexity)]
    pub challenge: unsafe extern "C" fn(
        *mut c_void,
        *const *const Right,
        u32,
        *const c_void,
        *const u16,
        u32,
        *mut u8,
        *mut u32,
        *mut u16,
        *mut u32,
        *mut u8,
        *mut u32,
    ) -> i32,
    pub response: unsafe extern "C" fn(
        *mut c_void,
        u32,
        *const c_void,
        *const c_void,
        *const u8,
        u32,
        *mut u8,
    ) -> i32,
    pub bind: unsafe extern "C" fn(
        *mut c_void,
        *const *const Right,
        u32,
        Option<Policy>,
        *const c_void,
        *mut c_void,
    ) -> i32,
}

impl Licences<'_> {
    /// The answer to one of these calls. Nothing for a question that does not have its form.
    pub(super) fn usual(&mut self, call: u32, question: &mut Reader) -> Option<Vec<u8>> {
        let calls = &self.calls.usual;
        // For every call below: see `Licences::new`, and each buffer has the length that goes with it
        // and lives until the call returns.
        match call {
            ask::HEADER_KEY => {
                let mut name = [0u8; NAME_ROOM];
                let mut length = NAME_ROOM as u32;
                // SAFETY: see above.
                let result =
                    unsafe { (calls.key)(self.state, HEADER_KEY, name.as_mut_ptr(), &mut length) };
                let length = if result < 0 { 0 } else { length as usize };
                let name = name.get(..length).unwrap_or_default();
                Some(Writer::new(result as u32).field(name).done())
            }
            ask::USUAL_CHALLENGE => {
                let rights = Rights::read(question)?;
                let [mut to, mut made] = [question.word()?, question.word()?]
                    .map(|room| vec![0u8; (room as usize).min(wire::LONGEST / 4)]);
                let (mut to_length, mut length) = (to.len() as u32, made.len() as u32);
                // Without room the player asks for the lengths only, and has no buffer.
                let buffer = |room: &mut Vec<u8>| match room.is_empty() {
                    true => null_mut(),
                    false => room.as_mut_ptr(),
                };
                // SAFETY: see above. The rights live in `rights`.
                let result = unsafe {
                    (calls.challenge)(
                        self.state,
                        rights.pointers.as_ptr(),
                        rights.pointers.len() as u32,
                        NO_DOMAIN.as_ptr().cast(),
                        null(),
                        0,
                        buffer(&mut to),
                        &mut to_length,
                        null_mut(),
                        null_mut(),
                        buffer(&mut made),
                        &mut length,
                    )
                };
                let is_made = result >= 0;
                to.truncate(if is_made { to_length as usize } else { 0 });
                made.truncate(if is_made { length as usize } else { 0 });
                let answer = Writer::new(result as u32).word(to_length).word(length);
                Some(answer.field(&to).field(&made).done())
            }
            ask::USUAL_RESPONSE => {
                let licence = question.field()?;
                let mut said = Box::new([0u64; CONTEXT_WORDS]);
                // SAFETY: see above.
                let result = unsafe {
                    (calls.response)(
                        self.state,
                        NO_SIGNATURE,
                        null(),
                        null(),
                        licence.as_ptr(),
                        licence.len() as u32,
                        said.as_mut_ptr().cast(),
                    )
                };
                Some(Writer::new(result as u32).done())
            }
            ask::USUAL_BIND => {
                let slot = question.word()?;
                let rights = Rights::read(question)?;
                let context = self.context(slot)?;
                // SAFETY: see above. The context stays until it is unbound.
                let result = unsafe {
                    (self.calls.usual.bind)(
                        self.state,
                        rights.pointers.as_ptr(),
                        rights.pointers.len() as u32,
                        Some(accept),
                        null(),
                        context,
                    )
                };
                if result < 0 {
                    self.contexts.remove(&slot);
                }
                Some(Writer::new(result as u32).done())
            }
            _ => None,
        }
    }
}
