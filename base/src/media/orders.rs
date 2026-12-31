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
//! The keys are those of Widevine or those of PlayReady. Widevine's program is asked for all orders up
//! to an address. PlayReady's takes one key and no address, so it hears of one order at a time: the
//! pointer for writing moves behind that one only when `next_batch` gives it out.
//!
//! This only knows the form. `sealed` decides which orders there are and when the sealed side is
//! asked. No address here comes from a receiver or a stream.
use super::ring::handoff;
use crate::memory::Shared;
use lumo_line::cast::seal::{KeyName, Keys, NAME, Seal};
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
/// What to do: decrypt a picture in the scheme "cenc", with a key of Widevine or with one of PlayReady.
/// Or nothing at all, so that the order only takes its turn.
const WIDEVINE: u32 = 0x1111_1112;
const PLAYREADY: u32 = 0x1111_1111;
const NOTHING: u32 = 0x1111_1113;
/// The words before the parts of the picture. The length in the second one counts what follows it.
const FIXED: usize = 29;
const BEFORE_LENGTH: usize = 2;

/// An order: how to decrypt the picture that begins at `place` and can go around the end of its queue,
/// of which `queue` has the first and the last address.
fn order(keys: Keys, seal: &Seal, queue: [u32; 2], place: u32) -> Vec<u32> {
    let (name, parts) = (seal.name(), seal.parts());
    let mut words = vec![0; FIXED];
    words[0] = match keys {
        Keys::Widevine => WIDEVINE,
        Keys::PlayReady => PLAYREADY,
    };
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

/// What to ask for next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Batch {
    /// The address behind the last order that the question is about.
    pub end: u32,
    /// For PlayReady: the key of that one order.
    pub key: Option<KeyName>,
}

pub(super) struct Orders {
    memory: Shared,
    keys: Keys,
    /// The address behind the last order. The header can still say less, see `next_batch`.
    end: u32,
}

impl Orders {
    /// How many words of the shared memory this takes.
    pub const WORDS: usize = HEADER + SIZE as usize / 4;

    pub fn new(memory: Shared) -> Self {
        let start = memory.address() + 4 * HEADER as u32;
        memory.set(0, start);
        memory.set(1, start + SIZE - 1);
        let mut orders = Self {
            memory,
            keys: Keys::default(),
            end: start,
        };
        orders.clear();
        orders
    }

    /// Whose keys the orders from now on are for.
    pub fn serve(&mut self, keys: Keys) {
        self.keys = keys;
    }

    /// Whether each order has a question of its own.
    pub fn go_one_by_one(&self) -> bool {
        self.keys == Keys::PlayReady
    }

    /// Where the header is.
    pub fn address(&self) -> u32 {
        self.memory.address()
    }

    /// Forget all orders. The sealed side must not be at work.
    pub fn clear(&mut self) {
        let start = self.memory.get(0);
        self.end = start;
        self.memory.set(READ, start);
        self.memory.set(WRITE, start);
        handoff(Ordering::Release);
    }

    /// The address behind the last order.
    pub fn end(&self) -> u32 {
        self.end
    }

    /// What the sealed side can do next, or nothing if all is done. It must not be at work.
    pub fn next_batch(&mut self) -> Option<Batch> {
        loop {
            let place = self.read();
            if place == self.end {
                return None;
            }
            if !self.go_one_by_one() {
                self.write_up_to(self.end);
                let end = self.end;
                return Some(Batch { end, key: None });
            }
            // `done` says it if the sealed side has left the pointer at a wrong place.
            let start = self.memory.get(0);
            if !(start..start + SIZE).contains(&place) {
                return None;
            }
            let word = |i| {
                self.memory
                    .get(HEADER + (self.at(place) + i) % (SIZE as usize / 4))
            };
            let length = word(1).saturating_add(4 * BEFORE_LENGTH as u32);
            if length > (self.end + SIZE - place) % SIZE {
                return None;
            }
            let end = self.after(place, length);
            if word(0) == NOTHING {
                // Its turn passes without a question, because a question needs a key.
                self.write_up_to(end);
                self.memory.set(READ, end);
                continue;
            }
            let name = (3..3 + NAME / 4).flat_map(|i| word(i).to_le_bytes());
            let name: Vec<u8> = name.take(word(2) as usize).collect();
            let key = Some(KeyName::new(&name)?);
            self.write_up_to(end);
            return Some(Batch { end, key });
        }
    }

    /// The sealed side may see the orders in front of this address.
    fn write_up_to(&self, end: u32) {
        // The picture and its order have to be there before anybody can begin with them.
        handoff(Ordering::Release);
        self.memory.set(WRITE, end);
    }

    /// A lost reply while the helper lives requires the same completion signal we use
    /// to publish pictures. Later orders do not move the end of the submitted batch.
    pub fn reached(&self, end: u32) -> bool {
        let read = self.read();
        handoff(Ordering::Acquire);
        read == end
    }

