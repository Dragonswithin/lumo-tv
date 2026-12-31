// SPDX-License-Identifier: GPL-2.0-or-later
//! What goes between the program that shows the films and `lumo-playready`, for the PlayReady calls
//! that the program makes itself: one message each way for every call, on a connection that keeps
//! messages apart. A question is a word for the call and its fields, an answer the library's number
//! and its fields. Words are 32 bits, little endian, and a field of any length has its length first.
//!
//! `lumo-playready-program` (`playready/program`) asks, or Amazon's player through
//! `amazon/src/playready.rs`, and `licence` answers. No key and no private credential goes over this.
//! A challenge, a licence and a secure stop are what the program sends to its service and gets from
//! it, the licence with its keys closed. A challenge and a secure stop have the public certificate of
//! this TV's library in them, so neither goes into a log.

/// The number of the connection in the program. `lumo-streaming` puts it there.
pub const PROGRAM_FILE: i32 = 10;
/// The longest message either way.
pub const LONGEST: usize = 128 << 10;
/// The library's number for a failure without a reason.
pub const FAILED: i32 = 0x8000_4005_u32 as i32;
/// The sizes of the program's own memory.
pub const RESPONSE: usize = 924;
pub const STOP_ID: usize = 16;
pub const KEY_ID: usize = 16;
/// The program has room for the names of so many secure stops.
pub const STOPS: usize = 8;
/// The part of the output levels that the program's callback reads, from the start.
pub const LEVELS: usize = 14;
/// The kind of call of the policy callback that has the output levels.
pub const PLAY_LEVELS: u32 = 1;

/// The calls, the first word of a question.
pub mod ask {
    pub const START: u32 = 1;
    pub const REINITIALIZE: u32 = 2;
    pub const PROPERTY: u32 = 3;
    pub const CHALLENGE: u32 = 4;
    pub const RESPONSE: u32 = 5;
    pub const BIND: u32 = 6;
    pub const COMMIT: u32 = 7;
    pub const QUERY: u32 = 8;
    pub const UNBIND: u32 = 9;
    pub const END: u32 = 10;
    /// A call that is not passed on. The field is its name, for the log.
    pub const REFUSED: u32 = 11;
    /// The library's usual calls, which Amazon's player makes. This one asks for the name of the key in
    /// the header, as the library writes it.
    pub const HEADER_KEY: u32 = 12;
    pub const USUAL_CHALLENGE: u32 = 13;
    pub const USUAL_RESPONSE: u32 = 14;
    pub const USUAL_BIND: u32 = 15;
    /// Short licences and the store, see `licence/sessions.rs`.
    pub const LIMIT: u32 = 16;
    pub const CANCEL: u32 = 17;
    pub const DELETE: u32 = 18;
    pub const CLEAN: u32 = 19;
    /// The secure stops.
    pub const HAS_STOPS: u32 = 20;
    pub const TURN_STOPS: u32 = 21;
    pub const STOP_IDS: u32 = 22;
    pub const STOP: u32 = 23;
    pub const COMMIT_STOP: u32 = 24;
    pub const RESET_STOPS: u32 = 25;
    /// The library's version, as it names itself to a service.
    pub const VERSION: u32 = 26;
}

/// A message being written.
pub struct Writer(Vec<u8>);

impl Writer {
    /// With the call or the answer's number in front.
    pub fn new(first: u32) -> Self {
        Self(first.to_le_bytes().to_vec())
    }

    pub fn word(mut self, word: u32) -> Self {
        self.0.extend(word.to_le_bytes());
        self
    }

    pub fn field(mut self, bytes: &[u8]) -> Self {
        self = self.word(bytes.len() as u32);
        self.0.extend_from_slice(bytes);
        self
    }

    pub fn done(self) -> Vec<u8> {
        self.0
    }
}

/// A message being read. Nothing where it is too short.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn word(&mut self) -> Option<u32> {
        let (word, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u32::from_le_bytes(*word))
    }

    pub fn field(&mut self) -> Option<&'a [u8]> {
        let length = self.word()? as usize;
        let (field, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(field)
    }
}
