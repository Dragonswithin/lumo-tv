// SPDX-License-Identifier: GPL-2.0-or-later
//! What goes between the program's library and the helper: one message each way for every question,
//! on a connection that keeps messages apart. Four words of 32 bits, little endian, and then bytes.

/// The answer of the maker's functions that means it worked.
pub const OK: u32 = 6;
/// There is no reply yet, and the program asks again.
pub const NOT_YET: u32 = 7;
/// Something else went wrong. The program takes every other number as a failure.
pub const FAILED: u32 = 12;

/// The signed program's slot. It is also the channel that takes its messages.
pub const SLOT: u32 = 198;
/// The channel with its replies.
pub const REPLIES: u32 = 199;
/// A message to the signed program has so many words: 0, where it lies, how long it is, and 0.
pub const ORDER: usize = 4;

/// The most bytes in one piece of memory, in all of them, and in how many pieces.
pub const MOST_ONE: usize = 1 << 20;
pub const MOST_ALL: usize = 8 << 20;
pub const PIECES: usize = 64;
/// Memory goes over in parts of this size.
pub const PART: usize = 32 * 1024;
/// The longest message.
pub const LONGEST: usize = HEAD + PART;
/// The four words.
pub const HEAD: usize = 16;

/// What is asked for, the first word of a question.
pub mod ask {
    /// Memory of so many bytes. The answer is its address, or 0.
    pub const MALLOC: u32 = 1;
    /// Give back the memory at this address.
    pub const FREE: u32 = 2;
    /// The bytes behind the words belong at this address, so far in.
    pub const WRITE: u32 = 3;
    /// So many bytes from this address, so far in.
    pub const READ: u32 = 4;
    /// Load the signed program into this slot, and take it out again.
    pub const LOAD: u32 = 5;
    pub const UNLOAD: u32 = 6;
    /// Send the order behind the words to this channel.
    pub const SEND: u32 = 7;
    /// The next reply of this channel.
    pub const GET: u32 = 8;
}

/// A message of four words and these bytes.
pub fn message(words: [u32; 4], bytes: &[u8]) -> Vec<u8> {
    let mut message: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    message.extend_from_slice(bytes);
    message
}

/// The words and the bytes of a message, or nothing if it is too short.
pub fn read(message: &[u8]) -> Option<([u32; 4], &[u8])> {
    let (head, bytes) = message.split_at_checked(HEAD)?;
    Some((words(head)?, bytes))
}

/// Four words from 16 bytes.
pub fn words(bytes: &[u8]) -> Option<[u32; 4]> {
    let bytes: &[u8; HEAD] = bytes.try_into().ok()?;
    Some(std::array::from_fn(|i| {
        u32::from_le_bytes([0, 1, 2, 3].map(|n| bytes[4 * i + n]))
    }))
}
