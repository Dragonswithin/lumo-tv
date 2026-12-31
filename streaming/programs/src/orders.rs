// SPDX-License-Identifier: GPL-2.0-or-later
//! What Cobalt wants to have opened: its list of orders for encrypted packets, and the functions of
//! Widevine's library that only Cobalt asks for.
//!
//! Cobalt writes a packet into its ring as it came, encrypted, and an order for it into a list, in
//! memory from `memory::give`. The order says the name of the key, the start of the cipher, which
//! bytes are encrypted and where the packet is. Then Cobalt asks to have all opened up to an address in
//! the list. When the list has been read up to there, it pushes the packets as if they were clear.
//!
//! Here nothing is opened at that point, and nothing in this process ever is. An order only goes to
//! the track with this packet, see `film`, and with the packet on to the base as its `Seal`. The base
//! has it opened in the memory of the TV's decoder, by the process of `cast/src/sealed.rs`. That one
//! also has the keys. This library passes on what Cobalt asks about them, see `cast/src/licence.rs`.
//!
//! The base says later if the time of a key is over. Cobalt hears that at its next question, and the
//! page can then get another licence. It has no ear for any other trouble and would ask again at
//! once, so an order that is of no use is taken like the others and stops the film at its packet.
//!
//! The list is a ring behind four words: its first and its last address, where to read next and
//! where Cobalt writes next. Before a jump in the film Cobalt puts 0 into the last one, and a question
//! with it wants nothing. An order has `FIXED` words, and two more for each part of the packet.
//! It is the form that the base writes for the chip, see `base/src/media/orders.rs`.
use crate::film::with;
use crate::shared::licence;
use crate::{memory, say};
use lumo_line::cast::seal::{KeyName, Opened, Part, Seal};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

const HEADER: usize = 4;
const READ: usize = 2;
/// The bytes for orders, as Cobalt makes its list.
const SIZE: u32 = 256 * 1024;
const FIXED: u32 = 29;
/// The first two words do not count in the length of an order.
const BEFORE_LENGTH: u32 = 2;
/// The kinds of an order: a packet with a key of Widevine in the scheme `cenc`, and one in the clear.
/// The others are for patterns and for other keys.
const WIDEVINE: u32 = 0x1111_1112;
const CLEAR: u32 = 0x1111_1113;
/// The most parts that a `Seal` can have.
const PARTS: u32 = 512;
/// Two blocks for the name of the key, and one for the start of the cipher.
const NAME: u32 = 32;
const BLOCK: usize = 16;

/// The results of Widevine's functions.
const DONE: u32 = 0;
const REFUSED: u32 = 25;
const FAILED: u32 = licence::FAILED as u32;

/// The key whose time is over, for the question after the one with that answer.
static EXPIRED: Mutex<Option<KeyName>> = Mutex::new(None);

/// How to open one packet. Without a name it is of no use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Order {
    name: Vec<u8>,
    start: [u8; BLOCK],
    parts: Vec<Part>,
}

impl Order {
    /// The seal for a packet of this length, or nothing if the order is not for such a one.
    pub fn seal(self, length: usize) -> Option<Seal> {
        Seal::new(&self.name, &self.start, self.parts, length)
    }

    #[cfg(test)]
    pub fn of(name: &[u8], parts: &[Part]) -> Self {
        Self {
            name: name.to_vec(),
            start: [7; BLOCK],
            parts: parts.to_vec(),
        }
    }
}

struct List<'a> {
    words: &'a [AtomicU32],
    start: u32,
}

impl<'a> List<'a> {
    /// The list at this address, or nothing if it is not one of Cobalt's.
    fn at(address: u32) -> Option<Self> {
        Self::open(memory::given(address)?, address)
    }

    fn open(words: &'a [AtomicU32], address: u32) -> Option<Self> {
        let words = words.get(..HEADER + SIZE as usize / 4)?;
        let start = address + 4 * HEADER as u32;
        let ends = [start, start + SIZE - 1];
        let is_whole = [0, 1].map(|i| words[i].load(Ordering::Acquire)) == ends;
        is_whole.then_some(Self { words, start })
    }

    fn has(&self, place: u32) -> bool {
        (self.start..self.start + SIZE).contains(&place) && place.is_multiple_of(4)
    }

    /// The word that is so many words behind a place in the list.
    fn word(&self, place: u32, number: u32) -> u32 {
        let at = (place - self.start + 4 * number) % SIZE / 4;
        self.words[HEADER + at as usize].load(Ordering::Acquire)
    }

    fn bytes(&self, place: u32, first: u32, count: u32) -> Vec<u8> {
        let words = first..first + count.div_ceil(4);
        let bytes = words.flat_map(|number| self.word(place, number).to_le_bytes());
        bytes.take(count as usize).collect()
    }

