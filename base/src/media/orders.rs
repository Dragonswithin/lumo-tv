// SPDX-License-Identifier: GPL-2.0-or-later
//! The ring of orders by which the sealed side of our processor decrypts pictures.
//!
//! The pictures of a protected movie come encrypted, and only a program in the sealed side has their
//! keys. It decrypts them where they are, in the queue of the video decoder, which our side can write
//! and never read. So no clear picture ever passes through Linux. For every picture it needs an order:
//! the name of the key, which bytes are encrypted, and where all of them are.
//!
//! The orders stand one behind the other in a ring in the shared memory. We write at one end. The
//! sealed side begins at the other one when somebody asks it to, and moves its pointer behind each
//! order that is done. The header is like that of the decoder's queue, but here the pointer for
//! reading comes first. Every address is the one that our processor uses. The decoder has others
//! for the same memory, see `pictures`.
//!
//! This only knows the form. `sealed` decides which orders there are and when the sealed side is
//! asked. No address here comes from a receiver or a stream.
use super::ring::handoff;
use crate::memory::Shared;
use lumo_line::cast::seal::Seal;
use std::io::{Error, Result};
use std::sync::atomic::Ordering;

/// The words of the header: the first address of the orders, the last one, where the sealed side
/// reads next and where we write next.
const HEADER: usize = 4;
const READ: usize = 2;
const WRITE: usize = 3;
/// The bytes for orders. The sealed side has not been seen with a ring of another size. There is
/// room for more than a thousand ordinary pictures, or for sixty in as many parts as a `Seal` can have.
const SIZE: u32 = 256 * 1024;
/// What to do: decrypt a picture with a key of Widevine, in the scheme "cenc". Or nothing at all,
/// so that the order only takes its turn.
const DECRYPT: u32 = 0x1111_1112;
const NOTHING: u32 = 0x1111_1113;
/// The words before the parts of the picture. The length in the second one counts what follows it.
const FIXED: usize = 29;
const BEFORE_LENGTH: usize = 2;

/// An order: how to decrypt the picture that begins at `place` and can go around the end of its queue,
/// of which `queue` has the first and the last address.
fn order(seal: &Seal, queue: [u32; 2], place: u32) -> Vec<u32> {
    let (name, parts) = (seal.name(), seal.parts());
    let mut words = vec![0; FIXED];
    words[0] = DECRYPT;
    words[1] = length(parts.len()) - 4 * BEFORE_LENGTH as u32;
    words[2] = name.as_bytes().len() as u32;
    fill(&mut words[3..11], name.as_bytes());
    words[11..14].copy_from_slice(&[queue[0], queue[1], place]);
    words[14] = parts.len() as u32;
    words[15] = seal.start().len() as u32;
    fill(&mut words[16..20], seal.start());
    // The other words are for schemes with a pattern, and for a picture in several orders.
    words.extend(parts.iter().flat_map(|part| [part.clear, part.sealed]));
    words
}

/// Bytes in the order in which they are in memory.
fn fill(words: &mut [u32], bytes: &[u8]) {
    for (word, bytes) in words.iter_mut().zip(bytes.chunks(4)) {
        let mut all = [0; 4];
        all[..bytes.len()].copy_from_slice(bytes);
        *word = u32::from_le_bytes(all);
    }
}

/// The bytes of an order for a picture in so many parts.
fn length(parts: usize) -> u32 {
    4 * (FIXED + 2 * parts) as u32
}

pub(super) struct Orders(Shared);

impl Orders {
    /// How many words of the shared memory this takes.
    pub const WORDS: usize = HEADER + SIZE as usize / 4;

    pub fn new(memory: Shared) -> Self {
        let start = memory.address() + 4 * HEADER as u32;
        memory.set(0, start);
        memory.set(1, start + SIZE - 1);
        let orders = Self(memory);
        orders.clear();
        orders
    }

    /// Where the header is.
    pub fn address(&self) -> u32 {
        self.0.address()
    }

    /// Forget all orders. The sealed side must not be at work.
    pub fn clear(&self) {
        let start = self.0.get(0);
        self.0.set(READ, start);
        self.0.set(WRITE, start);
        handoff(Ordering::Release);
    }

