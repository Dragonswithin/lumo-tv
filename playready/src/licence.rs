// SPDX-License-Identifier: GPL-2.0-or-later
//! The licence part of PlayReady for the program: each of its calls, made with the maker's library
//! in this process, see `wire`.
//!
//! The library's own state is here, started by `maker` before the first question. The program has
//! none of it: the memory that it gives the library is not passed on. A film's decrypt context is
//! here too, under the address that the program has for its own, because the library finds it again
//! by the key's name when `serve` opens a picture.
//!
//! **The policy of a licence** reaches the program as the library says it. The callback here keeps
//! each call, with the output levels of a playback one, which are all that the program's own callback
//! reads, and accepts it, as the program's does with every licence. The program's side then has its
//! callback hear the same, and takes its answer. Nothing is left out or made softer here.
//!
//! Netflix's program makes the calls here and in `sessions`, and Amazon's player some of those in
//! `usual`.
mod sessions;
mod usual;

use crate::wire::{self, FAILED, LEVELS, Reader, Writer, ask};
pub use sessions::Sessions;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
pub use usual::Usual;

/// More than the program's memory for a decrypt context and for an answer to a licence, in words of
/// 8 bytes.
const CONTEXT_WORDS: usize = 4096 / 8;
/// Films keep a few at most, for their pictures and their sound.
const CONTEXTS: usize = 32;
/// The one property that the program sets.
const PROPERTY: u32 = 7;
/// The most calls of the policy callback that one call of the library may make, and names in the log.
const RECORDS: usize = 16;
const NAMES: usize = 64;

pub type Policy = unsafe extern "C" fn(*const c_void, u32, *const c_void) -> i32;

/// `DRM_CONST_STRING`.
#[repr(C)]
pub struct Right {
    pub letters: *const u16,
    pub length: u32,
}

/// The maker's functions, by what the program calls them for.
pub struct Calls {
    pub reinitialize: unsafe extern "C" fn(*mut c_void) -> i32,
    pub property: unsafe extern "C" fn(*mut c_void, u32, *const u8, u32) -> i32,
    #[allow(clippy::type_complexity)]
    pub challenge: unsafe extern "C" fn(
        *mut c_void,
        *const *const Right,
        u32,
        *const c_void,
        *const c_void,
        u32,
        *mut u8,
        *mut u32,
        *mut u8,
        *mut u32,
        *mut u8,
        *mut u32,
        *const u8,
        u32,
    ) -> i32,
    #[allow(clippy::type_complexity)]
    pub response: unsafe extern "C" fn(
        *mut c_void,
        *const c_void,
        *const c_void,
        *const c_void,
        *const u8,
        u32,
        *mut u8,
        *mut u8,
    ) -> i32,
    #[allow(clippy::type_complexity)]
    pub bind: unsafe extern "C" fn(
        *mut c_void,
        *const *const Right,
        u32,
        Option<Policy>,
        *const c_void,
        *const u8,
        *mut c_void,
    ) -> i32,
    pub commit: unsafe extern "C" fn(*mut c_void, Option<Policy>, *const c_void) -> i32,
    pub query: unsafe extern "C" fn(*mut *mut c_void, *const u8, u32) -> i32,
    pub unbind: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32,
    pub usual: Usual,
    pub sessions: Sessions,
}

/// What one call of the policy callback said.
struct Heard {
    kind: u32,
    levels: [u8; LEVELS],
}

unsafe extern "C" fn hear(data: *const c_void, kind: u32, heard: *const c_void) -> i32 {
    let mut levels = [0; LEVELS];
    // SAFETY: the library gives the data of this kind, which has so many bytes at least, and
    // `heard` is the list that the call of the library was given.
    unsafe {
        if kind == wire::PLAY_LEVELS && !data.is_null() {
            data.cast::<u8>()
                .copy_to_nonoverlapping(levels.as_mut_ptr(), LEVELS);
        }
        let heard = &mut *heard.cast_mut().cast::<Vec<Heard>>();
        if heard.len() >= RECORDS {
            return FAILED;
        }
        heard.push(Heard { kind, levels });
    }
    0
}

