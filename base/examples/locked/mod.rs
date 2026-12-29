// SPDX-License-Identifier: GPL-2.0-or-later
//! A protected movie for the emulator, and the sealed side of the processor that belongs to it.
//!
//! The emulator has no sealed side, and nobody has the keys of a real movie. So `Safe::lock` spoils the
//! pictures of an ordinary one, keeps the right bytes, and gives a `Seal` for each, as the receiver
//! does. `Safe::lock_frame` does the same with its sound. `Side` takes the place of `lumo-cast-seal`
//! with everything behind that: it hears the questions of the base, finds its orders in the ring, and
//! puts the right bytes into the queue of each decoder, one piece after the other. The base cannot tell
//! the difference. No program but the sealed side can read that queue, on the TV and in the emulator,
//! so nothing here looks at what the base has written.
//!
//! It also looks for two faults that nobody may ever see on a TV: that the decoder knows about a
//! picture before it is clear, and that an order says something else than the seal. `Count` has the
//! number of the first, and says how much a run has tried. The second ends the run. With a `Fault`, the
//! key of one piece comes late or never, or this side ends or does not answer.
//!
//! The firmware chooses the place where the decoder of the sound reads how far it may go, so nobody here
//! can watch that one. A late key shows the same fault: its decoder has read far beyond the frame by
//! then, and what comes out differs from the clear movie.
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
/// A frame of sound can come again after another input was chosen, so the last ones stay here. The base
/// keeps no more of them than that.
const FRAMES: usize = 600;
/// The head of the packet that the base puts in front of each frame has at least so many bytes.
const PACKET: u32 = 14;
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

/// One picture or one frame of sound that is locked.
struct Locked {
    /// Its number in its track.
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
    frames: VecDeque<Locked>,
}

impl Store {
    fn start(&mut self) -> [u8; 16] {
        self.count += 1;
        let mut start = *b"0123lab counter.";
        start[..4].copy_from_slice(&self.count.to_le_bytes());
        start
    }
}

/// Bytes like those of a cipher, which can also have a start code in them.
struct Noise(u32);

impl Noise {
    fn spoil(&mut self, byte: &mut u8) {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        *byte ^= self.0 as u8;
    }
}

/// What `Side` needs for the pieces that have been locked.
#[derive(Clone, Default)]
pub struct Safe(Arc<Mutex<Store>>);

