// SPDX-License-Identifier: GPL-2.0-or-later
//! One owner of the SX7A model's interrupt-driven I²C FIFO. There is
//! deliberately no address scan, register console or physical adapter.
use crate::{
    Result,
    uio::{Device, Region},
};
use std::rc::Rc;

const CONTROL: usize = 0x80;
const ADDRESS: usize = 0x84;
const DATA: usize = 0x88;
const STATUS: usize = 0x8c;
const RECEIVE: usize = 0xac;
const FIFO: usize = 32;
const ENABLE: u8 = 1;
const START: u8 = 2;
const STOP: u8 = 4;
const NEXT: u8 = 8;
const DONE: u8 = 1;
const ENDED: u8 = 2;
const NACK: u8 = 4;

pub struct Bus {
    device: Device,
    regs: Region,
}

#[derive(Clone, Copy)]
pub enum Target {
    Amplifier = 0x1b,
    Converter = 0x36,
}

impl Bus {
    // The converter and amplifier share the worker's one UIO mapping.
    // Rc keeps both clients on that thread. Each transfer runs to STOP.
    pub fn open() -> Result<Rc<Self>> {
        let device = Device::open("i2c-1")?;
        let regs = device.map(0, 4096)?;
        regs.put_byte(CONTROL, 0);
        device.enable()?;
        Ok(Rc::new(Self { device, regs }))
    }

    fn step(&self, command: u8) -> Result<()> {
        self.regs.put_byte(CONTROL, ENABLE | command);
        if !self.device.wait(150)? {
            return Err("I2C interrupt timeout");
        }
        let status = self.regs.byte(STATUS) & 15;
        self.regs.put_byte(STATUS, status);
        self.device.enable()?;
        if status & NACK != 0 {
            return Err("I2C request declined");
        }
        if status != if command == STOP { ENDED } else { DONE } {
            return Err("unexpected I2C completion");
        }
        Ok(())
    }

    /// Write a command or write the sub-address and issue a repeated
    /// START to read the response. No STOP between the two directions.
    pub fn transfer(&self, target: Target, tx: &[u8], rx: &mut [u8]) -> Result<()> {
        if tx.is_empty() {
            return Err("empty I2C command");
        }
        let result = self.transaction(target, tx, rx);
        if result.is_err() {
            // Discard the failed FIFO transaction before changing clients.
            self.regs.put_byte(CONTROL, 0);
        }
        result
    }

    fn transaction(&self, target: Target, tx: &[u8], rx: &mut [u8]) -> Result<()> {
        let wire = (target as u8) << 1;
        self.regs.put_byte(ADDRESS, wire);
        for (index, part) in tx.chunks(FIFO).enumerate() {
            for &byte in part {
                self.regs.put_byte(DATA, byte);
            }
            self.step(if index == 0 { START } else { NEXT })?;
        }
        if !rx.is_empty() {
            self.regs.put_byte(ADDRESS, wire | 1);
            for (index, part) in rx.chunks_mut(FIFO).enumerate() {
                self.regs.put_byte(RECEIVE, part.len() as u8);
                self.step(if index == 0 { START } else { NEXT })?;
                for byte in part {
                    *byte = self.regs.byte(DATA);
                }
            }
        }
        self.step(STOP)
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        self.regs.put_byte(CONTROL, 0);
    }
}