    /// Read everything up to this address: each order for an encrypted packet, with the address of the
    /// packet. Nothing if what is there cannot be a list.
    fn take(&self, end: u32) -> Option<Vec<(u32, Order)>> {
        let mut place = self.words[READ].load(Ordering::Acquire);
        if !self.has(place) || !self.has(end) {
            return None;
        }
        let mut orders = Vec::new();
        while place != end {
            let left = (end + SIZE - place) % SIZE;
            let length = self.word(place, 1).checked_add(4 * BEFORE_LENGTH)?;
            if length < 4 * FIXED || length > left || !length.is_multiple_of(4) {
                return None;
            }
            if self.word(place, 0) != CLEAR {
                let order = self.order(place, length).unwrap_or_default();
                orders.push((self.word(place, 13), order));
            }
            place = self.start + (place - self.start + length) % SIZE;
        }
        Some(orders)
    }

    /// The order at this place, or nothing if it is one that Lumo has no way for.
    fn order(&self, place: u32, length: u32) -> Option<Order> {
        let word = |number| self.word(place, number);
        let [name, parts, start] = [2, 14, 15].map(word);
        // The start can come without the counter of the blocks behind it, which begins at 0. A packet
        // in several orders, by word 20, belongs to a film with two layers.
        let is_known = word(0) == WIDEVINE
            && (1..=NAME).contains(&name)
            && (1..=PARTS).contains(&parts)
            && length == 4 * (FIXED + 2 * parts)
            && [BLOCK as u32 / 2, BLOCK as u32].contains(&start)
            && word(20) == 0;
        if !is_known {
            say(&format!("an order of another kind: {:#x}", word(0)));
            return None;
        }
        let mut block = [0; BLOCK];
        block[..start as usize].copy_from_slice(&self.bytes(place, 16, start));
        let part = |i| Part {
            clear: word(FIXED + 2 * i),
            sealed: word(FIXED + 2 * i + 1),
        };
        Some(Order {
            name: self.bytes(place, 3, name),
            start: block,
            parts: (0..parts).map(part).collect(),
        })
    }

    /// Cobalt goes on when it sees this.
    fn has_read(&self, end: u32) {
        self.words[READ].store(end, Ordering::Release);
    }
}

/// Have everything opened in the list with this address, up to another address.
#[unsafe(no_mangle)]
unsafe extern "C" fn OEMCrypto_DecryptWidevineQueue(question: *const [u32; 2]) -> u32 {
    // SAFETY: the program passes both words.
    let [address, end] = unsafe { question.read() };
    let Some(list) = List::at(address) else {
        say("no list of orders is there");
        return FAILED;
    };
    if end == 0 {
        return DONE;
    }
    with(|film| {
        if let Some(name) = film.expired.take() {
            *EXPIRED.lock().unwrap() = Some(name);
            return Opened::EXPIRED;
        }
        match list.take(end) {
            Some(orders) => {
                for (place, order) in orders {
                    film.expect(place, order);
                }
            }
            None => {
                say("the list of orders cannot be read");
                film.fail();
            }
        }
        list.has_read(end);
        DONE
    })
}

/// Which key that was. The program has room for 64 bytes.
#[unsafe(no_mangle)]
unsafe extern "C" fn OEMCrypto_GetExpiredKid(name: *mut u8, length: *mut u32) -> u32 {
    let Some(key) = EXPIRED.lock().unwrap().take() else {
        return FAILED;
    };
    let key = key.as_bytes();
    // SAFETY: a name is shorter than the room for it, and the other address is one for a number.
    unsafe {
        name.copy_from_nonoverlapping(key.as_ptr(), key.len());
        length.write(key.len() as u32);
    }
    DONE
}