impl Safe {
    /// Spoil the picture with this number in the movie. It keeps its length.
    pub fn lock(&self, data: &mut [u8], number: u32) -> Seal {
        let mut store = self.0.lock().unwrap();
        let start = store.start();
        let mut noise = Noise(store.count);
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
                noise.spoil(byte);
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

    /// Spoil the frame with this number in the sound, all but so many bytes at its begin.
    pub fn lock_frame(&self, data: &mut [u8], number: u32, clear: usize) -> Seal {
        let mut store = self.0.lock().unwrap();
        let start = store.start();
        let mut noise = Noise(store.count);
        let part = Part {
            clear: clear as u32,
            sealed: (data.len() - clear) as u32,
        };
        let right = data[clear..].to_vec();
        data[clear..].iter_mut().for_each(|byte| noise.spoil(byte));
        let seal = Seal::new(&KEY, &start, vec![part], data.len()).expect("an ordinary frame");
        if store.frames.len() == FRAMES {
            store.frames.pop_front();
        }
        store.frames.push_back(Locked {
            number,
            order: seal.clone(),
            clear: right,
        });
        seal
    }

    /// The number and the right bytes of the frame of sound that an order is about, or nothing if it is
    /// about a picture. The order also counts what the base has put in front of the frame.
    fn frame(&self, name: &[u8], start: &[u8], parts: &[Part]) -> Result<Option<(u32, Vec<u8>)>> {
        let store = self.0.lock().unwrap();
        let Some(locked) = store.frames.iter().find(|it| it.order.start() == start) else {
            return Ok(None);
        };
        let same = match (parts, locked.order.parts()) {
            ([ordered], [part]) => {
                ordered.sealed == part.sealed
                    && ordered.clear >= part.clear + PACKET
                    && (ordered.clear + ordered.sealed).is_multiple_of(4)
            }
            _ => false,
        };
        if !same || locked.order.name().as_bytes() != name {
            return Err(Error::other("an order that fits no frame of sound"));
        }
        Ok(Some((locked.number, locked.clear.clone())))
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

/// What goes wrong at the picture or the frame of sound with this number.
#[derive(Clone, Copy, Debug)]
pub struct Fault {
    pub is_sound: bool,
    pub number: u32,
    pub what: What,
    /// When its key was wanted for the first time. Each fault counts for itself, or only the first late
    /// key of a run would be late.
    since: Option<Instant>,
}

impl Fault {
    pub fn new(is_sound: bool, number: u32, what: What) -> Self {
        Self {
            is_sound,
            number,
            what,
            since: None,
        }
    }

    /// Whether the key is still missing at this moment, if it only comes late.
    fn is_late(&mut self, now: Instant) -> bool {
        let since = *self.since.get_or_insert(now);
        matches!(self.what, What::Late(time) if now.duration_since(since) < time)
    }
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
    /// Pictures.
    pub unlocked: AtomicU32,
    /// Frames of sound. One that comes again counts again.
    pub frames: AtomicU32,
    /// Orders that only took their turn.
    pub skipped: AtomicU32,
    pub refused: AtomicU32,
    /// How many orders and pieces went around the end of the ring and of a queue.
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
        let frames = self.frames.load(Ordering::Relaxed);
        let [ring, queue] = [0, 1].map(|i| self.around[i].load(Ordering::Relaxed));
        let [all, longest] = [0, 1].map(|i| self.busy[i].load(Ordering::Relaxed) / 1000);
        write!(
            f,
            "{unlocked} pictures and {frames} frames of sound unlocked, {skipped} skipped, \
             {refused} refused, around the ring {ring}, around a queue {queue}, TOO EARLY {early}, busy for {all} ms, at most {longest} ms at once"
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
    /// Those of the pictures and of the sound.
    queues: Vec<Memory>,
    pub fault: Arc<Mutex<Option<Fault>>>,
    pub count: Arc<Count>,
}

impl Side {
    pub fn new(safe: Safe) -> Result<Self> {
        Ok(Self {
            safe,
            header: Memory::open(HEADER, 4096)?,
            ring: None,
            queues: Vec::new(),
            fault: Arc::default(),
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
                let sound = self.safe.frame(&key, &start, &parts)?;
                let is_sound = sound.is_some();
                let number = match &sound {
                    Some((number, _)) => *number,
                    None => self.safe.find(&key, &start, &parts)?,
                };
                let mut fault = self.fault.lock().unwrap();
                let is_here =
                    |fault: &&mut Fault| (fault.is_sound, fault.number) == (is_sound, number);
                let here = fault.as_mut().filter(is_here);
                let here = here.map(|fault| (fault.what, fault.is_late(Instant::now())));
                drop(fault);
                if let Some((what, is_late)) = here {
                    match what {
                        What::Late(_) if is_late => {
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
                if let Some((_, clear)) = sound {
                    self.unlock(queue, place, &clear, &parts)?;
                    add(&self.count.frames);
                } else {
                    self.watch(queue, place);
                    let clear = self.safe.take().unwrap();
                    self.unlock(queue, place, &clear, &parts)?;
                    add(&self.count.unlocked);
                }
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

    /// The decoder of the pictures reads from the one address up to the other one, at any time.
    fn watch(&self, [first, last]: [u32; 2], place: u32) {
        let size = last - first + 1;
        let [write, read] = [8, 12].map(|at| self.header.get(HEADER + at).wrapping_sub(DECODER));
        let behind_read = |address: u32| address.wrapping_sub(read).wrapping_add(size) % size;
        if behind_read(write) > behind_read(place) {
            add(&self.count.early);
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
        let known = |queue: &Memory| (queue.first, queue.bytes) == (first, size);
        if !self.queues.iter().any(known) {
            self.queues.push(Memory::open(first, size)?);
        }
        let queue = self.queues.iter().find(|queue| known(queue)).unwrap();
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
    fn a_locked_frame_of_sound_can_be_asked_for_again_after_another_input() {
        let safe = Safe::default();
        // An order for a picture says nothing about the sound.
        let picture = safe.lock(&mut picture(900), 0);
        let find = |seal: &Seal, parts: &[Part]| safe.frame(&KEY, seal.start(), parts);
        assert!(find(&picture, picture.parts()).unwrap().is_none());
        let before: Vec<u8> = (0..=255).collect();
        let mut data = before.clone();
        let seal = safe.lock_frame(&mut data, 3, 7);
        assert!(data[..7] == before[..7] && data[7..] != before[7..]);
        let ordered = |more: u32| Part {
            clear: 7 + more,
            sealed: 249,
        };
        for _ in 0..2 {
            let (number, right) = find(&seal, &[ordered(16)]).unwrap().unwrap();
            assert_eq!((number, &right[..]), (3, &before[7..]));
        }
        // The head of the packet is missing, it is no whole word, or the frame has another length.
        for wrong in [ordered(0), ordered(17), Part::default()] {
            assert!(find(&seal, &[wrong]).is_err());
        }
        for number in 0..FRAMES as u32 {
            safe.lock_frame(&mut before.clone(), number, 0);
        }
        assert!(find(&seal, &[ordered(16)]).unwrap().is_none());
    }

    #[test]
    fn each_late_key_is_late_for_its_own_time() {
        let long = Duration::from_secs(3);
        let mut now = Instant::now();
        for number in [7, 7, 8] {
            let mut fault = Fault::new(true, number, What::Late(long));
            assert!(fault.is_late(now) && fault.is_late(now + long / 2));
            assert!(!fault.is_late(now + long));
            now += 2 * long;
        }
        assert!(!Fault::new(true, 7, What::Ends).is_late(now));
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
