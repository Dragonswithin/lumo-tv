// SPDX-License-Identifier: GPL-2.0-or-later
//! A protected movie for the emulator, and the sealed side of the processor that belongs to it.
//!
//! The emulator has no sealed side, and nobody has the keys of a real movie. So `Safe::lock` spoils the
//! pictures of an ordinary one, keeps the right bytes, and gives a `Seal` for each, as the receiver
//! does. `Side` takes the place of `lumo-cast-seal` with everything behind that: it hears the questions
//! of the base, finds its orders in the ring, and puts the right bytes into the queue of the decoder,
//! one picture after the other. The base cannot tell the difference. No program but the sealed side can
//! read that queue, on the TV and in the emulator, so nothing here looks at what the base has written.
//!
//! It also looks for two faults that nobody may ever see on a TV: that the decoder knows about a
//! picture before it is clear, and that an order says something else than the seal. `Count` has the
//! number of the first, and says how much a run has tried. The second ends the run. With a `Fault`, the
//! key of one picture comes late or never, or this side ends or does not answer.
use lumo_line::cast::seal::{Open, Opened, Part, Seal};
use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixDatagram;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// So many bytes stay clear from the begin of a picture and from each start code on, as in a real
/// movie. The base reads some of them.
const CLEAR: u32 = 96;
/// After so many changed bytes one is clear, or after more in a large picture, so that it has no more
/// than so many parts. Real movies have far fewer, but with these the orders fill the ring in a short
/// film.
const RUN: u32 = 256;
const MOST: u32 = 400;
const KEY: [u8; 16] = *b"the key of a lab";

/// The two kinds of orders, and the parts of the ring, as `base/src/media/orders.rs` has them.
const UNLOCK: u32 = 0x1111_1112;
const NOTHING: u32 = 0x1111_1113;
const RING: u32 = 256 * 1024;
const HEAD: u32 = 16;
const PARTS: u32 = 29;
/// The header of the decoder's queue. The decoder counts its addresses in another way.
const HEADER: u32 = 0x0e88_0000;
const DECODER: u32 = 0x3000_0000;

/// One picture that is locked.
struct Locked {
    /// Its number in the movie.
    number: u32,
    /// Its seal, as the order has to repeat it.
    order: Seal,
    /// The right bytes of all its parts, one after the other.
    clear: Vec<u8>,
}

#[derive(Default)]
struct Store {
    /// So many have been locked. Each seal begins with that, so no two are the same.
    count: u32,
    pictures: VecDeque<Locked>,
}

/// What `Side` needs for the pictures that have been locked.
#[derive(Clone, Default)]
pub struct Safe(Arc<Mutex<Store>>);

impl Safe {
    /// Spoil the picture with this number in the movie. It keeps its length.
    pub fn lock(&self, data: &mut [u8], number: u32) -> Seal {
        let mut store = self.0.lock().unwrap();
        store.count += 1;
        let mut start = *b"0123lab counter.";
        start[..4].copy_from_slice(&store.count.to_le_bytes());
        // The bytes have to look like those of a cipher, which can also have a start code in them.
        let mut noise = store.count;
        let run = RUN.max(data.len() as u32 / MOST);
        let codes: Vec<bool> = data.windows(3).map(|bytes| bytes == [0, 0, 1]).collect();
        let (mut parts, mut clear) = (Vec::new(), Vec::new());
        let (mut part, mut left) = (Part::default(), CLEAR);
        for (i, byte) in data.iter_mut().enumerate() {
            if codes.get(i) == Some(&true) {
                left = CLEAR;
            }
            if left != 0 || part.sealed == run {
                if part.sealed != 0 {
                    parts.push(std::mem::take(&mut part));
                }
                part.clear += 1;
                left = left.saturating_sub(1);
            } else {
                clear.push(*byte);
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                *byte ^= noise as u8;
                part.sealed += 1;
            }
        }
        parts.push(part);
        let seal =
            Seal::new(&KEY, &start, parts, data.len()).expect("a picture of an ordinary size");
        let mut order = seal.clone();
        if data.starts_with(&[0, 0, 1]) {
            // The base gives it the longer start code that the decoder needs.
            order.add_before(1);
        }
        store.pictures.push_back(Locked {
            number,
            order,
            clear,
        });
        seal
    }

