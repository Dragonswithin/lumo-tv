// SPDX-License-Identifier: GPL-2.0-or-later
//! What Netflix's program asks the PlayReady library besides the licence of a film: how many short
//! licences can be open at once, to give one up, to clean the store, and the secure stops.
//!
//! **A secure stop** is the library's signed word for the service that a film has ended and its key is
//! gone. Its sealed part makes it, and the program sends it and says when the service has it. Nothing
//! of that is decided or kept here. The library writes its state of them beside its store, in the
//! folder that `streaming/src/prkept.rs` keeps for it. The signed word has the certificate of this TV's
//! library in it, as a request for a licence does, so it is never written into a log.
//!
//! `playready/program/src/sessions.rs` asks these questions.
use super::{Licences, Reader, Writer};
use crate::wire::{self, ask};
use std::ffi::c_void;
use std::ptr::null;

/// The maker's functions, by what the program calls them for.
pub struct Sessions {
    pub limit: unsafe extern "C" fn(*mut c_void, *mut u32) -> i32,
    pub cancel: unsafe extern "C" fn(*mut c_void, *const u8) -> i32,
    pub delete: unsafe extern "C" fn(*mut c_void, *const c_void, *mut u32) -> i32,
    pub clean: unsafe extern "C" fn(*mut c_void, u32, *const c_void, u32, *const c_void) -> i32,
    /// Not zero if the library has secure stops.
    pub has_stops: unsafe extern "C" fn() -> i32,
    pub turn_stops: unsafe extern "C" fn(u32) -> i32,
    pub stop_ids: unsafe extern "C" fn(*mut c_void, *mut u8, *mut u32) -> i32,
    pub stop: unsafe extern "C" fn(*mut c_void, *const u8, *mut u8, *mut u16) -> i32,
    pub commit_stop: unsafe extern "C" fn(*mut c_void, *const u8) -> i32,
    pub reset_stops: unsafe extern "C" fn(*mut c_void, *mut u16) -> i32,
    /// The library's version, in letters of 16 bits.
    pub version: &'static [u16],
}

impl Licences<'_> {
    /// The answer to one of these calls. Nothing for a question that does not have its form.
    pub(super) fn session(&mut self, call: u32, question: &mut Reader) -> Option<Vec<u8>> {
        let calls = &self.calls.sessions;
        let state = self.state;
        let id = |question: &mut Reader| <[u8; wire::KEY_ID]>::try_from(question.field()?).ok();
        // SAFETY, for every call below: see `Licences::new`, and each buffer has the length that goes
        // with it and lives until the call returns.
        let answer = match call {
            ask::LIMIT => {
                let mut limit = 0;
                let result = unsafe { (calls.limit)(state, &mut limit) };
                Writer::new(result as u32).word(limit)
            }
            ask::CANCEL => {
                let key = id(question)?;
                Writer::new(unsafe { (calls.cancel)(state, key.as_ptr()) } as u32)
            }
            ask::DELETE => {
                let mut count = 0;
                // Those of the film that the program has named last.
                let result = unsafe { (calls.delete)(state, null(), &mut count) };
                Writer::new(result as u32).word(count)
            }
            ask::CLEAN => {
                let what = question.word()?;
                let result = unsafe { (calls.clean)(state, what, null(), 0, null()) };
                Writer::new(result as u32)
            }
            ask::HAS_STOPS => Writer::new(unsafe { (calls.has_stops)() } as u32),
            ask::TURN_STOPS => {
                let is_on = question.word()?;
                Writer::new(unsafe { (calls.turn_stops)(is_on) } as u32)
            }
            ask::STOP_IDS => {
                // Far more than the program itself has room for.
                let mut ids = [0u8; 256 * wire::STOP_ID];
                let mut count = 0;
                let result = unsafe { (calls.stop_ids)(state, ids.as_mut_ptr(), &mut count) };
                let count = if result < 0 { 0 } else { count as usize };
                let most = ids.len().min(count.min(wire::STOPS) * wire::STOP_ID);
                Writer::new(result as u32).field(&ids[..most])
            }
            ask::STOP => {
                let (id, room) = (id(question)?, question.word()?);
                let mut length = u16::try_from(room).ok()?;
                // The library wants a place even if it only says how much it needs.
                let mut stop = vec![0u8; usize::from(length).max(1)];
                let result =
                    unsafe { (calls.stop)(state, id.as_ptr(), stop.as_mut_ptr(), &mut length) };
                stop.truncate(if result < 0 { 0 } else { length.into() });
                Writer::new(result as u32).word(length.into()).field(&stop)
            }
            ask::COMMIT_STOP => {
                let id = id(question)?;
                Writer::new(unsafe { (calls.commit_stop)(state, id.as_ptr()) } as u32)
            }
            ask::RESET_STOPS => {
                let mut count = 0;
                let result = unsafe { (calls.reset_stops)(state, &mut count) };
                Writer::new(result as u32).word(count.into())
            }
            ask::VERSION => {
                let letters = calls.version.iter().flat_map(|one| one.to_le_bytes());
                Writer::new(0).field(&letters.collect::<Vec<u8>>())
            }
            _ => return None,
        };
        Some(answer.done())
    }
}
