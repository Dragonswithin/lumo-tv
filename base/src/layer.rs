// SPDX-License-Identifier: GPL-2.0-or-later
//! The screen layer that Lumo draws on.
//!
//! The picture processor lays this layer over the video. The driver shows any piece of
//! the screen memory in it. `Layer` uses two whole frames there: it writes into the
//! hidden one and then exchanges them between two pictures of the panel, so nobody sees a
//! half-drawn one. To write is slow. So a program draws on a `Canvas` in ordinary memory,
//! and `Frames` writes only what a frame does not have yet.
//!
//! The layer has its own line to the frame converter. Before the driver stops or changes
//! what goes over it, the converter must stop showing it. The driver has no way to the
//! converter, so it asks a program: `Changes` waits for that. One thread must serve it
//! for as long as anything uses the layer.
use crate::canvas::Canvas;
use crate::driver::{Driver, Request};
use crate::frames::{FRAME, Frames};
use crate::{HEIGHT, WIDTH};
use std::io::Result;
use std::os::fd::AsFd;

const DEVICE: &str = "/dev/hidtv2dge";
/// The number of the layer for menus. Its picture goes to the converter on a line of
/// its own.
const LAYER: u32 = 2;
/// Where the screen memory begins for the chips.
const MEMORY: u32 = 0x2570_0000;
const DEPTH: u32 = 32;
const ROW: u32 = WIDTH as u32 * 4;
/// Exchange the frames between two pictures of the panel.
const IN_STEP: u32 = 1;

// SAFETY: The driver reads 64 bytes. The one address among them, where this program
// sees the frame, is 0. The driver only stores it.
const DESCRIBE: Request<[u32; 16]> = unsafe { Request::new(0x4631) };
// SAFETY: The driver reads 8 bytes.
const SHOW: Request<[u32; 2]> = unsafe { Request::new(0x4632) };
// SAFETY: The driver reads 32 bytes.
const EXCHANGE: Request<[u32; 8]> = unsafe { Request::new(0x4633) };
// SAFETY: The driver reads and writes 20 bytes.
const CHANGE: Request<[u32; 5]> = unsafe { Request::new(0xf010) };
// SAFETY: The driver reads and writes 8 bytes.
const CONFIRM: Request<[u32; 2]> = unsafe { Request::new(0xf011) };

/// The screen layer with its two frames.
pub struct Layer {
    driver: Driver,
    frames: Frames,
}

impl Layer {
    /// Take the layer. It stays hidden until `show`.
    pub fn open() -> Result<Self> {
        let driver = Driver::open(DEVICE)?;
        let frames = Frames::new(driver.as_fd().try_clone_to_owned()?.into())?;
        let layer = Self { driver, frames };
        // The driver refuses to exchange the frames of a layer without a form.
        layer.describe()?;
        Ok(layer)
    }

    /// Bring a canvas to the screen. If it has changed, this waits until the panel has
    /// taken the new picture, up to 17 ms, and returns true. If not, the hidden frame gets
    /// what it misses, and the next picture has less to write.
    pub fn update(&mut self, canvas: &mut Canvas) -> Result<bool> {
        let Some(hidden) = self.frames.prepare(canvas) else {
            return Ok(false);
        };
        self.exchange(hidden)?;
        Ok(true)
    }

    /// Show the hidden frame from the next picture of the panel on.
    fn exchange(&mut self, hidden: usize) -> Result<()> {
        let place = MEMORY + (hidden * FRAME) as u32;
        let (width, height) = (WIDTH as u32, HEIGHT as u32);
        let mut frame = [LAYER, place, IN_STEP, width, height, DEPTH, ROW, place];
        self.driver.send(&EXCHANGE, &mut frame)?;
        self.frames.shown = hidden;
        Ok(())
    }

    /// Tell the driver the form of the layer's frames.
    fn describe(&self) -> Result<()> {
        let place = MEMORY + (self.frames.shown * FRAME) as u32;
        let (width, height) = (WIDTH as u32, HEIGHT as u32);
        let mut form = [0; 16];
        form[..7].copy_from_slice(&[LAYER, 0, place, ROW, DEPTH, width, height]);
        form[9] = u32::MAX;
        form[14] = place;
        self.driver.send(&DESCRIBE, &mut form).map(drop)
    }

    /// Show the layer or hide it.
    pub fn show(&self, on: bool) -> Result<()> {
        self.driver.send(&SHOW, &mut [LAYER, on.into()]).map(drop)
    }
}

/// What the converter must know about the layer's line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    /// Whether to show what comes over the line, if that changes.
    pub visible: Option<bool>,
    /// Whether the line has another resolution than before.
    pub form: bool,
}

/// The driver's questions about the layer's line.
pub struct Changes(Driver);

impl Changes {
    pub fn open() -> Result<Self> {
        Driver::open(DEVICE).map(Self)
    }

    /// Wait for the next change. The caller passes it on to the converter and then
    /// calls `confirm`.
    pub fn wait(&self) -> Result<Change> {
        let mut words = [u32::MAX, 0, 0, 0, 0];
        self.0.send(&CHANGE, &mut words)?;
        Ok(Change::from_driver(words))
    }

    pub fn confirm(&self, change: Change) -> Result<()> {
        let Some(visible) = change.visible else {
            return Ok(());
        };
        let mut words = [MUTE, (!visible).into()];
        self.0.send(&CONFIRM, &mut words).map(drop)
    }
}

/// The parts of a change: hide or show the line, its resolution and its timing.
const MUTE: u32 = 1;
const RESOLUTION: u32 = 2;
const TIMING: u32 = 4;

impl Change {
    /// The driver's words are flags, whether to hide the line, width, height, timing.
    fn from_driver([flags, hidden, ..]: [u32; 5]) -> Self {
        Self {
            visible: (flags & MUTE != 0).then_some(hidden == 0),
            form: flags & (RESOLUTION | TIMING) != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_flagged_parts_of_a_change_count() {
        let change = |flags, hidden| Change::from_driver([flags, hidden, 1920, 1080, 0]);
        let expected = |visible, form| Change { visible, form };
        assert_eq!(change(7, 1), expected(Some(false), true));
        assert_eq!(change(1, 0), expected(Some(true), false));
        assert_eq!(change(6, 1), expected(None, true));
        assert_eq!(change(0, 1), expected(None, false));
    }
}
