// SPDX-License-Identifier: GPL-2.0-or-later
//! Memory in which the Cast library leaves the pictures of a film for the base.
//!
//! A film in 4K has three or four megabytes of them per second, and in its first seconds all four
//! processors of the TV are in use. Through the two sockets of `media`, the kernel and the player
//! copied every byte four times. Now the library writes a picture in here once, only its place goes
//! through the sockets, and the base takes it out.
//!
//! The memory is a ring behind one page for the word in which the base says how much of it is free
//! again. A place counts all bytes since the start and goes around at 2^32, which is a multiple of
//! the ring. A picture always lies in one piece. If there is no room for one, it goes through the
//! sockets as before, and nobody waits.
//!
//! The base makes the memory and hands its file down to the receiver, which may be in the hands of
//! somebody from the net. So the base believes nothing that it reads there: `take` checks the place
//! and copies the bytes before anybody looks at them. Its size is fixed, because a file that got
//! shorter would end the base at the next access. Linux 3.10 has no seals for files, but its
//! `ashmem` keeps the size that it had when somebody mapped it first.
use super::media::PICTURE;
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};

/// The number of its file in the receiver, after the socket of `media`.
pub const MEMORY: i32 = super::media::SOCKET + 1;
/// The ring. It holds the largest picture, or two seconds of a film in 4K with 30 Mbit/s.
const RING: usize = 8 * 1024 * 1024;
const _: () = assert!(RING.is_power_of_two() && RING > PICTURE);
/// The page in front of it.
const FRONT: usize = 4096;
const SIZE: usize = FRONT + RING;
/// Pictures begin at multiples of two lines of the cache, so that they never share one.
const STEP: usize = 64;

/// The device, and two of its questions: how large the memory is going to be, and how large it is.
#[cfg(target_arch = "arm")]
mod ashmem {
    pub const DEVICE: &str = "/dev/ashmem";
    pub const SET_SIZE: u32 = 0x4004_7703;
    pub const GET_SIZE: u32 = 0x7704;
}

#[derive(Debug)]
pub struct Memory {
    start: NonNull<u8>,
    /// For the side that writes: the next place, and the oldest one that is still in use.
    next: u32,
    oldest: u32,
}

// SAFETY: the mapping belongs to this value alone and stays where it is.
unsafe impl Send for Memory {}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: this is the whole mapping, and nobody borrows from it.
        unsafe { libc::munmap(self.start.as_ptr().cast(), SIZE) };
    }
}

impl Memory {
    /// New memory with its file, for the base.
    pub fn new() -> Result<(Self, File)> {
        let file = file()?;
        Ok((Self::map(file.as_fd())?, file))
    }

    /// The memory in this file. Anything else is an error, so `/dev/null` can stand for none.
    pub fn open(file: BorrowedFd) -> Result<Self> {
        if size(file)? != SIZE {
            return Err(ErrorKind::InvalidData.into());
        }
        Self::map(file)
    }

    fn map(file: BorrowedFd) -> Result<Self> {
        // SAFETY: a new mapping replaces nothing.
        let start = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                SIZE,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if start == libc::MAP_FAILED {
            return Err(Error::last_os_error());
        }
        Ok(Self {
            start: NonNull::new(start.cast()).expect("a mapping is never at 0"),
            next: 0,
            oldest: 0,
        })
    }

    /// Up to which place the base needs nothing any more.
    fn free(&self) -> &AtomicU32 {
        // SAFETY: the first word of the mapping. Both sides use it only like this.
        unsafe { AtomicU32::from_ptr(self.start.as_ptr().cast()) }
    }

    /// The first byte at this place in the ring.
    fn at(&self, place: u32) -> *mut u8 {
        // SAFETY: the rest is smaller than the ring, which follows the front.
        unsafe { self.start.as_ptr().add(FRONT + place as usize % RING) }
    }