pub struct Licences<'a> {
    calls: &'a Calls,
    /// The library's state.
    state: *mut c_void,
    contexts: BTreeMap<u32, Box<[u64; CONTEXT_WORDS]>>,
    refused: BTreeSet<Vec<u8>>,
    log: &'a dyn Fn(&str),
}

impl<'a> Licences<'a> {
    /// # Safety
    /// The calls are the maker's or keep their contract, and `state` is the started state of the
    /// same library for as long as this lives.
    pub unsafe fn new(calls: &'a Calls, state: *mut c_void, log: &'a dyn Fn(&str)) -> Self {
        Self {
            calls,
            state,
            contexts: BTreeMap::new(),
            refused: BTreeSet::new(),
            log,
        }
    }

    /// The answer to one question.
    pub fn answer(&mut self, question: &[u8]) -> Vec<u8> {
        let mut question = Reader(question);
        let answer = question
            .word()
            .and_then(|call| self.call(call, &mut question));
        answer.unwrap_or_else(|| Writer::new(FAILED as u32).done())
    }

    /// Nothing for a question that does not have this form.
    fn call(&mut self, call: u32, question: &mut Reader) -> Option<Vec<u8>> {
        let number = |result: i32| Writer::new(result as u32);
        // SAFETY, for every call of the library below: see `new`, and each buffer has at least the
        // length that goes with it and lives until the call returns.
        let answer = match call {
            ask::START => number(0),
            ask::END => {
                let slots: Vec<u32> = self.contexts.keys().copied().collect();
                for slot in slots {
                    self.unbind(slot);
                }
                number(0)
            }
            // SAFETY: see above.
            ask::REINITIALIZE => number(unsafe { (self.calls.reinitialize)(self.state) }),
            ask::PROPERTY => {
                let (id, data) = (question.word()?, question.field()?);
                if id != PROPERTY {
                    self.note(b"a property that is not set");
                    return None;
                }
                // SAFETY: see above.
                number(unsafe {
                    (self.calls.property)(self.state, id, data.as_ptr(), data.len() as u32)
                })
            }
            ask::CHALLENGE => return self.challenge(question),
            ask::RESPONSE => {
                let licence = question.field()?;
                let mut stop = [0u8; wire::STOP_ID];
                let mut response = Box::new([0u64; CONTEXT_WORDS]);
                let nothing = std::ptr::null();
                // SAFETY: see above.
                let result = unsafe {
                    (self.calls.response)(
                        self.state,
                        nothing,
                        nothing,
                        nothing,
                        licence.as_ptr(),
                        licence.len() as u32,
                        stop.as_mut_ptr(),
                        response.as_mut_ptr().cast(),
                    )
                };
                let response: Vec<u8> = response.iter().flat_map(|w| w.to_ne_bytes()).collect();
                number(result)
                    .field(&stop)
                    .field(&response[..wire::RESPONSE])
            }
            ask::BIND => return self.bind(question),
            ask::COMMIT => {
                let asks = question.word()? != 0;
                let mut heard: Vec<Heard> = Vec::new();
                let pv = (&raw mut heard).cast_const().cast();
                // SAFETY: see above. The list lives until the call returns.
                let result =
                    unsafe { (self.calls.commit)(self.state, asks.then_some(hear as Policy), pv) };
                told(number(result), &heard)
            }
            ask::QUERY => {
                let name = question.field()?;
                let mut context = std::ptr::null_mut();
                // SAFETY: see above.
                let result =
                    unsafe { (self.calls.query)(&mut context, name.as_ptr(), name.len() as u32) };
                number(result).word((!context.is_null()).into())
            }
            ask::UNBIND => {
                let slot = question.word()?;
                number(self.unbind(slot))
            }
            ask::REFUSED => {
                let name = question.field()?;
                self.note(name);
                number(FAILED)
            }
            ask::LIMIT..=ask::VERSION => return self.session(call, question),
            _ => return self.usual(call, question),
        };
        Some(answer.done())
    }

