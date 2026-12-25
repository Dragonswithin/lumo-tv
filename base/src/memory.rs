// SPDX-License-Identifier: GPL-2.0-or-later
//! The memory that Linux shares with the picture and sound processors.
//!
//! Some of their functions answer with more than ten numbers. They take the address of
//! a piece of this memory and write there. The driver hands out the pieces, and its
//! pieces outlive the program that asked for them. `Shared` returns its piece in the
//! end, but a program that is killed cannot. Take few pieces, at the start.
//!
//! The memory is only uncached at the one address that the driver names. Anywhere else
//! this program could read what a cache still holds from before a call. Such memory
//! takes nothing but whole words at whole addresses.
use crate::driver::{Driver, Order, Request};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsFd, AsRawFd};
use std::ptr::{NonNull, without_provenance_mut};
use std::sync::Arc;

/// Asks where the memory is. The first word must be 0. After it come the physical
/// address, the address for programs, the size and an address inside the kernel.
// SAFETY: The driver copies 20 bytes in and out.
const PLACE: Request<[u32; 5]> = unsafe { Request::new(0xc004_7f13) };
/// Takes a piece: a 0 and the size in bytes. The first word comes back as its address
/// for programs, or as 0.
// SAFETY: The driver copies 8 bytes in and out.
const TAKE: Request<[u32; 2]> = unsafe { Request::new(0xc004_7f10) };
/// Returns the piece at this address for programs.
// SAFETY: The driver looks the address up in its own list of pieces.
const RETURN: Order = unsafe { Order::new(0x4004_7f11) };

/// All of the shared memory, as this program sees it.
struct Window {
    start: NonNull<u32>,
    physical: u32,
    bytes: usize,
}

// SAFETY: The mapping stays until the drop, and only `Shared` reads or writes it, each
// one its own piece.
unsafe impl Send for Window {}
unsafe impl Sync for Window {}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: This is the whole mapping of `Memory::open`.
        unsafe { libc::munmap(self.start.as_ptr().cast(), self.bytes) };
    }
}

/// Hands out pieces of the shared memory.
pub struct Memory {
    driver: Arc<Driver>,
    window: Arc<Window>,
}

impl Memory {
    pub fn open(driver: Arc<Driver>) -> Result<Self> {
        let mut place = [0; 5];
        driver.send(&PLACE, &mut place)?;
        let [_, physical, wanted, bytes, _] = place;
        let bytes = bytes as usize;
        // The address is a wish. The kernel only departs from it if something is there.
        // SAFETY: A new shared mapping replaces nothing.
        let start = unsafe {
            libc::mmap(
                without_provenance_mut(wanted as usize),
                bytes,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                driver.as_fd().as_raw_fd(),
                physical as libc::off_t,
            )
        };
        if start == libc::MAP_FAILED {
            return Err(Error::last_os_error());
        }
        let window = Window {
            start: NonNull::new(start.cast()).expect("a mapping is never at 0"),
            physical,
            bytes,
        };
        if start.addr() != wanted as usize {
            return Err(Error::other("the place for the shared memory is taken"));
        }
        let window = Arc::new(window);
        Ok(Self { driver, window })
    }

    /// Take a piece of this many words, filled with zeros.
    pub fn take(&self, words: usize) -> Result<Shared> {
        let mut piece = [0, (words * 4) as u32];
        self.driver.send(&TAKE, &mut piece)?;
        let offset = (piece[0] as usize).wrapping_sub(self.window.start.addr().get());
        if piece[0] == 0 || !offset.is_multiple_of(4) || offset + words * 4 > self.window.bytes {
            return Err(ErrorKind::OutOfMemory.into());
        }
        let shared = Shared {
            driver: self.driver.clone(),
            window: self.window.clone(),
            offset,
            words,
        };
        for i in 0..words {
            shared.set(i, 0);
        }
        Ok(shared)
    }
}

/// A piece of the shared memory.
pub struct Shared {
    driver: Arc<Driver>,
    window: Arc<Window>,
    offset: usize,
    words: usize,
}

impl Shared {
    /// The address by which the other processors know the piece.
    pub fn address(&self) -> u32 {
        self.window.physical + self.offset as u32
    }

    fn word(&self, i: usize) -> NonNull<u32> {
        assert!(i < self.words, "outside the piece");
        // SAFETY: `take` checked that the piece is inside the mapping.
        unsafe { self.window.start.add(self.offset / 4 + i) }
    }

    pub fn get(&self, i: usize) -> u32 {
        // SAFETY: The word is mapped. A processor may write it at any time.
        unsafe { self.word(i).read_volatile() }
    }

    pub fn set(&self, i: usize, value: u32) {
        // SAFETY: The word is mapped and belongs to this piece.
        unsafe { self.word(i).write_volatile(value) }
    }

    /// The first `N` words.
    pub fn read<const N: usize>(&self) -> [u32; N] {
        std::array::from_fn(|i| self.get(i))
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let address = self.window.start.addr().get() + self.offset;
        // Without this the piece stays taken until the next start of the TV.
        let _ = self.driver.order(&RETURN, address as u32);
    }
}