    /// Where the sealed side goes on.
    pub fn read(&self) -> u32 {
        self.memory.get(READ)
    }

    /// The address so many bytes behind another one.
    pub fn after(&self, place: u32, bytes: u32) -> u32 {
        let start = self.memory.get(0);
        start + (place - start + bytes) % SIZE
    }

    /// How many bytes behind this address the sealed side is. `most` are possible.
    pub fn done(&self, from: u32, most: u32) -> Result<u32> {
        let read = self.memory.get(READ);
        // What it has decrypted counts from here on.
        handoff(Ordering::Acquire);
        let start = self.memory.get(0);
        let done = (read.wrapping_sub(from)).wrapping_add(SIZE) % SIZE;
        if !(start..start + SIZE).contains(&read) || done > most {
            return Err(Error::other("the sealed side is in an unexpected place"));
        }
        Ok(done)
    }

    /// Keep even a finished order until its piece leaves the waiting
    /// list. Cancellation can still write to it in the meantime.
    pub fn has_room(&self, first: u32, parts: usize) -> bool {
        let used = self.end.wrapping_sub(first).wrapping_add(SIZE) % SIZE;
        // A full ring would look like an empty one.
        used + length(parts) < SIZE
    }

    /// Write an order behind the others, see `order`. It has to fit, see `has_room`. Returns its length
    /// in bytes.
    pub fn add(&mut self, seal: &Seal, queue: [u32; 2], place: u32) -> u32 {
        let words = order(self.keys, seal, queue, place);
        let at = self.at(self.end);
        for (i, word) in words.iter().enumerate() {
            self.memory
                .set(HEADER + (at + i) % (SIZE as usize / 4), *word);
        }
        let length = 4 * words.len() as u32;
        self.end = self.after(self.end, length);
        if !self.go_one_by_one() {
            self.write_up_to(self.end);
        }
        length
    }

    /// Nobody wants the picture of the order at this address any more, so nothing may be written
    /// there. The order still takes its turn. If it has begun already, this changes nothing.
    pub fn cancel(&self, place: u32) {
        self.memory.set(HEADER + self.at(place), NOTHING);
    }

    fn at(&self, place: u32) -> usize {
        (place - self.memory.get(0)) as usize / 4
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

        /// Up to where the header says that there are orders.
        pub fn written(&self) -> u32 {
            self.0.get(WRITE)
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
                is_real: word(0) != NOTHING,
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
        let (mut orders, other) = orders();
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
        let (mut orders, other) = orders();
        let (mut place, mut waiting) = (orders.end(), Vec::new());
        for round in 0..3 {
            while orders.has_room(place, 3) {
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
        let (mut orders, other) = orders();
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

    #[test]
    fn with_one_key_at_a_time_the_header_says_no_more_than_the_next_order() {
        let (mut orders, other) = orders();
        orders.serve(Keys::PlayReady);
        // They go around the end of the ring.
        let start = orders.end();
        let first = start + SIZE - length(1) - 8;
        orders.end = first;
        for word in [READ, WRITE] {
            other.0.set(word, first);
        }
        let mut places = vec![first];
        for name in 1..=4 {
            orders.add(&seal(&[name; 16], &[part(0, 16)]), QUEUE, QUEUE[0]);
            places.push(orders.end());
        }
        assert_eq!(other.written(), first);
        orders.cancel(places[1]);
        orders.cancel(places[3]);
        for (at, name) in [(0, 1), (2, 3)] {
            for _ in 0..2 {
                // The same one again, as long as it is not done.
                let next = orders.next_batch().unwrap();
                assert_eq!(next.end, places[at + 1]);
                assert_eq!(next.key, KeyName::new(&[name; 16]));
                assert_eq!((orders.read(), other.written()), (places[at], next.end));
            }
            assert_eq!(other.word(places[at]), PLAYREADY);
            assert_eq!(other.work(other.written()).unwrap().name, [name; 16]);
        }
        assert_eq!(orders.next_batch(), None);
        assert_eq!(orders.done(first, 4 * length(1)).unwrap(), 4 * length(1));
        // A pointer at a wrong place is for `done`.
        other.0.set(READ, start - 4);
        assert_eq!(orders.next_batch(), None);
    }

    #[test]
    fn widevine_hears_of_everything_that_is_there() {
        let (mut orders, other) = orders();
        assert_eq!(orders.next_batch(), None);
        for _ in 0..2 {
            orders.add(&seal(&[1; 16], &[part(0, 16)]), QUEUE, QUEUE[0]);
            let end = orders.end();
            assert_eq!(other.written(), end);
            assert_eq!(orders.next_batch(), Some(Batch { end, key: None }));
        }
        assert_eq!(other.word(orders.read()), WIDEVINE);
    }
}
