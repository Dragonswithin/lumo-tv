// SPDX-License-Identifier: GPL-2.0-or-later
use crate::{
    Result,
    uio::{Device, Region},
};

static CODE: &[u8] = include_bytes!(env!("M60_CONTROLLER"));
const _: () = assert!(!CODE.is_empty() && CODE.len() <= 65536);

pub struct Controller {
    device: Device,
    regs: Region,
    sequence: u8,
}

impl Controller {
    pub fn start() -> Result<Self> {
        let device = Device::open("controller")?;
        let regs = device.map(0, 4096)?;
        if regs.byte(0x20) != 0 {
            return Err("refusing to replace a running controller");
        }
        regs.put_byte(0, 2);
        for &byte in CODE {
            regs.put_byte(3, byte);
        }
        regs.put_byte(0, 1);
        if regs.byte(0x20) != 1 || regs.byte(0x3f) != 0x4c {
            return Err("controller did not start");
        }
        Ok(Self {
            device,
            regs,
            sequence: 0,
        })
    }

    pub fn event(&mut self, timeout: i32) -> Result<Option<(u8, u8)>> {
        if !self.device.wait(timeout)? {
            return Ok(None);
        }
        let sequence = self.regs.byte(0x30);
        let command = self.regs.byte(0x31);
        let inverse = self.regs.byte(0x32);
        let source = self.regs.byte(0x33);
        let stable = self.regs.byte(0x30) == sequence;
        self.device.enable()?;
        if !stable || self.sequence == sequence || inverse != !command || !matches!(source, 1 | 2) {
            return Ok(None);
        }
        self.sequence = sequence;
        Ok(Some((source, command)))
    }
}
