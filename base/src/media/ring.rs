// SPDX-License-Identifier: GPL-2.0-or-later
//! Queues in the memory of the sound and video processor, from which its decoders read.
//!
//! Here is what the two queues of the player have in common, and the one for plain sound. The
//! one for pictures is in `pictures`. Only the chips thread uses the mappings. A queue here owns
//! its write pointer, and the processor moves the read pointer on by itself. Distances are in
//! bytes.
//!
//! The chip guards its memory. Our processor may only write the bytes of both queues, and a
//! read there restarts the TV. A cached mapping reads as well: the first write to a line
//! fetches it. So `Window` alone decides how a place is mapped, always uncached, and
//! `Bytes` has no way to read. Without a cache every access goes to the memory by itself, so
//! `Bytes` writes as many bytes as possible with each of them.
//!
//! The guard does let us read the finished pictures of the decoders. Those of a protected movie are
//! among them, and no program may have these. Nothing here needs any, so no `Window` can be there.
use crate::driver::Driver;
use crate::memory::Shared;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsFd, AsRawFd};
use std::ptr::{NonNull, null_mut};
use std::sync::atomic::Ordering;
#[cfg(not(target_arch = "arm"))]
pub(super) use std::sync::atomic::fence as handoff;

/// The consumer is the AV processor, outside the ARM cluster. Order the
/// uncached queue and its separately mapped header across the whole system.
#[cfg(target_arch = "arm")]
#[inline]
pub(super) fn handoff(_: Ordering) {
    // SAFETY: ARMv7 permits DMB in user mode. It touches no registers or
    // flags. Leave the default memory clobber to order the compiler too.
    unsafe { core::arch::asm!("dmb sy", options(nostack, preserves_flags)) };
}

const PAGE: usize = 4096;
/// Maps physical pages uncached and without execute permission. The driver of the shared
/// memory only does that for the pool itself and caches every other place.
const DEVICE: &str = "/dev/hidtvreg";

/// As many words as our processor can write with one access. On the TV it takes 0.7 microseconds,
/// and one with a single word takes 0.2.
type Burst = [[u8; 4]; 8];

/// Write so many words at once.
///
/// # Safety
/// They must fit at `to`, which has to be a multiple of their size.
#[cfg(target_arch = "arm")]
#[inline]
unsafe fn store(words: &Burst, to: *mut u32) {
    // SAFETY: only reads the words and writes them to where the caller allows it. The processor of
    // the M60-D1 has these instructions, but Rust's target for it does not count on them.
    unsafe {
        core::arch::asm!(
            ".fpu neon",
            "vld1.8 {{d0-d3}}, [{from}]",
            "vst1.64 {{d0-d3}}, [{to}:256]",
            from = in(reg) words,
            to = in(reg) to,
            out("d0") _,
            out("d1") _,
            out("d2") _,
            out("d3") _,
            options(nostack, preserves_flags)
        );
    }
}

/// The same for the tests on another computer.
#[cfg(not(target_arch = "arm"))]
unsafe fn store(words: &Burst, to: *mut u32) {
    // SAFETY: as the caller promises.
    unsafe { to.cast::<Burst>().write_volatile(*words) };
}

/// The only two sound queues seen for player 4. Each starts and ends on a
/// page boundary, with the inclusive address of the last byte in the header.
const SMALL: [u32; 2] = [0x0e3e_0000, 0x0e45_ffff];
const LARGE: [u32; 2] = [0x0e1f_0000, 0x0e3d_ffff];

/// Where the decoders keep their finished pictures, in both halves of the memory.
const FINISHED: [[u32; 2]; 2] = [[0x1230_0000, 0x1f0f_ffff], [0x8160_0000, 0x8f5f_ffff]];

/// A place in the processor's memory that this program may map, and how. For one in this file that is
/// no such place, the compiler already refuses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Window {
    first: u32,
    bytes: usize,
    protection: libc::c_int,
}

impl Window {
    /// Bytes for a decoder. The guard allows no read.
    pub const fn written([start, end]: [u32; 2], first: u32) -> Self {
        Self::new(first, (end + 1 - start) as usize, libc::PROT_WRITE)
    }

    /// Words that both sides change. The guard allows both.
    pub const fn exchanged(first: u32, words: usize) -> Self {
        Self::new(first, words * 4, libc::PROT_READ | libc::PROT_WRITE)
    }

    const fn new(first: u32, bytes: usize, protection: libc::c_int) -> Self {
        let mut half = 0;
        while half < FINISHED.len() {
            let [start, end] = FINISHED[half];
            let is_before = first as u64 + bytes as u64 <= start as u64;
            assert!(is_before || first > end, "finished pictures are nobody's");
            half += 1;
        }
        Self {
            first,
            bytes,
            protection,
        }
    }

