// SPDX-License-Identifier: GPL-2.0-or-later
//! Opens the TV's drivers and sends them requests.
//!
//! The locked system has a driver for every chip, each behind a file in `/dev`. A
//! program sends numbered requests (`ioctl`). Each request reads and writes one
//! structure of a fixed size, or takes one plain number. `Request` and `Order` tie a
//! request to what it uses where its number is defined, so that all other code can send
//! it without `unsafe`.
//!
//! This module owns nothing but the open file. A request can block for as long as the
//! driver needs. It ends with `Interrupted` if a signal arrives, and the caller decides
//! whether that request can be repeated.
use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Result};
use std::marker::PhantomData;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::os::unix::fs::OpenOptionsExt;

/// What the drivers return instead of `EINTR` when a signal interrupts a request.
const RESTART: i32 = 512;

/// The number of a driver's request, and the structure that it reads and writes.
pub struct Request<T> {
    number: u32,
    content: PhantomData<T>,
}

impl<T: Copy> Request<T> {
    /// # Safety
    ///
    /// For this number, the driver must read and write no more than one `T`, must leave
    /// a valid `T` behind and must not keep its address. If a `T` holds addresses, they
    /// must be ones that the driver can check by itself.
    pub const unsafe fn new(number: u32) -> Self {
        Self {
            number,
            content: PhantomData,
        }
    }
}

/// The number of a driver's request that takes one plain number.
pub struct Order(u32);

impl Order {
    /// # Safety
    ///
    /// The driver must not use the number as an address of this program's memory,
    /// except for one that it checks by itself.
    pub const unsafe fn new(number: u32) -> Self {
        Self(number)
    }
}

/// One open driver.
pub struct Driver {
    path: &'static str,
    file: File,
}

impl Driver {
    /// Open the driver at `path` for reading and writing. A request with nothing to
    /// read waits.
    pub fn open(path: &'static str) -> Result<Self> {
        Self::open_with(path, 0)
    }

    /// Like `open`, but a request with nothing to read ends with `WouldBlock`.
    pub fn open_without_waiting(path: &'static str) -> Result<Self> {
        Self::open_with(path, libc::O_NONBLOCK)
    }

    fn open_with(path: &'static str, flags: i32) -> Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).custom_flags(flags);
        match options.open(path) {
            Ok(file) => Ok(Self { path, file }),
            Err(error) => Err(Error::new(error.kind(), format!("{path}: {error}"))),
        }
    }

    /// Send a request. The driver's answer replaces `value`.
    pub fn send<T: Copy>(&self, request: &Request<T>, value: &mut T) -> Result<i32> {
        let address = std::ptr::from_mut(value);
        // SAFETY: `Request::new` promises that the driver uses nothing but this `T`.
        let done = unsafe { libc::ioctl(self.file.as_raw_fd(), request.number as _, address) };
        self.result(request.number, done)
    }

    /// Send a request that takes a number.
    pub fn order(&self, order: &Order, value: u32) -> Result<i32> {
        // SAFETY: `Order::new` promises that the driver only takes a number.
        let done = unsafe { libc::ioctl(self.file.as_raw_fd(), order.0 as _, value) };
        self.result(order.0, done)
    }

    /// The errors keep their kind and name the driver and the request.
    fn result(&self, number: u32, done: i32) -> Result<i32> {
        if done >= 0 {
            return Ok(done);
        }
        // The system reports its own errors as -1. A driver can also return numbers far
        // below that, which come through unchanged and say nothing about the last error.
        if done != -1 {
            let text = format!("{} {number:08x}: the driver's own error {done}", self.path);
            return Err(Error::other(text));
        }
        let error = Error::last_os_error();
        if error.raw_os_error() == Some(RESTART) {
            return Err(ErrorKind::Interrupted.into());
        }
        let text = format!("{} {number:08x}: {error}", self.path);
        Err(Error::new(error.kind(), text))
    }
}

impl AsFd for Driver {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}