    /// Write a picture, one part after the other, if there is room now. The answer is its place.
    pub fn put(&mut self, parts: &[&[u8]]) -> Option<u32> {
        let length = parts.iter().map(|part| part.len()).sum::<usize>();
        let free = self.free().load(Ordering::Acquire);
        // Believe the other side only as far as it makes sense.
        if free.wrapping_sub(self.oldest) <= self.next.wrapping_sub(self.oldest) {
            self.oldest = free;
        }
        let rest = |place: u32| RING - place as usize % RING;
        if self.oldest == self.next && rest(self.next) != RING {
            // Nothing is in use. The start of the ring is what the cache has most likely.
            self.next = self.next.wrapping_add(rest(self.next) as u32);
            self.oldest = self.next;
        }
        let room = length.checked_next_multiple_of(STEP)?;
        let skipped = match rest(self.next) {
            rest if rest < room => rest,
            _ => 0,
        };
        let used = self.next.wrapping_sub(self.oldest) as usize;
        if used.checked_add(skipped)?.checked_add(room)? > RING {
            return None;
        }
        let place = self.next.wrapping_add(skipped as u32);
        let mut to = self.at(place);
        for part in parts {
            // SAFETY: all parts together fit between this place and the end of the ring, and nobody
            // reads there before the place is on its way.
            unsafe {
                part.as_ptr().copy_to_nonoverlapping(to, part.len());
                to = to.add(part.len());
            }
        }
        self.next = place.wrapping_add(room as u32);
        Some(place)
    }

    /// The place behind everything so far.
    pub fn end(&self) -> u32 {
        self.next
    }

    /// A copy of what is at this place. That one is free again then, with all before it. Without a
    /// length only the others are.
    pub fn take(&self, place: u32, length: usize) -> Result<Vec<u8>> {
        if length > PICTURE || place as usize % RING + length > RING {
            return Err(ErrorKind::InvalidData.into());
        }
        // The decoder's queue wants whole words, so there will be some more.
        let mut data = Vec::with_capacity(length.next_multiple_of(4));
        // SAFETY: the bytes are inside of the ring, as checked. If somebody writes there meanwhile,
        // the picture is wrong and nothing else.
        unsafe {
            self.at(place)
                .copy_to_nonoverlapping(data.as_mut_ptr(), length);
            data.set_len(length);
        }
        let end = place.wrapping_add(length.next_multiple_of(STEP) as u32);
        self.free().store(end, Ordering::Release);
        Ok(data)
    }
}

#[cfg(target_arch = "arm")]
fn file() -> Result<File> {
    let file = File::options()
        .read(true)
        .write(true)
        .open(ashmem::DEVICE)?;
    // SAFETY: the kernel takes the size as a number.
    match unsafe { libc::ioctl(file.as_raw_fd(), ashmem::SET_SIZE as _, SIZE) } {
        0 => Ok(file),
        _ => Err(Error::last_os_error()),
    }
}

#[cfg(target_arch = "arm")]
fn size(file: BorrowedFd) -> Result<usize> {
    // SAFETY: a question without any argument.
    let size = unsafe { libc::ioctl(file.as_raw_fd(), ashmem::GET_SIZE as _) };
    usize::try_from(size).map_err(|_| Error::last_os_error())
}

/// The tests run on newer kernels without `ashmem`. Those have files with a seal.
#[cfg(not(target_arch = "arm"))]
fn file() -> Result<File> {
    use std::os::fd::FromRawFd;
    let seals = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
    let flags = libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING;
    // SAFETY: the kernel reads the name, and the new file belongs to nobody else.
    unsafe {
        let file = libc::memfd_create(c"lumo-pictures".as_ptr(), flags);
        if file < 0 {
            return Err(Error::last_os_error());
        }
        let file = File::from_raw_fd(file);
        file.set_len(SIZE as u64)?;
        match libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, seals) {
            0 => Ok(file),
            _ => Err(Error::last_os_error()),
        }
    }
}

