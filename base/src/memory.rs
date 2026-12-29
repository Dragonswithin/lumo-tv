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

/// Check both addresses supplied by the driver and descriptors supplied by the
/// processor before using them as offsets into a mapping. The TV has 32-bit
/// pointers. Neither subtraction nor the end of the piece may wrap.
fn piece_offset(base: usize, bytes: usize, address: usize, length: usize) -> Option<usize> {
    let offset = address.checked_sub(base)?;
    (base.is_multiple_of(4)
        && address != 0
        && address.is_multiple_of(4)
        && length != 0
        && offset <= bytes.checked_sub(length)?
        && address.checked_add(length - 1).is_some())
    .then_some(offset)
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
    /// Where the kernel sees the same memory. Another driver that shares it asks for that.
    kernel: u32,
}

impl Memory {
    pub fn open(driver: Arc<Driver>) -> Result<Self> {
        let mut place = [0; 5];
        driver.send(&PLACE, &mut place)?;
        let [_, physical, wanted, bytes, kernel] = place;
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
        Ok(Self {
            driver,
            window,
            kernel,
        })
    }

    /// The whole memory for another driver: its physical address and the one in the kernel.
    pub(crate) fn pool(&self) -> [u32; 2] {
        [self.window.physical, self.kernel]
    }

    /// The address returned by Thal_AVStream_AudioNew belongs to the audio processor.
    /// Thal_AVStream_AudioFree takes it back. Never return it to the Linux allocator.
    pub(crate) fn audio_descriptor(&self, address: u32) -> Result<Shared> {
        self.lent(address, 5)
    }

    /// Words at an address that a processor has named, or that `Shared::retain` left to one.
    /// They stay taken after the drop.
    pub(crate) fn lent(&self, address: u32, words: usize) -> Result<Shared> {
        let offset = piece_offset(
            self.window.physical as usize,
            self.window.bytes,
            address as usize,
            words.checked_mul(4).ok_or(ErrorKind::InvalidData)?,
        )
        .ok_or(ErrorKind::InvalidData)?;
        Ok(Shared {
            driver: None,
            window: self.window.clone(),
            offset,
            words,
        })
    }

    /// Take a piece of this many words, filled with zeros.
    pub fn take(&self, words: usize) -> Result<Shared> {
        let bytes = words
            .checked_mul(4)
            .filter(|&n| n != 0 && n <= self.window.bytes)
            .ok_or(ErrorKind::OutOfMemory)?;
        let mut piece = [0, u32::try_from(bytes).map_err(|_| ErrorKind::OutOfMemory)?];
        self.driver.send(&TAKE, &mut piece)?;
        let offset = piece_offset(
            self.window.start.addr().get(),
            self.window.bytes,
            piece[0] as usize,
            bytes,
        )
        .ok_or(ErrorKind::OutOfMemory)?;
        let shared = Shared {
            driver: Some(self.driver.clone()),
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
    driver: Option<Arc<Driver>>,
    window: Arc<Window>,
    offset: usize,
    words: usize,
}

impl Shared {
    /// Give this reservation to a driver or processor that uses it until the
    /// TV restarts. Drop our handles but do not give the bytes back to Linux.
    pub(crate) fn retain(mut self) {
        self.driver = None;
    }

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

    /// A piece of this computer's memory, with an address as on the TV.
    #[cfg(test)]
    pub(crate) fn blank(words: usize) -> Self {
        let bytes = words * 4;
        // SAFETY: a new mapping of nothing replaces nothing.
        let start = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                bytes,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        assert_ne!(start, libc::MAP_FAILED);
        let window = Window {
            start: NonNull::new(start.cast()).expect("a mapping is never at 0"),
            physical: 0x0ea0_0000,
            bytes,
        };
        Self {
            driver: None,
            window: Arc::new(window),
            offset: 0,
            words,
        }
    }

    /// The same piece once more, for a test that plays the other processor.
    #[cfg(test)]
    pub(crate) fn again(&self) -> Self {
        Self {
            driver: None,
            window: self.window.clone(),
            ..*self
        }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let address = self.window.start.addr().get() + self.offset;
        // Without this the piece stays taken until the next start of the TV.
        if let Some(driver) = &self.driver {
            let _ = driver.order(&RETURN, address as u32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_descriptor_has_to_fit_entirely_in_the_mapping() {
        assert_eq!(piece_offset(4096, 24, 4100, 20), Some(4));
        assert_eq!(piece_offset(4097, 24, 4100, 20), None);
        for (at, size) in [(4092, 20), (4098, 20), (4104, 20), (4096, 28), (4096, 0)] {
            assert_eq!(piece_offset(4096, 24, at, size), None);
        }
        assert_eq!(piece_offset(usize::MAX - 7, 24, usize::MAX - 3, 20), None);
    }
}
