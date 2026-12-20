// SPDX-License-Identifier: GPL-2.0-or-later
//! Mappings and event notifications from Linux uio_pdrv_genirq.
use crate::{Result, linux};
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::fd::AsRawFd,
};

pub struct Device(File);

impl Device {
    pub fn open(name: &str) -> Result<Self> {
        for id in 0..10 {
            let Ok(label) = fs::read_to_string(format!("/sys/class/uio/uio{id}/name")) else {
                continue;
            };
            if label.trim_end() == name {
                return File::options()
                    .read(true)
                    .write(true)
                    .open(format!("/dev/uio{id}"))
                    .map(Self)
                    .map_err(|_| "cannot open UIO descriptor");
            }
        }
        Err("missing named UIO device")
    }

    pub fn map(&self, index: usize, size: usize) -> Result<Region> {
        // SAFETY: The kernel checks the requested length against the named UIO
        // map. Each map is owned for the lifetime of its Region.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                self.0.as_raw_fd(),
                (index * 4096) as libc::off_t,
            )
        };
        if ptr == libc::MAP_FAILED || ptr.is_null() {
            return Err("UIO map failed");
        }
        Ok(Region {
            ptr: ptr.cast(),
            size,
        })
    }

    pub fn wait(&self, ms: i32) -> Result<bool> {
        if !linux::readable(self.0.as_raw_fd(), ms)? {
            return Ok(false);
        }
        if (&self.0).read(&mut [0; 4]).ok() != Some(4) {
            return Err("UIO event read failed");
        }
        Ok(true)
    }

    pub fn enable(&self) -> Result<()> {
        if (&self.0).write(&1u32.to_ne_bytes()).ok() != Some(4) {
            return Err("cannot arm UIO interrupt");
        }
        Ok(())
    }
}

pub struct Region {
    ptr: *mut u8,
    size: usize,
}

impl Region {
    #[cfg(test)]
    pub fn anonymous(size: usize) -> Self {
        // SAFETY: private, zero-initialized host test RAM. No device file.
        let ptr = unsafe {
            libc::mmap(std::ptr::null_mut(), size, libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0)
        };
        assert!(ptr != libc::MAP_FAILED && !ptr.is_null());
        Self { ptr: ptr.cast(), size }
    }

    fn word_ptr(&self, offset: usize) -> *mut u32 {
        assert!(offset.is_multiple_of(4) && offset <= self.size.saturating_sub(4));
        unsafe { self.ptr.add(offset).cast() }
    }

    pub fn word(&self, offset: usize) -> u32 {
        unsafe { self.word_ptr(offset).read_volatile() }
    }

    pub fn put_word(&self, offset: usize, value: u32) {
        unsafe {
            self.word_ptr(offset).write_volatile(value);
        }
    }

    // SAFETY: Use only for a private RAM buffer, never MMIO. The caller
    // must ensure that the display is not scanning this page.
    pub unsafe fn framebuffer(&mut self, offset: usize, count: usize) -> &mut [u32] {
        assert!(offset <= self.size && count <= (self.size - offset) / 4);
        unsafe { std::slice::from_raw_parts_mut(self.word_ptr(offset), count) }
    }

    /// # Safety
    /// The range must be shared RAM owned by this guest until publication.
    /// Never use this for MMIO or for an active device buffer.
    pub unsafe fn copy_to_ram(&mut self, offset: usize, data: &[u8]) {
        assert!(offset <= self.size && data.len() <= self.size - offset);
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), self.ptr.add(offset), data.len());
        }
    }

    pub fn byte(&self, offset: usize) -> u8 {
        assert!(offset < self.size);
        unsafe { self.ptr.add(offset).read_volatile() }
    }

    pub fn put_byte(&self, offset: usize, value: u8) {
        assert!(offset < self.size);
        unsafe { self.ptr.add(offset).write_volatile(value) }
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        unsafe {
            libc::munmap(self.ptr.cast(), self.size);
        }
    }
}
