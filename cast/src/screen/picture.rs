// SPDX-License-Identifier: GPL-2.0-or-later
//! Writes the page on the layer into a file, when the launcher of the streaming apps asks for it, so
//! that somebody who cannot see the TV can see the page. The receiver never asks.
//!
//! Only one of the layer's three frames is read, the one that was shown last, and only there is
//! anything of a page. A film is in the decoder's queue, which is other memory, and nothing here
//! reaches it. So the picture has no film in it, protected or not.
//!
//! The file is a PPM picture of 1920 x 1080, written over the one before. What the page does not
//! cover is black.
use crate::frames::{COUNT, FRAME, HEIGHT, OFFSET, WIDTH};
use std::fs::File;
use std::io::{Error, Result, Seek, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;

/// `page` is the place of the frame in the screen memory, as `Page::offset` gives it.
pub(super) fn write(device: &File, page: u32, mut to: &File) -> Result<()> {
    let mut frame = vec![0; FRAME as usize];
    if device.read_exact_at(&mut frame, page.into()).is_err() {
        map(device, page, &mut frame)?;
    }
    to.set_len(0)?;
    to.rewind()?;
    to.write_all(&ppm(&frame))
}

/// The frame through a mapping, as `lumo-base` reaches its own frames: from the start of the screen
/// memory on.
fn map(device: &File, page: u32, frame: &mut [u8]) -> Result<()> {
    let length = (OFFSET + COUNT * FRAME) as usize;
    let from = page as usize;
    if from.checked_add(frame.len()).is_none_or(|end| end > length) {
        return Err(Error::from_raw_os_error(libc::EINVAL));
    }
    // SAFETY: a new mapping at a place that the kernel chooses, only to read.
    let start = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            length,
            libc::PROT_READ,
            libc::MAP_SHARED,
            device.as_raw_fd(),
            0,
        )
    };
    if start == libc::MAP_FAILED {
        return Err(Error::last_os_error());
    }
    // SAFETY: the range was checked, and the mapping and `frame` are apart.
    unsafe {
        std::ptr::copy_nonoverlapping(
            start.cast::<u8>().add(from),
            frame.as_mut_ptr(),
            frame.len(),
        );
        libc::munmap(start, length);
    }
    Ok(())
}

/// Blue, green, red and how much it covers, four bytes for each pixel, to the file's red, green
/// and blue. The colours already count what they cover.
fn ppm(frame: &[u8]) -> Vec<u8> {
    let mut file = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    file.reserve(frame.len() / 4 * 3);
    let (pixels, _) = frame.as_chunks::<4>();
    for &[blue, green, red, _] in pixels {
        file.extend([red, green, blue]);
    }
    file
}
