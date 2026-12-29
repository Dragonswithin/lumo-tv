// SPDX-License-Identifier: GPL-2.0-or-later
//! The few registers of the main chip that no driver offers a call for.
//!
//! A driver maps the chip's registers into the program. Writing to a wrong address
//! can stop the TV or worse, so this module names every register that Lumo uses, and
//! no other address can be reached through it.
//!
//! The addresses are those of the main processor. The other two processors see the same
//! registers at `1500...` instead of `f500...`. For the main processor that is the
//! memory in which the other two work, and the driver maps it without a complaint.
use std::fs::{File, OpenOptions};
use std::io::{Error, Result};
use std::os::fd::AsRawFd;
use std::ptr::{NonNull, null_mut};

const DEVICE: &str = "/dev/hidtvreg";
const PAGE: usize = 4096;

/// A register of 8, 16 or 32 bits.
pub struct Register<T> {
    page: NonNull<u8>,
    at: NonNull<T>,
    _file: File,
}

// SAFETY: The mapping stays valid until the drop, whatever thread uses it, and each
// access is a single load or store.
unsafe impl<T: Send> Send for Register<T> {}
unsafe impl<T: Sync> Sync for Register<T> {}

/// Messages to the power controller about the amplifier. It reads the byte, acts and
/// clears it. See `amplifier`.
pub fn amplifier_orders() -> Result<Register<u8>> {
    // SAFETY: A shared byte cell of the controller, without a side effect on reading.
    unsafe { Register::map(0xf500_e8ba) }
}

/// 1 silences the optical socket.
pub fn optical_mute() -> Result<Register<u16>> {
    // SAFETY: Holds only this switch.
    unsafe { Register::map(0xf500_ee14) }
}

/// What the audio processor says about the sound that arrives, see `sound/doors.rs`. Its own
/// register 800a has the same in other bits, and its firmware answers from that one.
pub fn arriving() -> Result<Register<u32>> {
    // SAFETY: Only the hardware writes it. The firmware reads it at any time, without a word
    // to the hardware before or after, so reading changes nothing.
    unsafe { Register::map(0xf100_2010) }
}

/// The output for the Dolby Digital that the main processor hands on. The upper bit says that it
/// runs, see `Sound::hands_on_dolby`. It is on the page of `arriving`.
pub fn dolby_output() -> Result<Register<u32>> {
    // SAFETY: Only the firmware writes it, to start and stop this output. It is a plain word
    // that reading does not change.
    unsafe { Register::map(0xf100_2030) }
}

/// Where in memory the audio processor puts the next sound for the main processor, in units of
/// 16 bytes. Only the lab tool reads it, to see how fast the sound arrives.
pub fn next_sound() -> Result<Register<u32>> {
    // SAFETY: Only the hardware writes it. The firmware reads it at any time, without a word
    // to the hardware before or after, so reading changes nothing.
    unsafe { Register::map(0xf100_6118) }
}

/// Where the registers of the main chip begin. Below are memory and other devices.
const REGISTERS: u32 = 0xf000_0000;

impl<T: Copy> Register<T> {
    /// # Safety
    /// A register of this size must be at this address, and reading or writing it must
    /// have no effect on memory.
    unsafe fn map(address: u32) -> Result<Self> {
        assert!(address >= REGISTERS, "this is memory");
        let address = address as usize;
        let file = OpenOptions::new().read(true).write(true).open(DEVICE)?;
        // SAFETY: A new shared mapping of one page. The kernel chooses the place.
        let page = unsafe {
            libc::mmap(
                null_mut(),
                PAGE,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                (address & !(PAGE - 1)) as libc::off_t,
            )
        };
        if page == libc::MAP_FAILED {
            return Err(Error::last_os_error());
        }
        let page = NonNull::new(page.cast::<u8>()).expect("a mapping is never at 0");
        // SAFETY: The offset is within the page, and the address is a multiple of the
        // size of the register.
        let at = unsafe { page.add(address & (PAGE - 1)).cast() };
        Ok(Self {
            page,
            at,
            _file: file,
        })
    }

    pub fn read(&self) -> T {
        // SAFETY: The mapping lives as long as this value.
        unsafe { self.at.read_volatile() }
    }

    pub fn write(&self, value: T) {
        // SAFETY: The mapping lives as long as this value.
        unsafe { self.at.write_volatile(value) }
    }
}

impl<T> Drop for Register<T> {
    fn drop(&mut self) {
        // SAFETY: This is the mapping of `map`, and nothing uses it any more.
        unsafe { libc::munmap(self.page.as_ptr().cast(), PAGE) };
    }
}
