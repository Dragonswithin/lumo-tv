// SPDX-License-Identifier: GPL-2.0-or-later
//! Two ARGB8888 pages on the SX7A model's 1080p plane. All modes and
//! control bits are model assumptions. Never use these on a physical TV.
use crate::{
    Result,
    uio::{Device, Region},
};
use std::sync::atomic::{Ordering, fence};

pub const WIDTH: usize = 1920;
pub const HEIGHT: usize = 1080;
const PIXELS: usize = WIDTH * HEIGHT;
const BYTES: usize = PIXELS * 4;
const BASE: usize = 0x25700000;
const BLEND: usize = 0x80c;
const PLANE: u32 = 1 << 2;
const REQUEST: u32 = 1 << 8;
const FORMAT: u32 = 0x800017;

pub struct Display {
    device: Device,
    plane: Region,
    blend: Region,
    pages: Region,
    next: usize,
}

impl Display {
    pub fn start() -> Result<Self> {
        let device = Device::open("osd")?;
        let plane = device.map(0, 4096)?;
        let timing = device.map(1, 4096)?;
        let blend = device.map(2, 4096)?;
        let pages = device.map(3, 2 * BYTES)?;
        for (reg, value) in [
            (0x34, 2200),
            (0x38, 1125),
            (0x3c, WIDTH as u32),
            (0x40, HEIGHT as u32),
        ] {
            timing.put_word(reg, value);
        }
        blend.put_word(BLEND, PLANE << 16);
        blend.put_word(BLEND, 0);
        for (reg, value) in [
            (0, 0x07800000),
            (4, 0x04380000),
            (0x50, 0x07800000),
            (0x54, 0x04380000),
            (0x30, 0x07800438),
            (0x10, 0x01e001e0),
            (0x48, 0x01e001e0),
        ] {
            plane.put_word(reg, value);
        }
        Ok(Self {
            device,
            plane,
            blend,
            pages,
            next: 0,
        })
    }

    pub fn draw(&mut self, render: impl FnOnce(&mut [u32])) -> Result<()> {
        // Only a successfully latched frame changes next. A bounded
        // timeout returns an error before reusing an ambiguous page.
        let offset = self.next * BYTES;
        render(unsafe { self.pages.framebuffer(offset, PIXELS) });
        fence(Ordering::SeqCst);
        let addr = ((BASE + offset) >> 4) as u32;
        self.plane.put_word(8, 0xc0000000 | addr);
        self.plane.put_word(0x58, addr);
        self.plane.put_word(0x20, FORMAT | REQUEST);
        self.blend.put_word(BLEND, PLANE << 8);
        for _ in 0..3 {
            let signaled = self.device.wait(300)?;
            self.blend.put_word(BLEND, PLANE << 16);
            self.blend.put_word(BLEND, 0);
            if !signaled {
                return Err("display interrupt timeout");
            }
            self.device.enable()?;
            if self.plane.word(0x20) & REQUEST == 0 {
                self.next ^= 1;
                return Ok(());
            }
            self.blend.put_word(BLEND, PLANE << 8);
        }
        Err("display latch timeout")
    }
}
