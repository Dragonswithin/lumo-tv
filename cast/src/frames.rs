// SPDX-License-Identifier: GPL-2.0-or-later
//! The frames that Google's receiver draws, for the two sides that need to agree on them.
//!
//! In the receiver, `directfb` hands their places to the graphics chip and says which one is
//! finished. `screen` runs in a process of its own and shows it. One message is one byte with the
//! number of the frame. The answer is one byte, too: `SHOWN`, or anything else if that failed. It
//! comes when the picture is on the screen, so the receiver never draws faster than the TV shows.

pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;
/// Four bytes for each pixel: blue, green, red and how much it covers.
pub const ROW: u32 = WIDTH * 4;
/// The graphics chip wants whole pages of 4096 bytes, and this is a multiple.
pub const FRAME: u32 = ROW * HEIGHT;
/// One is on the screen, one waits for it, and the chip draws the third.
pub const COUNT: u32 = 3;
/// Where the screen memory begins for the chips. The graphics chip may use 226 MB from here on.
pub const MEMORY: u32 = 0x2570_0000;
/// Lumo's menu has the first 16 MB. These frames leave room in between, in case it needs more.
pub const OFFSET: u32 = 0x0200_0000;
/// The number of the receiver's connection to `screen`.
#[allow(dead_code, reason = "each side needs only a part of this file")]
pub const SCREEN: i32 = 4;
pub const SHOWN: u8 = 0;