    /// The number in the movie of the picture that an order is about. All before it are not wanted any
    /// more. The order has to repeat the seal.
    fn find(&self, name: &[u8], start: &[u8], parts: &[Part]) -> Result<u32> {
        let mut store = self.0.lock().unwrap();
        while (store.pictures.front()).is_some_and(|locked| locked.order.start() != start) {
            store.pictures.pop_front();
        }
        let first = store.pictures.front();
        let same = first.filter(|locked| {
            locked.order.name().as_bytes() == name && locked.order.parts() == parts
        });
        let same = same.ok_or_else(|| Error::other("an order that fits no seal"))?;
        Ok(same.number)
    }

    /// The right bytes of that picture. This works once.
    fn take(&self) -> Option<Vec<u8>> {
        let first = self.0.lock().unwrap().pictures.pop_front();
        first.map(|locked| locked.clear)
    }
}

/// What goes wrong at the picture with this number.
#[derive(Clone, Copy, Debug)]
pub struct Fault {
    pub number: u32,
    pub what: What,
}

#[derive(Clone, Copy, Debug)]
pub enum What {
    /// Its key is not valid for so long.
    Late(Duration),
    /// The program with the keys ends.
    Ends,
    /// It never answers again.
    Sticks,
}

/// What this side has done so far.
#[derive(Default)]
pub struct Count {
    pub unlocked: AtomicU32,
    /// Orders that only took their turn.
    pub skipped: AtomicU32,
    pub refused: AtomicU32,
    /// How many orders and pictures went around the end of the ring and of the queue.
    pub around: [AtomicU32; 2],
    /// Pictures that the decoder could have read too early. There may never be one.
    pub early: AtomicU32,
    /// How long all questions took, and the longest one, in microseconds.
    pub busy: [AtomicU64; 2],
}

fn add(count: &AtomicU32) {
    count.fetch_add(1, Ordering::Relaxed);
}

impl std::fmt::Display for Count {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let [unlocked, skipped, refused, early] =
            [&self.unlocked, &self.skipped, &self.refused, &self.early]
                .map(|count| count.load(Ordering::Relaxed));
        let [ring, queue] = [0, 1].map(|i| self.around[i].load(Ordering::Relaxed));
        let [all, longest] = [0, 1].map(|i| self.busy[i].load(Ordering::Relaxed) / 1000);
        write!(
            f,
            "{unlocked} unlocked, {skipped} skipped, {refused} refused, around the ring {ring}, \
             around the queue {queue}, TOO EARLY {early}, busy for {all} ms, at most {longest} ms at once"
        )
    }
}

/// Some of the memory of the emulated TV.
struct Memory {
    start: *mut u32,
    first: u32,
    bytes: u32,
}

// SAFETY: the mapping lasts as long as the program and belongs to no thread.
unsafe impl Send for Memory {}

impl Memory {
    /// `first` has to be the begin of a page. It stays mapped until the program ends.
    fn open(first: u32, bytes: u32) -> Result<Self> {
        let mut options = OpenOptions::new();
        let file = options.read(true).write(true).open("/dev/hidtvreg")?;
        let both = libc::PROT_READ | libc::PROT_WRITE;
        let (length, place) = (bytes as usize, first as libc::off_t);
        // SAFETY: a new mapping, which replaces no other one.
        let start = unsafe {
            libc::mmap(
                null_mut(),
                length,
                both,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                place,
            )
        };
        match start == libc::MAP_FAILED {
            true => Err(Error::last_os_error()),
            false => Ok(Self {
                start: start.cast(),
                first,
                bytes,
            }),
        }
    }

    fn at(&self, address: u32) -> *mut u32 {
        let offset = address.wrapping_sub(self.first);
        assert!(
            offset < self.bytes && offset.is_multiple_of(4),
            "{address:x} is outside"
        );
        // SAFETY: inside of the mapping.
        unsafe { self.start.add(offset as usize / 4) }
    }

    fn get(&self, address: u32) -> u32 {
        // SAFETY: an aligned word of the mapping.
        unsafe { self.at(address).read_volatile() }
    }