    /// The address behind the last order. The sealed side may go up to here.
    pub fn end(&self) -> u32 {
        self.0.get(WRITE)
    }

    /// A lost reply can be replaced only by the same completion signal we use to
    /// publish pictures. This end belongs to the submitted batch, even if more
    /// orders have been written since.
    pub fn reached(&self, end: u32) -> bool {
        let read = self.read();
        handoff(Ordering::Acquire);
        read == end
    }

    /// Where the sealed side goes on.
    pub fn read(&self) -> u32 {
        self.0.get(READ)
    }

    /// The address so many bytes behind another one.
    pub fn after(&self, place: u32, bytes: u32) -> u32 {
        let start = self.0.get(0);
        start + (place - start + bytes) % SIZE
    }

    /// How many bytes behind this address the sealed side is. `most` are possible.
    pub fn done(&self, from: u32, most: u32) -> Result<u32> {
        let read = self.0.get(READ);
        // What it has decrypted counts from here on.
        handoff(Ordering::Acquire);
        let start = self.0.get(0);
        let done = (read.wrapping_sub(from)).wrapping_add(SIZE) % SIZE;
        if !(start..start + SIZE).contains(&read) || done > most {
            return Err(Error::other("the sealed side is in an unexpected place"));
        }
        Ok(done)
    }

    /// Whether there is room for the order of a picture in so many parts.
    pub fn has_room(&self, parts: usize) -> bool {
        let [_, _, read, write]: [u32; HEADER] = self.0.read();
        let used = write.wrapping_sub(read).wrapping_add(SIZE) % SIZE;
        // A full ring would look like an empty one.
        used + length(parts) < SIZE
    }

    /// Write an order behind the others, see `order`. It has to fit, see `has_room`. Returns its length
    /// in bytes.
    pub fn add(&self, seal: &Seal, queue: [u32; 2], place: u32) -> u32 {
        let words = order(seal, queue, place);
        let at = self.at(self.end());
        for (i, word) in words.iter().enumerate() {
            self.0.set(HEADER + (at + i) % (SIZE as usize / 4), *word);
        }
        // The picture and its order have to be there before anybody can begin with them.
        handoff(Ordering::Release);
        let length = 4 * words.len() as u32;
        self.0.set(WRITE, self.after(self.end(), length));
        length
    }

    /// Nobody wants the picture of the order at this address any more, so nothing may be written
    /// there. The order still takes its turn. If it has begun already, this changes nothing.
    pub fn cancel(&self, place: u32) {
        self.0.set(HEADER + self.at(place), NOTHING);
    }