#[cfg(not(target_arch = "arm"))]
fn size(file: BorrowedFd) -> Result<usize> {
    let file = File::from(file.try_clone_to_owned()?);
    Ok(file.metadata()?.len() as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn both() -> (Memory, Memory) {
        let (base, file) = Memory::new().unwrap();
        (Memory::open(file.as_fd()).unwrap(), base)
    }

    #[test]
    fn pictures_of_every_length_come_out_as_they_went_in() {
        let (mut library, base) = both();
        // Shortly before the count of the bytes goes around.
        library.next = (4 * RING as u32).wrapping_neg();
        library.oldest = library.next;
        base.free().store(library.next, Ordering::Relaxed);
        let bytes: Vec<_> = (0..1_u32 << 20).map(|i| (i % 251) as u8).collect();
        let mut waiting = VecDeque::<(u32, &[u8])>::new();
        let (mut length, mut refused, mut around) = (4, 0, 0);
        let mut last = library.next;
        for i in 0..1000 {
            length = length * 7 % 500_009;
            let picture = &bytes[i % 251..][..length];
            let (first, second) = picture.split_at(length / 3);
            match library.put(&[first, &[], second]) {
                Some(place) => {
                    around += u32::from(place < last);
                    last = place;
                    waiting.push_back((place, picture));
                }
                None => refused += 1,
            }
            // The base falls behind until the ring is full, and then catches up.
            while waiting.len() > i % 50 {
                let (place, picture) = waiting.pop_front().unwrap();
                assert!(base.take(place, picture.len()).unwrap() == picture, "{i}");
            }
        }
        assert!(
            (1..500).contains(&refused) && around == 1,
            "{refused} {around}"
        );
    }

    #[test]
    fn an_empty_ring_starts_again_at_its_beginning_and_takes_the_largest_picture() {
        let (mut library, base) = both();
        let picture = vec![7; PICTURE];
        for _ in 0..5 {
            let small = library.put(&[&[1; 100]]).unwrap();
            assert_eq!(small as usize % RING, 0);
            base.take(small, 100).unwrap();
            let large = library.put(&[&picture]).unwrap();
            assert_eq!(large as usize % RING, 0);
            assert!(library.put(&[&picture]).is_none(), "one at a time");
            assert!(base.take(large, PICTURE).unwrap() == picture);
        }
    }

    #[test]
    fn a_start_frees_what_got_lost_on_the_way() {
        let (mut library, base) = both();
        while library.put(&[&[0; 100_000]]).is_some() {}
        assert_eq!(base.take(library.end(), 0).unwrap(), []);
        assert_eq!(library.put(&[&[0; 100_000]]).unwrap() as usize % RING, 0);
    }

    #[test]
    fn nobody_can_make_the_base_read_outside_or_the_library_write_into_what_is_in_use() {
        let (mut library, base) = both();
        for (place, length) in [
            (0, PICTURE + 1),
            (0, usize::MAX),
            (RING as u32 - 4, 5),
            (u32::MAX, 2),
            (RING as u32 * 3 - 64, 65),
        ] {
            let error = base.take(place, length).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidData, "{place} {length}");
        }
        assert_eq!(library.put(&[&[1; 64]]), Some(0));
        for free in [65, 1 << 31, u32::MAX] {
            base.free().store(free, Ordering::Relaxed);
            assert_ne!(library.put(&[&[2; 64]]).unwrap() as usize % RING, 0);
        }
        assert_eq!(base.take(0, 64).unwrap(), [1; 64]);
    }

    #[test]
    fn only_a_file_of_this_size_counts_and_it_keeps_that() {
        let null = File::open("/dev/null").unwrap();
        assert!(Memory::open(null.as_fd()).is_err());
        let (_memory, file) = Memory::new().unwrap();
        assert!(file.set_len(0).is_err());
        assert!(Memory::open(file.as_fd()).is_ok());
    }
}