    fn set(&self, address: u32, word: u32) {
        // SAFETY: an aligned word of the mapping.
        unsafe { self.at(address).write_volatile(word) };
    }

    /// Put bytes there. The ones beside them belong to somebody else and cannot be read.
    fn put(&self, address: u32, bytes: &[u8]) {
        let offset = address.wrapping_sub(self.first) as usize;
        assert!(offset <= self.bytes as usize && bytes.len() <= self.bytes as usize - offset);
        for (i, &byte) in bytes.iter().enumerate() {
            // SAFETY: inside of the mapping.
            unsafe { self.start.cast::<u8>().add(offset + i).write_volatile(byte) };
        }
    }
}

/// The sealed side, with the program that asks it.
pub struct Side {
    safe: Safe,
    header: Memory,
    ring: Option<Memory>,
    queue: Option<Memory>,
    pub fault: Arc<Mutex<Option<Fault>>>,
    /// Since when the key of that picture is late.
    since: Option<Instant>,
    pub count: Arc<Count>,
}

impl Side {
    pub fn new(safe: Safe) -> Result<Self> {
        Ok(Self {
            safe,
            header: Memory::open(HEADER, 4096)?,
            ring: None,
            queue: None,
            fault: Arc::default(),
            since: None,
            count: Arc::default(),
        })
    }

    /// Answer the questions of the base until it hangs up.
    pub fn serve(mut self, connection: OwnedFd) -> Result<()> {
        let connection = UnixDatagram::from(connection);
        loop {
            let mut bytes = [0; Open::BYTES];
            let length = connection.recv(&mut bytes)?;
            if length == 0 {
                return Ok(());
            }
            let Open { list, end } = Open::read(&bytes[..length]).ok_or(ErrorKind::InvalidData)?;
            let begin = Instant::now();
            let answer = self.work(list, end)?;
            let time = begin.elapsed().as_micros() as u64;
            self.count.busy[0].fetch_add(time, Ordering::Relaxed);
            self.count.busy[1].fetch_max(time, Ordering::Relaxed);
            connection.send(&answer.to_bytes())?;
        }
    }

    /// Do what the orders in the ring at this address say, up to `end`.
    fn work(&mut self, ring: u32, end: u32) -> Result<Opened> {
        let page = ring & !4095;
        if self.ring.as_ref().is_none_or(|known| known.first != page) {
            self.ring = Some(Memory::open(page, RING + 2 * 4096)?);
        }
        let first = ring + HEAD;
        loop {
            let memory = self.ring.as_ref().unwrap();
            let read = memory.get(ring + 8);
            if read == end {
                return Ok(Opened::All);
            }
            let word = |i: u32| memory.get(first + (read - first + 4 * i) % RING);
            let kind = word(0);
            let length = word(1) + 8;
            if kind == UNLOCK {
                let bytes = |from: u32, count: u32| -> Vec<u8> {
                    let words = (from..from + count.div_ceil(4)).map(word);
                    let bytes = words.flat_map(u32::to_le_bytes);
                    bytes.take(count as usize).collect()
                };
                let (key, start) = (bytes(3, word(2)), bytes(16, word(15)));
                let part = |i| Part {
                    clear: word(PARTS + 2 * i),
                    sealed: word(PARTS + 2 * i + 1),
                };
                let parts: Vec<_> = (0..word(14)).map(part).collect();
                let queue = [word(11), word(12)];
                let place = word(13);
                let number = self.safe.find(&key, &start, &parts)?;
                let fault = *self.fault.lock().unwrap();
                if let Some(fault) = fault.filter(|fault| fault.number == number) {
                    match fault.what {
                        What::Late(time)
                            if self.since.get_or_insert_with(Instant::now).elapsed() < time =>
                        {
                            add(&self.count.refused);
                            return Ok(Opened::new(Opened::EXPIRED, &key));
                        }
                        What::Late(_) => {}
                        What::Ends => return Err(Error::other("it ends as ordered")),
                        What::Sticks => loop {
                            std::thread::park();
                        },
                    }
                }
                let clear = self.safe.take().unwrap();
                self.unlock(queue, place, &clear, &parts)?;
                add(&self.count.unlocked);
            } else if kind == NOTHING {
                add(&self.count.skipped);
            } else {
                return Err(Error::other(format!("an order of the kind {kind:x}")));
            }
            let next = first + (read - first + length) % RING;
            if next < read {
                add(&self.count.around[0]);
            }
            self.ring.as_ref().unwrap().set(ring + 8, next);
        }
    }

