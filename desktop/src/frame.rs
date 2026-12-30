// SPDX-License-Identifier: GPL-2.0-or-later
//! What both sides of a picture agree on: one file of 1920x1080 pixels, A8R8G8B8 in local
//! byte order, and the rectangles that changed. `layer` writes it, `channel` reads it.
use crate::{HEIGHT, WIDTH};

pub const FRAME_BYTES: usize = (WIDTH * HEIGHT * 4) as usize;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
