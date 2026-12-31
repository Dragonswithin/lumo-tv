// SPDX-License-Identifier: GPL-2.0-or-later
//! The memory in which a program leaves the packets of a film for the decoder.
//!
//! On the TV that is a part of the main memory, and a program opens a device to reach it: Cobalt
//! `/dev/hidtvmem`, and Netflix's `/dev/hidtvreg`. It asks for an address, maps that place of the device
//! and writes there. Here a nameless file in `/dev/shm` takes the place of both devices, and an address
//! is a place in this file. So the program writes as it always does, but only into memory that it
//! shares with this library and nobody else.
//!
//! `open` stands here because the program is linked with these libraries before the C library. It knows
//! these two devices and leaves every other file to the kernel. Netflix's program calls `__open_2`, which
//! `directfb` of the receiver has, and which comes here with every file that is not its own.
//!
//! Each track has a `Ring` and in front of it five words that both sides know: the first byte of the
//! ring, its last one, where the next packet begins, up to where all has been read, and one that
//! nobody needs. The program writes a packet first and says how long it is afterwards, see
//! `decoder`. It takes the fourth word for what has played: only that makes room, and Cobalt lets a film
//! begin as soon as enough of it waits in the rings.
use crate::say;
use std::ffi::{CStr, c_char, c_int};
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const DEVICES: [&CStr; 2] = [c"/dev/hidtvmem", c"/dev/hidtvreg"];

/// Where things are in the file. Nothing is at 0, because the programs take that for no address.
const SOUND: Area = Area {
    words: 0x1000,
    start: 0x10_0000,
    size: 0x4_0000,
};
/// Some seconds of 4K. A single picture can have several hundred kilobytes.
const PICTURES: Area = Area {
    words: 0x1800,
    start: 0x20_0000,
    size: 0x80_0000,
};
/// Memory that a program asks for by its size. The list of its next packets is there, see `orders`.
const LIST: (u32, u32) = (0x2000, 0x4_1000);
const FILE: usize = 0xa0_0000;

struct Area {
    words: u32,
    start: u32,
    size: u32,
}

struct Memory {
    file: c_int,
    start: *mut u8,
}
// SAFETY: the file and its place stay the same until the end of the program.
unsafe impl Send for Memory {}
// SAFETY: as above. Who may read and write what in it is up to the words of a ring.
unsafe impl Sync for Memory {}

impl Memory {
    fn get() -> Option<&'static Self> {
        static ALL: OnceLock<Option<Memory>> = OnceLock::new();
        let all = ALL.get_or_init(|| {
            let memory = Self::new();
            if memory.is_none() {
                say("there is no memory for films");
            }
            memory
        });
        all.as_ref()
    }

    fn new() -> Option<Self> {
        let name = c"/dev/shm/lumo-film".as_ptr();
        let flags = libc::O_RDWR | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC;
        // SAFETY: the file is new, has this size and belongs to this library alone. Its name goes at
        // once, so it ends with the program.
        unsafe {
            let file = open(name, flags, 0o600);
            if file < 0 {
                return None;
            }
            libc::unlink(name);
            if libc::ftruncate(file, FILE as libc::off_t) != 0 {
                libc::close(file);
                return None;
            }
            let both = libc::PROT_READ | libc::PROT_WRITE;
            let start = libc::mmap(null_mut(), FILE, both, libc::MAP_SHARED, file, 0);
            (start != libc::MAP_FAILED).then_some(Self {
                file,
                start: start.cast(),
            })
        }
    }
}

/// `open` of the C library. A program that gives no third argument has no use for it either.
#[allow(
    invalid_runtime_symbol_definitions,
    reason = "three whole numbers are passed alike with and without `...`, on the TV and on the host"
)]
#[unsafe(no_mangle)]
unsafe extern "C" fn open(path: *const c_char, flags: c_int, mode: libc::mode_t) -> c_int {
    // SAFETY: the caller passes a path that ends with a 0, and answers for the rest.
    unsafe {
        let device = DEVICES
            .iter()
            .position(|name| *name == CStr::from_ptr(path));
        if let Some(device) = device
            && let Some(memory) = Memory::get()
        {
            IS_NETFLIX.store(device == 1, Ordering::Relaxed);
            return libc::fcntl(memory.file, libc::F_DUPFD_CLOEXEC, 0);
        }
        libc::syscall(libc::SYS_openat, libc::AT_FDCWD, path, flags, mode) as c_int
    }
}