    fn unlock(
        &mut self,
        [first, last]: [u32; 2],
        place: u32,
        mut clear: &[u8],
        parts: &[Part],
    ) -> Result<()> {
        let size = last - first + 1;
        if self.queue.is_none() {
            self.queue = Some(Memory::open(first, size)?);
        }
        let queue = self.queue.as_ref().unwrap();
        // The decoder reads from the one address up to the other one, at any time.
        let [write, read] = [8, 12].map(|at| self.header.get(HEADER + at).wrapping_sub(DECODER));
        let behind_read = |address: u32| address.wrapping_sub(read).wrapping_add(size) % size;
        if behind_read(write) > behind_read(place) {
            add(&self.count.early);
        }
        let mut offset = place - first;
        for part in parts {
            offset += part.clear;
            let (bytes, rest) = clear.split_at(part.sealed as usize);
            // It can go on at the beginning of the queue.
            let begin = offset % size;
            let (before, behind) = bytes.split_at(bytes.len().min((size - begin) as usize));
            queue.put(first + begin, before);
            queue.put(first, behind);
            offset += part.sealed;
            clear = rest;
        }
        if offset > size {
            add(&self.count.around[1]);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes of a picture with a short unit and a long one.
    fn picture(length: u32) -> Vec<u8> {
        let mut data = vec![0, 0, 0, 1, 0x67, 1, 2, 3, 0, 0, 1, 0x65];
        data.extend((0..length).map(|i| (i * 7) as u8 | 2));
        data
    }

    #[test]
    fn a_locked_picture_keeps_what_the_base_reads_and_can_be_put_right() {
        for (length, run) in [(5000, RUN), (400_000, 1000)] {
            let (safe, before) = (Safe::default(), picture(length));
            let mut data = before.clone();
            let seal = safe.lock(&mut data, 77);
            // The first unit is shorter than what stays clear, and the second one has its own.
            let clear = 8 + CLEAR;
            let parts = seal.parts();
            assert_eq!([parts[0].clear, parts[0].sealed], [clear, run]);
            assert!(parts[1..].iter().all(|part| part.clear == 1));
            let clear = clear as usize;
            assert_eq!(data[..clear], before[..clear]);
            assert_ne!(data[clear..], before[clear..]);

            let number = safe.find(seal.name().as_bytes(), seal.start(), parts);
            assert_eq!(number.unwrap(), 77);
            let (kept, mut at, mut from) = (safe.take().unwrap(), 0, 0);
            for part in parts {
                at += part.clear as usize;
                let sealed = part.sealed as usize;
                data[at..at + sealed].copy_from_slice(&kept[from..from + sealed]);
                (at, from) = (at + sealed, from + sealed);
            }
            assert!(data == before && from == kept.len());
        }
    }

    #[test]
    fn an_order_has_to_fit_its_seal_and_skips_what_nobody_wants_any_more() {
        let safe = Safe::default();
        let mut seals = (0..4).map(|i| safe.lock(&mut picture(900), i));
        let seals: [Seal; 4] = std::array::from_fn(|_| seals.next().unwrap());
        let find = |seal: &Seal, name: &[u8], parts| safe.find(name, seal.start(), parts);
        // The same one can be asked for again, as long as its key is late.
        for _ in 0..2 {
            assert_eq!(find(&seals[1], &KEY, seals[1].parts()).unwrap(), 1);
        }
        assert!(find(&seals[1], b"another key", seals[1].parts()).is_err());
        assert!(find(&seals[1], &KEY, &seals[1].parts()[1..]).is_err());
        assert_eq!(find(&seals[3], &KEY, seals[3].parts()).unwrap(), 3);
        // That one is over.
        assert!(find(&seals[2], &KEY, seals[2].parts()).is_err());
    }
}
