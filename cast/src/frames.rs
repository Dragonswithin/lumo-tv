// SPDX-License-Identifier: GPL-2.0-or-later
//! The frames that Google's receiver draws, for the two sides that need to agree on them.
//!
//! In the receiver, `directfb` hands their places to the graphics chip and says which one is
//! finished. `screen` runs in a process of its own and shows it. One message is one byte with the
//! number of the frame. The answer is one byte, too: `SHOWN`, or anything else if that failed. It
//! comes when the picture is on the screen, so the receiver never draws faster than the TV shows. It
//! comes later if nobody sees the picture.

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

/// Width and height of a sample, separate from the number of samples in
/// memory. The receiver and the screen must agree on the visible aspect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "the launcher without video uses only the page constants"
)]
pub struct Aspect(pub u16, pub u16);

#[allow(
    dead_code,
    reason = "the receiver and screen need different dimensions"
)]
impl Aspect {
    pub const SQUARE: Self = Self(1, 1);

    pub fn new(width: usize, height: usize, num: i32, den: i32) -> Self {
        // Extended_SAR carries two positive 16-bit values. Ignore invalid
        // metadata, including ratios that cannot show even one whole pixel
        // on the shorter axis. Products need 64 bits on the TV.
        let (Ok(n), Ok(d)) = (u16::try_from(num), u16::try_from(den)) else {
            return Self::SQUARE;
        };
        let x = width as u64 * u64::from(n);
        let y = height as u64 * u64::from(d);
        if n == d || n == 0 || d == 0 || x * u64::from(HEIGHT) < y || y * u64::from(WIDTH) < x {
            Self::SQUARE
        } else {
            Self(n, d)
        }
    }

    /// Fit before rounding so that small or unusual coded sizes do not
    /// introduce a second rounding error when enlarged to the full screen.
    pub fn fit(self, width: usize, height: usize) -> (usize, usize) {
        let (w, h) = (u64::from(WIDTH), u64::from(HEIGHT));
        let x = width as u64 * u64::from(self.0);
        let y = height as u64 * u64::from(self.1);
        if x * h > y * w {
            (w as usize, ((y * w + x / 2) / x).max(1) as usize)
        } else {
            (((x * h + y / 2) / y).max(1) as usize, h as usize)
        }
    }

    /// The size that a picture with square dots would have for the same shape. The height stays.
    /// Where the width would grow beyond the page and beyond what it is now, both get smaller.
    pub fn natural(self, [width, height]: [u16; 2]) -> [u16; 2] {
        let most = u64::from(width).max(WIDTH.into());
        let x = u64::from(width) * u64::from(self.0);
        let y = u64::from(height) * u64::from(self.1);
        let adjusted = (x + u64::from(self.1) / 2) / u64::from(self.1);
        if adjusted > most {
            [most as u16, ((y * most + x / 2) / x).max(1) as u16]
        } else {
            [adjusted.max(1) as u16, height]
        }
    }
}