    fn challenge(&mut self, question: &mut Reader) -> Option<Vec<u8>> {
        let rights = Rights::read(question)?;
        let key = question.field()?;
        let (short, room) = (question.word()?, question.word()? as usize);
        if !(key.is_empty() || key.len() == wire::KEY_ID) || room > wire::LONGEST / 2 {
            return None;
        }
        let mut challenge = vec![0u8; room];
        let mut length = room as u32;
        let buffer = if room == 0 {
            std::ptr::null_mut()
        } else {
            challenge.as_mut_ptr()
        };
        let key = (!key.is_empty()).then_some(key.as_ptr());
        let (nothing, none) = (std::ptr::null(), std::ptr::null_mut::<u8>());
        let no_length = std::ptr::null_mut::<u32>();
        // SAFETY: see `call`. The rights live in `rights`.
        let result = unsafe {
            (self.calls.challenge)(
                self.state,
                rights.pointers.as_ptr(),
                rights.pointers.len() as u32,
                nothing,
                nothing,
                0,
                none,
                no_length,
                none,
                no_length,
                buffer,
                &mut length,
                key.unwrap_or(std::ptr::null()),
                short,
            )
        };
        challenge.truncate(if result < 0 { 0 } else { length as usize });
        let answer = Writer::new(result as u32).word(length).field(&challenge);
        Some(answer.done())
    }

    fn bind(&mut self, question: &mut Reader) -> Option<Vec<u8>> {
        let slot = question.word()?;
        let rights = Rights::read(question)?;
        let key = question.field()?;
        let asks = question.word()? != 0;
        if key.len() != wire::KEY_ID {
            return None;
        }
        let context = self.context(slot)?;
        let mut heard: Vec<Heard> = Vec::new();
        let pv = (&raw mut heard).cast_const().cast();
        // SAFETY: see `call`. The context stays until it is unbound.
        let result = unsafe {
            (self.calls.bind)(
                self.state,
                rights.pointers.as_ptr(),
                rights.pointers.len() as u32,
                asks.then_some(hear as Policy),
                pv,
                key.as_ptr(),
                context,
            )
        };
        if result < 0 {
            self.contexts.remove(&slot);
        }
        Some(told(Writer::new(result as u32), &heard).done())
    }

    /// The memory of a film's decrypt context, empty. Nothing if there are too many.
    fn context(&mut self, slot: u32) -> Option<*mut c_void> {
        if slot == 0 {
            return None;
        }
        if !self.contexts.contains_key(&slot) && self.contexts.len() >= CONTEXTS {
            self.note(b"too many films at once");
            return None;
        }
        let context = self
            .contexts
            .entry(slot)
            .or_insert_with(|| Box::new([0; CONTEXT_WORDS]));
        // As the program clears its own before each.
        context.fill(0);
        Some(context.as_mut_ptr().cast())
    }

    fn unbind(&mut self, slot: u32) -> i32 {
        let Some(mut context) = self.contexts.remove(&slot) else {
            return 0;
        };
        // SAFETY: see `call`. The context is the one that was bound.
        unsafe { (self.calls.unbind)(self.state, context.as_mut_ptr().cast()) }
    }

    /// Each name once.
    fn note(&mut self, name: &[u8]) {
        if self.refused.len() < NAMES && self.refused.insert(name.to_vec()) {
            let name = String::from_utf8_lossy(&name[..name.len().min(60)]);
            (self.log)(&format!("refused: {}", name.escape_default()));
        }
    }
}

fn told(mut answer: Writer, heard: &[Heard]) -> Writer {
    answer = answer.word(heard.len() as u32);
    for call in heard {
        answer = answer.word(call.kind).field(&call.levels);
    }
    answer
}

/// The rights that a licence is asked or bound for, in the library's form.
struct Rights {
    pointers: Vec<*const Right>,
    /// What the pointers lead to.
    _texts: Vec<(Right, Vec<u16>)>,
}

impl Rights {
    fn read(question: &mut Reader) -> Option<Self> {
        let count = question.word()?;
        if count > 4 {
            return None;
        }
        let mut texts = Vec::new();
        for _ in 0..count {
            let bytes = question.field()?;
            if bytes.len() > 64 || !bytes.len().is_multiple_of(2) {
                return None;
            }
            let letters: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&two| u16::from_le_bytes(two))
                .chain([0])
                .collect();
            let length = letters.len() as u32 - 1;
            let at = letters.as_ptr();
            texts.push((
                Right {
                    letters: at,
                    length,
                },
                letters,
            ));
        }
        let pointers = texts.iter().map(|text| &raw const text.0).collect();
        Some(Self {
            pointers,
            _texts: texts,
        })
    }
}
