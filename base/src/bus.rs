// SPDX-License-Identifier: GPL-2.0-or-later
//! The I2C line with the frame converter, the amplifier and the light sensor.
//!
//! A chip on the line has an address and numbered registers. Each transfer writes or
//! reads some bytes from one register on and waits until they went over the line. A chip
//! that is busy may let one pass, so a transfer has a few attempts.
use crate::driver::{Driver, Request};
use crate::note;
use std::io::{Error, ErrorKind, Result};
use std::time::Duration;

const DEVICE: &str = "/dev/i2c-1";
const ATTEMPTS: usize = 3;
const PAUSE: Duration = Duration::from_millis(10);

/// One transfer, in the driver's form.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Transfer {
    chip: u8,
    register_length: u8,
    register: *const u8,
    length: u32,
    data: *mut u8,
}

// SAFETY: The driver copies these 14 bytes and checks both addresses in them. `transfer`
// gives it addresses that stay valid for the call.
const READ: Request<Transfer> = unsafe { Request::new(0xc00e_7b03) };
// SAFETY: As above. The driver only reads from `data`.
const WRITE: Request<Transfer> = unsafe { Request::new(0xc00e_7b04) };

/// The connection to the chips on the line.
pub struct Bus(Driver);

impl Bus {
    pub fn open() -> Result<Self> {
        Driver::open(DEVICE).map(Self)
    }

    /// Fill `data` from a register on.
    pub fn read(&self, chip: u8, register: u8, data: &mut [u8]) -> Result<()> {
        self.transfer(&READ, chip, &register, data.as_mut_ptr(), data.len())
    }

    /// Write `data` from a register on.
    pub fn write(&self, chip: u8, register: u8, data: &[u8]) -> Result<()> {
        self.transfer(
            &WRITE,
            chip,
            &register,
            data.as_ptr().cast_mut(),
            data.len(),
        )
    }

    fn transfer(
        &self,
        way: &Request<Transfer>,
        chip: u8,
        register: &u8,
        data: *mut u8,
        length: usize,
    ) -> Result<()> {
        let mut transfer = Transfer {
            chip,
            register_length: 1,
            register,
            length: length as u32,
            data,
        };
        let mut attempt = 1;
        let done = loop {
            match self.0.send(way, &mut transfer) {
                Err(_) if attempt < ATTEMPTS => {
                    attempt += 1;
                    std::thread::sleep(PAUSE);
                }
                done => break done?,
            }
        };
        if attempt > 1 {
            note!("chip {chip:02x} needed {attempt} attempts");
        }
        if done as usize != length {
            let text = format!("chip {chip:02x} took {done} of {length} bytes");
            return Err(Error::new(ErrorKind::UnexpectedEof, text));
        }
        Ok(())
    }
}