    /// The first page and the length of a mapping that covers this place.
    fn pages(self) -> (u32, usize) {
        let before = self.first as usize % PAGE;
        let bytes = (before + self.bytes).next_multiple_of(PAGE);
        (self.first - before as u32, bytes)
    }
}

/// One mapping. It hands out whole aligned words only, which uncached memory needs.
pub(super) struct Map {
    start: NonNull<u32>,
    pages: usize,
    skip: usize,
    words: usize,
}

impl Map {
    pub fn open(window: Window) -> Result<Self> {
        let device = Driver::open(DEVICE)?;
        Self::new(window, libc::MAP_SHARED, device.as_fd().as_raw_fd())
    }

    fn new(window: Window, flags: libc::c_int, file: libc::c_int) -> Result<Self> {
        let (first, pages) = window.pages();
        // SAFETY: a new mapping of one of the fixed windows above. It replaces no other one, and
        // no address ever comes from a stream, a descriptor or the receiver.
        let start = unsafe {
            libc::mmap(
                null_mut(),
                pages,
                window.protection,
                flags,
                file,
                first as libc::off_t,
            )
        };
        if start == libc::MAP_FAILED {
            return Err(Error::last_os_error());
        }
        Ok(Self {
            start: NonNull::new(start.cast()).expect("the kernel never maps page zero"),
            pages,
            skip: (window.first - first) as usize / 4,
            words: window.bytes / 4,
        })
    }

    /// The same words once more, for a test that has to see what was written.
    #[cfg(test)]
    pub fn again(&self) -> Self {
        let pages = 0;
        Self { pages, ..*self }
    }

    fn at(&self, index: usize) -> NonNull<u32> {
        self.span(index, 1)
    }

    /// The first of so many words in a row.
    fn span(&self, index: usize, words: usize) -> NonNull<u32> {
        let end = index.checked_add(words);
        assert!(
            end.is_some_and(|end| end <= self.words),
            "outside the window"
        );
        // SAFETY: the mapping covers the window from its first word on.
        unsafe { self.start.add(self.skip + index) }
    }

    fn set(&self, index: usize, word: u32) {
        // SAFETY: an aligned word of this mapping, which every window lets us write.
        unsafe { self.at(index).write_volatile(word) };
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: the whole mapping from `new`, and no reference survives.
        unsafe { libc::munmap(self.start.as_ptr().cast(), self.pages) };
    }
}

/// Words that both sides read and write.
pub(super) struct Table(pub Map);

impl Table {
    pub fn get(&self, index: usize) -> u32 {
        // SAFETY: an aligned word of a window that is readable. The processor may change it.
        unsafe { self.0.at(index).read_volatile() }
    }

    pub fn set(&self, index: usize, word: u32) {
        self.0.set(index, word);
    }

    pub fn read<const N: usize>(&self) -> [u32; N] {
        std::array::from_fn(|i| self.get(i))
    }
}

/// Bytes for a decoder, which nothing here can read back.
pub(super) struct Bytes(pub Map);

impl Bytes {
    pub fn set(&self, index: usize, word: u32) {
        self.0.set(index, word);
    }