    fn at(&self, place: u32) -> usize {
        (place - self.0.get(0)) as usize / 4
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use lumo_line::cast::seal::Part;

    /// A ring in the memory of this computer, and the same one as the sealed side sees it.
    pub(in crate::media) fn orders() -> (Orders, Other) {
        let memory = Shared::blank(Orders::WORDS);
        let other = Other(memory.again());
        (Orders::new(memory), other)
    }

    /// The other side of a ring, for tests without a sealed side.
    pub(in crate::media) struct Other(Shared);

    /// What an order says to it: the kind, the name of the key, the start of the cipher, the parts and
    /// the three addresses.
    #[derive(Debug, PartialEq)]
    pub(in crate::media) struct Heard {
        pub is_real: bool,
        pub name: Vec<u8>,
        pub start: Vec<u8>,
        pub parts: Vec<Part>,
        pub place: [u32; 3],
    }

    impl Other {
        fn word(&self, place: u32) -> u32 {
            let at = (place - self.0.get(0)) % SIZE / 4;
            self.0.get(HEADER + at as usize)
        }

        /// Read the next order and move behind it, up to this address.
        pub fn work(&self, end: u32) -> Option<Heard> {
            let place = self.0.get(READ);
            if place == end {
                return None;
            }
            let word = |i| self.word(place + 4 * i);
            let bytes = |from, count: u32| {
                let words = (from..from + count.div_ceil(4)).flat_map(|i| word(i).to_le_bytes());
                words.take(count as usize).collect()
            };
            let part = |i| Part {
                clear: word(29 + 2 * i),
                sealed: word(30 + 2 * i),
            };
            let heard = Heard {
                is_real: word(0) == DECRYPT,
                name: bytes(3, word(2)),
                start: bytes(16, word(15)),
                parts: (0..word(14)).map(part).collect(),
                place: [11, 12, 13].map(word),
            };
            let start = self.0.get(0);
            let next = start + (place - start + word(1) + 8) % SIZE;
            self.0.set(READ, next);
            Some(heard)
        }
    }

    const QUEUE: [u32; 2] = [0x10c0_0000, 0x117f_ffff];

    fn part(clear: u32, sealed: u32) -> Part {
        Part { clear, sealed }
    }

    fn seal(name: &[u8], parts: &[Part]) -> Seal {
        let length = parts.iter().map(|part| part.clear + part.sealed).sum();
        let length = std::convert::identity::<u32>(length) as usize;
        Seal::new(name, &[7; 16], parts.to_vec(), length).unwrap()
    }

    #[test]
    fn the_sealed_side_finds_each_order_as_it_was_meant() {
        let (orders, other) = orders();
        let start = orders.end();
        assert_eq!(orders.address() + 16, start);
        assert_eq!(orders.done(start, 0).unwrap(), 0);
        let parts = [part(97, 1024), part(5, 0)];
        let first = orders.add(&seal(&[1, 2, 3, 4, 5], &parts), QUEUE, QUEUE[0] + 64);
        let second = orders.add(&seal(&[9; 16], &[part(0, 16)]), QUEUE, QUEUE[0]);
        assert_eq!([first, second], [132, 124]);
        let heard = Heard {
            is_real: true,
            name: vec![1, 2, 3, 4, 5],
            start: vec![7; 16],
            parts: parts.to_vec(),
            place: [QUEUE[0], QUEUE[1], QUEUE[0] + 64],
        };
        assert_eq!(other.work(orders.end()), Some(heard));
        assert_eq!(orders.done(start, first + second).unwrap(), first);
        assert_eq!(other.work(orders.end()).unwrap().name, [9; 16]);
        assert!(other.work(orders.end()).is_none());
        assert_eq!(orders.done(start, first + second).unwrap(), first + second);
    }

    #[test]
    fn a_full_ring_waits_and_an_order_goes_around_its_end() {
        let (orders, other) = orders();
        let (mut place, mut waiting) = (orders.end(), Vec::new());
        for round in 0..3 {
            while orders.has_room(3) {
                let i = (round * 10_000 + waiting.len()) as u32;
                let parts = [part(i, 1), part(2, 3), part(4, 5)];
                let length = orders.add(&seal(&[1; 16], &parts), QUEUE, QUEUE[0]);
                waiting.push((parts, length));
            }
            let all: u32 = waiting.iter().map(|(_, length)| length).sum();
            assert!(all < SIZE && all + length(3) >= SIZE);
            // All but one, so that the next round begins in the middle.
            for (parts, length) in waiting.drain(..waiting.len() - 1) {
                assert_eq!(other.work(orders.end()).unwrap().parts, parts);
                assert_eq!(orders.done(place, all).unwrap(), length);
                place = orders.after(place, length);
            }
        }
    }

    #[test]
    fn a_cancelled_order_only_takes_its_turn_and_a_wrong_place_is_an_error() {
        let (orders, other) = orders();
        let start = orders.end();
        let length = orders.add(&seal(&[1; 16], &[part(0, 16)]), QUEUE, QUEUE[0]);
        orders.cancel(start);
        assert!(!other.work(orders.end()).unwrap().is_real);
        assert_eq!(orders.done(start, length).unwrap(), length);
        // Nobody can have done more than there is, or be outside of the ring.
        assert!(orders.done(start, length - 4).is_err());
        other.0.set(READ, start + SIZE);
        assert!(orders.done(start, length).is_err());
        orders.clear();
        assert_eq!((orders.end(), orders.done(start, 0).unwrap()), (start, 0));
    }
}