static IS_NETFLIX: AtomicBool = AtomicBool::new(false);

/// Whether this is Netflix's program, which has the second device. It never says in advance that a film
/// is a protected one, and such a film can begin with clear packets.
pub fn is_netflix() -> bool {
    IS_NETFLIX.load(Ordering::Relaxed)
}

static LIST_IS_TAKEN: AtomicBool = AtomicBool::new(false);

/// The address of so much memory, or 0. Only one part is given away at a time.
pub fn give(size: u32) -> u32 {
    let (start, most) = LIST;
    let is_free = size <= most && Memory::get().is_some();
    if is_free && !LIST_IS_TAKEN.swap(true, Ordering::Relaxed) {
        start
    } else {
        0
    }
}
pub fn take_back(address: u32) {
    if address == LIST.0 {
        LIST_IS_TAKEN.store(false, Ordering::Relaxed);
    }
}

/// The memory with this address, or nothing if no program has it.
pub fn given(address: u32) -> Option<&'static [AtomicU32]> {
    let (start, size) = LIST;
    let memory = Memory::get()?;
    if address != start || !LIST_IS_TAKEN.load(Ordering::Relaxed) {
        return None;
    }
    // SAFETY: it is inside of the file, at a multiple of four, and stays there. The program writes
    // there too, which is why these are atomic.
    Some(unsafe {
        std::slice::from_raw_parts(memory.start.add(start as usize).cast(), size as usize / 4)
    })
}

/// A packet in a ring, from its first byte on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub from: u32,
    length: u32,
}

pub struct Ring {
    words: &'static [AtomicU32; 5],
    data: *const u8,
    area: &'static Area,
    /// So many bytes in front of each packet are not the packet's.
    gap: u32,
}
// SAFETY: it only reads the data, and only what the program has finished.
unsafe impl Send for Ring {}

impl Ring {
    pub fn of_sound(gap: u32) -> Option<Self> {
        Self::new(&SOUND, gap)
    }
    pub fn of_pictures() -> Option<Self> {
        Self::new(&PICTURES, 0)
    }

    fn new(area: &'static Area, gap: u32) -> Option<Self> {
        let start = Memory::get()?.start;
        // SAFETY: both places are inside of the file, and the words stand at a multiple of four.
        let (words, data) = unsafe {
            (
                &*start.add(area.words as usize).cast(),
                start.add(area.start as usize),
            )
        };
        let ring = Self {
            words,
            data,
            area,
            gap,
        };
        ring.clear();
        Some(ring)
    }

    /// Where its five words are, for the program.
    pub fn address(&self) -> u32 {
        self.area.words
    }

    /// Forget everything in it. The program begins again where the third word says.
    pub fn clear(&self) {
        let start = self.area.start;
        for (word, value) in
            self.words
                .iter()
                .zip([start, start + self.area.size - 1, start, start, 0])
        {
            word.store(value, Ordering::Release);
        }
    }

    /// Whether an address is one of its bytes.
    pub fn has(&self, address: u32) -> bool {
        (self.area.start..self.area.start + self.area.size).contains(&address)
    }

    fn after(&self, place: u32, bytes: u32) -> u32 {
        let Area { start, size, .. } = *self.area;
        start + (place - start + bytes) % size
    }

    /// The program has written another packet of this length.
    pub fn next(&self, length: u32) -> Option<Place> {
        if length >= self.area.size - self.gap {
            return None;
        }
        // Only this function and `clear` change the word.
        let from = self.after(self.words[2].load(Ordering::Acquire), self.gap);
        if !self.has(from) {
            return None;
        }
        self.words[2].store(self.after(from, length), Ordering::Release);
        Some(Place { from, length })
    }