    /// Write whole words, the first one to this place. Most of them go in bursts, which cost less
    /// than half as much as one word after the other.
    pub fn copy(&self, index: usize, data: &[u8]) {
        let (words, rest) = data.as_chunks::<4>();
        assert!(rest.is_empty(), "a part of a word");
        let start = self.0.span(index, words.len());
        let first = words.len().min(start.align_offset(size_of::<Burst>()));
        let (before, rest) = words.split_at(first);
        let (bursts, after) = rest.as_chunks();
        for (i, words) in bursts.iter().enumerate() {
            // SAFETY: inside of the span, and `first` words later it is a multiple of this size.
            unsafe { store(words, start.add(first + i * words.len()).as_ptr()) };
        }
        let last = words.len() - after.len();
        for (place, words) in [(index, before), (index + last, after)] {
            for (i, word) in words.iter().enumerate() {
                self.set(place + i, u32::from_le_bytes(*word));
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Queue {
    pub start: u32,
    pub size: u32,
    /// So many bytes always stay free. Without any, a full queue would look like an empty one.
    pub spare: u32,
}

impl Queue {
    /// The queue in a header, but only one of these and only an empty one.
    pub fn empty(
        [start, end, write, read]: [u32; 4],
        known: &[[u32; 2]],
        spare: u32,
    ) -> Result<Self> {
        // Never map an arbitrary address from a descriptor.
        if !known.contains(&[start, end]) || write != start || read != start {
            return Err(Error::other("unexpected media queue"));
        }
        Ok(Self {
            start,
            size: end + 1 - start,
            spare,
        })
    }

    /// A reader can have consumed part of a word. The writer publishes only whole packets.
    /// `store` gets whole words and the place of the first one in the queue, twice if the packet
    /// goes around the end. Returns the new write pointer, or nothing if there is no room yet.
    pub fn write(
        &self,
        [start, end, write, read]: [u32; 4],
        data: &[u8],
        mut store: impl FnMut(usize, &[u8]),
    ) -> Result<Option<u32>> {
        let write = write.wrapping_sub(self.start);
        let read = read.wrapping_sub(self.start);
        let size = self.size;
        if start != self.start
            || end != start + size - 1
            || write >= size
            || read >= size
            || !write.is_multiple_of(4)
            || data.is_empty()
            || !data.len().is_multiple_of(4)
            || data.len() > (size - self.spare) as usize
        {
            return Err(ErrorKind::InvalidData.into());
        }
        let used = (write + size - read) % size;
        if data.len() > size.saturating_sub(used + self.spare) as usize {
            return Ok(None);
        }
        // Observe the processor's read pointer before reusing any space.
        handoff(Ordering::Acquire);
        let (first, rest) = data.split_at(data.len().min((size - write) as usize));
        store(write as usize / 4, first);
        if !rest.is_empty() {
            store(0, rest);
        }
        // The consumer may start reading as soon as the caller publishes.
        handoff(Ordering::Release);
        Ok(Some(start + (write + data.len() as u32) % size))
    }
}

/// Sound for the decoder of the sound processor.
///
/// Like a picture, a packet can be written first and published later. In between, the sealed side
/// decrypts it in its place, see `sealed`. Every later packet waits behind it.
pub(super) struct Ring {
    head: Shared,
    queue: Queue,
    bytes: Bytes,
    /// Where the next packet goes if some are there that the decoder does not know about.
    next: Option<u32>,
}

/// Where a packet of sound is in the queue: its first address and the one behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Packet {
    pub start: u32,
    end: u32,
}

impl Ring {
    pub fn audio(head: Shared) -> Result<Self> {
        let queue = Queue::empty(head.read(), &[SMALL, LARGE], 1)?;
        let place = [queue.start, queue.start + queue.size - 1];
        let bytes = Bytes(Map::open(Window::written(place, queue.start))?);
        Ok(Self::new(head, queue, bytes))
    }

    fn new(head: Shared, queue: Queue, bytes: Bytes) -> Self {
        Self {
            head,
            queue,
            bytes,
            next: None,
        }
    }

    /// The first and the last address, for the sealed side.
    pub fn place(&self) -> [u32; 2] {
        [self.queue.start, self.queue.start + (self.queue.size - 1)]
    }

    /// How many bytes the decoder has not taken yet, and what it has skipped, see `packets`.
    pub fn waiting(&self) -> u32 {
        let [_, _, write, read]: [u32; 4] = self.head.read();
        let size = self.queue.size;
        (write.wrapping_sub(read).wrapping_add(size)) % size
    }

    /// Hand over whole packets. No if there is no room for them, or if others are not published yet.
    /// The decoder would take those as well.
    pub fn put(&mut self, data: &[u8]) -> Result<bool> {
        if self.is_waiting() {
            return Ok(false);
        }
        let packet = self.write(data)?;
        if let Some(packet) = packet {
            self.publish(packet)?;
        }
        Ok(packet.is_some())
    }

    /// Write whole packets where the decoder does not look yet. Nothing if there is no room for them.
    pub fn write(&mut self, data: &[u8]) -> Result<Option<Packet>> {
        let [first, last, write, read] = self.head.read();
        let start = self.next.unwrap_or(write);
        let copy = |i, words: &[u8]| self.bytes.copy(i, words);
        let end = self.queue.write([first, last, start, read], data, copy)?;
        self.next = end.or(self.next);
        Ok(end.map(|end| Packet { start, end }))
    }

    /// Whether something is written that the decoder does not know about.
    pub fn is_waiting(&self) -> bool {
        self.next.is_some()
    }

    /// Give the oldest of the packets that wait to the decoder. It can begin with it at once.
    pub fn publish(&mut self, packet: Packet) -> Result<()> {
        // Advancing past another packet would expose it too, even
        // if that packet was still waiting for the sealed side.
        if self.next.is_none() || self.head.get(2) != packet.start {
            return Err(ErrorKind::InvalidData.into());
        }
        handoff(Ordering::Release);
        self.head.set(2, packet.end);
        self.next.take_if(|next| *next == packet.end);
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::ops::Range;

    /// What the guard of the M60-D1 lets our processor do. A place outside of these belongs to
    /// somebody else, and a mapping of a part of a page could reach it.
    const WRITTEN: [Range<u32>; 3] = [
        0x0e00_0000..0x0e80_0000,
        0x10c0_0000..0x11e0_0000,
        0x11e0_0000..0x1230_0000,
    ];
    const EXCHANGED: Range<u32> = 0x0e80_0000..0x0ea0_0000;

    pub(in crate::media) fn guarded(window: Window) {
        let (first, bytes) = window.pages();
        let place = first..first + bytes as u32;
        let inside = |r: &Range<u32>| r.start <= place.start && place.end <= r.end;
        match window.protection {
            libc::PROT_WRITE => assert!(WRITTEN.iter().any(inside), "{window:x?}"),
            both => {
                assert_eq!(both, libc::PROT_READ | libc::PROT_WRITE);
                assert!(inside(&EXCHANGED), "{window:x?}");
            }
        }
    }

    /// Memory of this computer with the place and the protection of a window. The real one
    /// is at the same distance from the start of a page.
    pub(in crate::media) fn blank(window: Window) -> Map {
        Map::new(window, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1).unwrap()
    }

    #[test]
    fn bytes_for_a_decoder_are_never_mapped_readable_or_through_the_cache() {
        // The other driver would cache them.
        assert_eq!(DEVICE, "/dev/hidtvreg");
        for place in [SMALL, LARGE] {
            let window = Window::written(place, place[0]);
            assert_eq!(window.protection, libc::PROT_WRITE);
            assert_eq!(window.pages(), (place[0], window.bytes));
            guarded(window);
        }
        // The kernel refuses what the type does not even offer.
        let map = blank(Window::written([0, 63], SMALL[0]));
        assert_eq!(map.words, 16);
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
        // The kernel joins it with the one of another test that lies right beside it.
        let line = maps.lines().find(|line| {
            let (places, _) = line.split_once(' ').unwrap();
            let ends = places.split('-');
            let ends: Vec<_> = ends.map(|n| usize::from_str_radix(n, 16)).collect();
            matches!(ends[..], [Ok(start), Ok(end)] if (start..end).contains(&map.start.as_ptr().addr()))
        });
        assert!(line.unwrap().contains(" -w-p "), "{line:?}");
    }

    #[test]
    fn bursts_and_single_words_write_the_same_bytes_and_nothing_beside_them() {
        let map = blank(Window::exchanged(SMALL[0], 64));
        let seen = Table(map.again());
        let bytes = Bytes(map);
        let data: Vec<u8> = (1..=160).collect();
        for index in 0..=16 {
            for words in 0..=40 {
                (0..64).for_each(|i| bytes.set(i, 0));
                // The data can begin anywhere in our own memory.
                let data = &data[index % 4..][..4 * words.min(39)];
                bytes.copy(index, data);
                let all: [u32; 64] = seen.read();
                let all: Vec<_> = all.iter().flat_map(|word| word.to_le_bytes()).collect();
                let (before, rest) = all.split_at(4 * index);
                let (written, after) = rest.split_at(data.len());
                assert_eq!(written, data, "{index} {words}");
                assert!(
                    before.iter().chain(after).all(|&byte| byte == 0),
                    "{index} {words}"
                );
            }
        }
    }

    #[test]
    fn nobody_can_map_the_finished_pictures_of_a_decoder() {
        let is_refused =
            |first, words| std::panic::catch_unwind(|| Window::exchanged(first, words)).is_err();
        for [start, end] in FINISHED {
            assert!(!is_refused(start - 8, 2) && !is_refused(end + 1, 1));
            for (first, words) in [
                (start - 4, 2),
                (start, 1),
                (end - 3, 1),
                (start - 4, 1 << 28),
            ] {
                assert!(is_refused(first, words), "{first:x} {words}");
            }
        }
    }

    #[test]
    #[should_panic(expected = "outside the window")]
    fn no_burst_goes_beyond_the_window() {
        Bytes(blank(Window::written([0, 63], SMALL[0]))).copy(9, &[0; 32]);
    }

    #[test]
    fn only_an_empty_queue_at_a_known_pair_of_addresses_can_be_mapped() {
        let known = [SMALL, LARGE];
        for [start, end] in known {
            let q = Queue::empty([start, end, start, start], &known, 1).unwrap();
            assert_eq!((q.start % 4096, q.size % 4096), (0, 0));
            for invalid in [
                [start, end, start + 4, start],
                [start, end, start, start + 4],
                [start, end + 1, start, start],
                // Before a decoder is configured, its header can hold anything.
                [u32::MAX; 4],
                [0; 4],
            ] {
                assert!(Queue::empty(invalid, &known, 1).is_err());
            }
        }
        let mixed = [LARGE[0], SMALL[1], LARGE[0], LARGE[0]];
        assert!(Queue::empty(mixed, &known, 1).is_err());
    }

    #[test]
    fn a_packet_must_fit_in_full_before_any_word_can_be_written() {
        let queue = Queue {
            start: 100,
            size: 16,
            spare: 1,
        };
        let mut bytes = [0; 16];
        let data = [1, 2, 3, 4, 5, 6, 7, 8];
        for invalid in [
            [0, 115, 112, 105],
            [100, 131, 112, 105],
            [100, 115, 113, 105],
            [100, 115, 116, 105],
            [100, 115, 112, 99],
        ] {
            assert!(queue.write(invalid, &data, |_, _| unreachable!()).is_err());
        }
        let mut write = |read, packet: &[u8]| {
            queue.write([100, 115, 112, read], packet, |i, words| {
                bytes[4 * i..][..words.len()].copy_from_slice(words);
            })
        };
        assert!(write(105, &data[..7]).is_err());
        assert_eq!(write(104, &data).unwrap(), None);
        assert_eq!(write(105, &data).unwrap(), Some(104));
        assert_eq!(bytes, [5, 6, 7, 8, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4]);
    }

    /// An empty queue for sound without a decoder, and its header as the decoder sees it.
    pub(in crate::media) fn sound() -> (Ring, Shared) {
        let head = Shared::blank(4);
        let [start, end] = SMALL;
        (0..)
            .zip([start, end, start, start])
            .for_each(|(i, word)| head.set(i, word));
        let queue = Queue::empty(head.read(), &[SMALL], 1).unwrap();
        let bytes = Bytes(blank(Window::written(SMALL, SMALL[0])));
        (Ring::new(head.again(), queue, bytes), head)
    }

    #[test]
    fn the_decoder_of_the_sound_gets_no_packet_before_its_turn() {
        let (mut ring, head) = sound();
        let [start, size] = [SMALL[0], SMALL[1] + 1 - SMALL[0]];
        assert!(ring.put(&[1; 8]).unwrap());
        assert_eq!((head.get(2), ring.waiting()), (start + 8, 8));
        let first = ring.write(&[2; 16]).unwrap().unwrap();
        let second = ring.write(&[3; 4]).unwrap().unwrap();
        assert_eq!([first.start, second.start], [start + 8, start + 24]);
        // It does not know about them, and nothing can pass them.
        assert_eq!((head.get(2), ring.waiting()), (start + 8, 8));
        assert!(ring.is_waiting() && !ring.put(&[4; 4]).unwrap());
        assert!(ring.publish(second).is_err());
        assert_eq!(head.get(2), start + 8);
        ring.publish(first).unwrap();
        assert!(ring.publish(first).is_err());
        assert!(ring.is_waiting() && !ring.put(&[4; 4]).unwrap());
        assert_eq!(head.get(2), start + 24);
        ring.publish(second).unwrap();
        assert!(ring.publish(second).is_err());
        assert!(!ring.is_waiting() && ring.put(&[4; 4]).unwrap());
        assert_eq!(head.get(2), start + 32);
        // What waits counts as full, and the last packet goes around the end.
        head.set(3, start + 32);
        let most = ring.write(&vec![5; size as usize - 8]).unwrap().unwrap();
        assert!(ring.write(&[6; 8]).unwrap().is_none());
        ring.publish(most).unwrap();
        assert_eq!((head.get(2), ring.waiting()), (start + 24, size - 8));
    }

    #[test]
    fn no_wrap_can_overtake_the_reader() {
        for spare in [1, 8] {
            let queue = Queue {
                start: 0,
                size: 64,
                spare,
            };
            for write in (0..64).step_by(4) {
                for read in 0..64 {
                    let free = 64 - (write + 64 - read) % 64;
                    for n in (4..=64 - spare).step_by(4) {
                        let mut written = 0;
                        let next = queue
                            .write([0, 63, write, read], &[0; 64][..n as usize], |_, words| {
                                written += words.len() as u32
                            })
                            .unwrap();
                        if n + spare > free {
                            assert_eq!((next, written), (None, 0));
                        } else {
                            assert_eq!(written, n);
                            assert_eq!(next, Some((write + n) % 64));
                            assert_ne!(next, Some(read));
                        }
                    }
                }
            }
        }
    }
}