/// This would put another box of keys into the TV. Nobody may.
#[unsafe(no_mangle)]
extern "C" fn _oecc03() -> u32 {
    REFUSED
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::tests::{alone, map};

    const ADDRESS: u32 = 0x2000;
    const START: u32 = ADDRESS + 16;

    fn words(kind: u32, place: u32, start: u32, parts: &[[u32; 2]]) -> Vec<u32> {
        let mut words = vec![0; FIXED as usize];
        words[0] = kind;
        words[1] = 4 * (FIXED + 2 * parts.len() as u32 - BEFORE_LENGTH);
        words[2] = 5;
        words[3..5].copy_from_slice(&[0x0403_0201, 5]);
        words[13] = place;
        words[14] = parts.len() as u32;
        words[15] = start;
        words[16..20].copy_from_slice(&[0x0909_0909; 4][..]);
        words[16 + start as usize / 4..20].fill(0);
        words.extend(parts.iter().flatten());
        words
    }

    /// Cobalt's side of a list.
    fn write(list: &[AtomicU32], from: u32, orders: &[Vec<u32>]) -> u32 {
        let header = [START, START + SIZE - 1, from, from];
        for (word, value) in list.iter().zip(header) {
            word.store(value, Ordering::Relaxed);
        }
        let mut at = (from - START) / 4;
        for word in orders.iter().flatten() {
            list[HEADER + (at % (SIZE / 4)) as usize].store(*word, Ordering::Relaxed);
            at += 1;
        }
        START + 4 * at % SIZE
    }

    fn blank() -> Vec<AtomicU32> {
        let count = HEADER + SIZE as usize / 4;
        (0..count).map(|_| AtomicU32::new(0)).collect()
    }

    #[test]
    fn each_order_is_read_also_around_the_end_of_the_list() {
        let memory = blank();
        let orders = [
            words(WIDEVINE, 0x20_0000, 8, &[[97, 1024], [5, 0]]),
            words(CLEAR, 0x20_1000, 0, &[[300, 0]]),
            words(WIDEVINE, 0x10_0014, 16, &[[0, 200]]),
        ];
        let from = START + SIZE - 40;
        let end = write(&memory, from, &orders);
        let list = List::open(&memory, ADDRESS).unwrap();
        let read = list.take(end).unwrap();
        assert_eq!(
            read.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
            [0x20_0000, 0x10_0014]
        );
        let mut seals = read.into_iter().map(|(_, order)| order);
        let first = seals.next().unwrap();
        assert_eq!(first.clone().seal(1125), None, "another packet");
        let first = first.seal(1126).unwrap();
        assert_eq!(first.name().as_bytes(), [1, 2, 3, 4, 5]);
        assert_eq!(first.start()[..8], [9; 8]);
        assert_eq!(first.start()[8..], [0; 8]);
        assert_eq!(first.parts().len(), 2);
        let second = seals.next().unwrap().seal(200).unwrap();
        assert_eq!((second.start(), second.head()), (&[9; 16], 0));
        list.has_read(end);
        assert_eq!(list.take(end), Some(vec![]));
    }

    #[test]
    fn what_lumo_has_no_way_for_is_an_order_without_a_seal() {
        let mut long = words(WIDEVINE, 1, 16, &[[0, 16]]);
        long[2] = NAME;
        let mut layers = words(WIDEVINE, 1, 16, &[[0, 16]]);
        layers[20] = 8;
        for order in [
            long,
            layers,
            words(WIDEVINE + 2, 1, 16, &[[0, 16]]),
            words(WIDEVINE, 1, 4, &[[0, 16]]),
            words(WIDEVINE, 1, 16, &[]),
        ] {
            let memory = blank();
            let end = write(&memory, START, &[order]);
            let read = List::open(&memory, ADDRESS).unwrap().take(end).unwrap();
            let [(1, order)] = &read[..] else {
                panic!("{read:?}")
            };
            assert_eq!(order.clone().seal(16), None);
        }
    }

    #[test]
    fn something_else_is_no_list() {
        let memory = blank();
        assert!(List::open(&memory, ADDRESS).is_none(), "no header");
        let end = write(&memory, START, &[words(WIDEVINE, 1, 16, &[[0, 16]])]);
        assert!(List::open(&memory[1..], ADDRESS).is_none(), "too short");
        let list = List::open(&memory, ADDRESS).unwrap();
        for wrong in [end - 4, end + 1, START - 4, START + SIZE] {
            assert_eq!(list.take(wrong), None, "{wrong:#x}");
        }
        for length in [0, 6, u32::MAX] {
            memory[HEADER + 1].store(length, Ordering::Relaxed);
            assert_eq!(list.take(end), None);
        }
    }

    #[test]
    fn cobalt_gets_its_answers_from_the_list_and_hears_of_an_old_key_once() {
        let _alone = alone();
        let address = memory::give(HEADER as u32 * 4 + SIZE);
        assert_eq!(address, ADDRESS);
        let count = HEADER + SIZE as usize / 4;
        // SAFETY: the program's own view of the memory that it has asked for.
        let list = unsafe {
            std::slice::from_raw_parts(map(address, 4 * count).cast::<AtomicU32>(), count)
        };
        let end = write(list, START, &[words(CLEAR, 1, 0, &[[300, 0]])]);
        let (mut name, mut length) = ([0u8; 64], 0);
        // SAFETY: every address is one of these.
        unsafe {
            let ask = |list| OEMCrypto_DecryptWidevineQueue(&[list, end]);
            let mut which = || OEMCrypto_GetExpiredKid(name.as_mut_ptr(), &mut length);
            assert_eq!(ask(address + 16), FAILED);
            assert_eq!(OEMCrypto_DecryptWidevineQueue(&[address, 0]), DONE);
            assert_eq!(which(), FAILED);
            with(|film| film.expired = KeyName::new(&[8; 16]));
            assert_eq!(ask(address), 36);
            assert_eq!((which(), which()), (DONE, FAILED));
            assert_eq!(list[READ].load(Ordering::Relaxed), START);
            assert_eq!(ask(address), DONE);
        }
        assert_eq!(
            (&name[..17], length),
            (&[&[8; 16][..], &[0]].concat()[..], 16)
        );
        assert_eq!(list[READ].load(Ordering::Relaxed), end);
        memory::take_back(address);
    }
}