    /// The bytes of a packet, behind what is in `out` already.
    pub fn read(&self, place: Place, out: &mut Vec<u8>) {
        let from = place.from - self.area.start;
        let first = place.length.min(self.area.size - from);
        for (from, length) in [(from, first), (0, place.length - first)] {
            // SAFETY: `next` has made sure that the packet is inside of the ring. The program does not
            // write there before `free` has made room.
            out.extend_from_slice(unsafe {
                std::slice::from_raw_parts(self.data.add(from as usize), length as usize)
            });
        }
    }

    /// Make room up to the end of this packet.
    pub fn free(&self, place: Place) {
        let end = self.after(place.from, place.length);
        self.words[3].store(end, Ordering::Release);
    }
}

/// The tests are the program.
#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    /// There is one ring for each track, so one test at a time has them.
    pub fn alone() -> MutexGuard<'static, ()> {
        static ONE: Mutex<()> = Mutex::new(());
        ONE.lock().unwrap_or_else(PoisonError::into_inner)
    }

    unsafe extern "C" {
        /// The one of `directfb`.
        fn __open_2(path: *const c_char, flags: c_int) -> c_int;
    }

    /// What a program maps of the device.
    pub fn map(address: u32, length: usize) -> *mut u8 {
        // SAFETY: a new mapping of the file that the device has become.
        unsafe {
            // Each program's own way for each page in turn, because both have to reach the same memory.
            let file = match address / 4096 % 2 {
                0 => open(DEVICES[0].as_ptr(), libc::O_RDWR, 0),
                _ => __open_2(DEVICES[1].as_ptr(), libc::O_RDWR),
            };
            assert!(file >= 0);
            let both = libc::PROT_READ | libc::PROT_WRITE;
            let shared = libc::MAP_SHARED;
            // `address` is at the start of a page in these tests.
            let place = libc::mmap(null_mut(), length, both, shared, file, address as _);
            libc::close(file);
            assert_ne!(place, libc::MAP_FAILED);
            place.cast()
        }
    }

    #[test]
    fn a_packet_goes_through_the_device_and_around_the_end_of_the_ring() {
        let _alone = alone();
        let ring = Ring::of_sound(20).unwrap();
        let words = map(ring.address(), 4096).cast::<[u32; 5]>();
        // SAFETY: the words are mapped, and nobody else writes them now.
        let [first, last, begin, read, _] = unsafe { words.read() };
        assert_eq!((begin, read), (first, first));
        let size = last + 1 - first;
        let data = map(first, size as usize);
        let mut at = 0;
        for (value, length) in [(1, size - 100), (2, 3000), (3, 1)] {
            at = (at + 20) % size;
            for byte in 0..length {
                // SAFETY: inside of the ring.
                unsafe { data.add(((at + byte) % size) as usize).write(value) };
            }
            at = (at + length) % size;
            let place = ring.next(length).unwrap();
            let mut out = vec![9];
            ring.read(place, &mut out);
            assert_eq!(out.len() as u32, length + 1);
            assert!(out[0] == 9 && out[1..].iter().all(|&byte| byte == value));
            ring.free(place);
            // SAFETY: as above.
            let now = unsafe { words.read_volatile() };
            assert_eq!((now[2], now[3]), (first + at, first + at));
        }
        assert_eq!(ring.next(size), None);
        ring.clear();
        // SAFETY: as above.
        assert_eq!(unsafe { words.read_volatile() }[2], first);
    }

    #[test]
    fn other_files_open_as_usual_and_a_list_is_given_once() {
        // SAFETY: both paths end with a 0.
        unsafe {
            let file = open(c"/dev/null".as_ptr(), libc::O_RDONLY, 0);
            assert!(file >= 0);
            libc::close(file);
            assert_eq!(open(c"/dev/there-is-none".as_ptr(), libc::O_RDONLY, 0), -1);
        }
        let list = give(0x4_0010);
        assert!(list != 0 && give(16) == 0 && give(1 << 30) == 0);
        take_back(list);
        assert_eq!(give(16), list);
        take_back(list);
    }
}
