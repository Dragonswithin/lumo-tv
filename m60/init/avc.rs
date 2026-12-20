// SPDX-License-Identifier: GPL-2.0-or-later
//! One unprivileged MP4 reader per film. The helper can only ask this
//! client for bounded byte ranges from the already selected edition.
//! No account data, file paths or URLs cross the media socket.
use crate::{
    Result, display,
    media::{FPS, RATE, Second, Timeline},
};
use std::{
    io::{Read, Write},
    ops::Range,
    os::{
        fd::OwnedFd,
        unix::{net::UnixStream, process::CommandExt},
    },
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const INVALID: &str = "Could not decode this MP4.";
const BLOCK: usize = 256 * 1024;
pub const MAX_BYTES: u64 = 32 * 1024 * 1024 * 1024;
const PAGE_LIMIT: usize = 20 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Hd,
    FullHd,
    Uhd,
}

impl Resolution {
    pub fn dimensions(self) -> (usize, usize) {
        match self {
            Self::Hd => (1280, 720),
            Self::FullHd => (1920, 1080),
            Self::Uhd => (3840, 2160),
        }
    }

    fn bytes(self) -> usize {
        let (width, height) = self.dimensions();
        width * height * 3 / 2
    }

    pub fn draw(self, frame: &[u8], pixels: &mut [u32]) -> Result<()> {
        if self == Self::Uhd
            || frame.len() != self.bytes()
            || pixels.len() != display::WIDTH * display::HEIGHT
        {
            return Err(INVALID);
        }
        #[cfg(target_arch = "arm")]
        {
            unsafe extern "C" {
                fn lumo_sdr(width: u32, src: *const u8, dest: *mut u32, first: u32, rows: u32);
            }
            let (width, height) = self.dimensions();
            let draw = |dest: &mut [u32], first: usize, rows: usize| {
                // SAFETY: Both formats have whole 16-pixel groups and paired
                // rows. The immutable packed planes cover the entire frame.
                // Each 1080p band writes exactly its own half of the display.
                // The 720p scaler always owns the full output page.
                unsafe {
                    lumo_sdr(
                        width as u32,
                        frame.as_ptr(),
                        dest.as_mut_ptr(),
                        first as u32,
                        rows as u32,
                    )
                };
            };
            if self == Self::FullHd {
                let (top, bottom) = pixels.split_at_mut(pixels.len() / 2);
                std::thread::scope(|scope| {
                    let other = std::thread::Builder::new()
                        .stack_size(64 * 1024)
                        .spawn_scoped(scope, || draw(bottom, height / 2, height / 2))
                        .map_err(|_| INVALID)?;
                    draw(top, 0, height / 2);
                    other.join().map_err(|_| INVALID)
                })
            } else {
                draw(pixels, 0, height);
                Ok(())
            }
        }
        #[cfg(not(target_arch = "arm"))]
        Err("ARM display required")
    }
}

pub struct Decoder {
    socket: UnixStream,
    child: Child,
    size: Resolution,
    file_bytes: u64,
    timeline: Timeline,
    audio_count: usize,
    next: Option<usize>,
}

fn word(socket: &mut impl Read) -> Result<usize> {
    let mut data = [0; 4];
    socket.read_exact(&mut data).map_err(|_| INVALID)?;
    Ok(u32::from_le_bytes(data) as usize)
}

fn range(socket: &mut impl Read, file_bytes: u64, size: Resolution) -> Result<Range<u64>> {
    let mut data = [0; 8];
    socket.read_exact(&mut data).map_err(|_| INVALID)?;
    let offset = u64::from_le_bytes(data);
    let length = word(socket)?;
    let end = offset.checked_add(length as u64).ok_or(INVALID)?;
    let limit = if size == Resolution::Uhd {
        4 * BLOCK
    } else {
        BLOCK
    };
    if !(1..=limit).contains(&length) || end > file_bytes {
        return Err(INVALID);
    }
    Ok(offset..end)
}

impl Decoder {
    pub fn open(size: Resolution, file_bytes: u64, timeline: Timeline, dual: bool) -> Result<Self> {
        if !(1..=MAX_BYTES).contains(&file_bytes) {
            return Err(INVALID);
        }
        Self::spawn(size, file_bytes, timeline, dual)
    }

    pub fn fragments() -> Result<Self> {
        Self::spawn(Resolution::Hd, 0, Timeline::CLIP, false)
    }

    fn spawn(size: Resolution, file_bytes: u64, timeline: Timeline, dual: bool) -> Result<Self> {
        let (socket, worker) = UnixStream::pair().map_err(|_| INVALID)?;
        let timeout = Some(Duration::from_secs(if file_bytes == 0 { 15 } else { 4 }));
        socket.set_write_timeout(timeout).map_err(|_| INVALID)?;
        socket.set_read_timeout(timeout).map_err(|_| INVALID)?;
        let child = Command::new("/decoder")
            .env_clear()
            .uid(65534)
            .gid(65534)
            .stdin(Stdio::from(OwnedFd::from(worker)))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| INVALID)?;
        let audio_count = if dual { 2 } else { 1 };
        let mut decoder = Self {
            next: None,
            audio_count,
            socket,
            child,
            size,
            file_bytes,
            timeline,
        };
        decoder
            .socket
            .write_all(&file_bytes.to_le_bytes())
            .map_err(|_| INVALID)?;
        for value in [size.dimensions().0, timeline.seconds(), audio_count] {
            decoder
                .socket
                .write_all(&(value as u32).to_le_bytes())
                .map_err(|_| INVALID)?;
        }
        Ok(decoder)
    }

    pub fn page(
        &mut self,
        second: usize,
        mut reuse: Vec<Vec<u8>>,
        active: impl Fn() -> bool,
        mut fetch: impl FnMut(Range<u64>) -> Result<Vec<u8>>,
    ) -> Result<Second> {
        if second >= self.timeline.seconds() {
            return Err(INVALID);
        }
        let streamed = self.file_bytes == 0;
        if streamed && self.next.is_some_and(|n| n != second) {
            *self = Self::fragments()?;
        }
        let start = Instant::now();
        let end = start + Duration::from_secs(if streamed { 25 } else { 12 });
        self.socket
            .write_all(&(second as u32).to_le_bytes())
            .map_err(|_| INVALID)?;
        let mut frames = Vec::with_capacity(FPS);
        let mut transferred = 0;
        let mut compressed = 0;
        let mut last_offset = 0;
        // A seek may include compressed bytes from one earlier GOP.
        // Bound both the number of round trips and the output allocations.
        for _ in 0..(FPS + 96) {
            if !active() || Instant::now() >= end {
                return Err(INVALID);
            }
            match word(&mut self.socket)? {
                1 => {
                    let span = range(
                        &mut self.socket,
                        if streamed {
                            PAGE_LIMIT as u64 + BLOCK as u64
                        } else {
                            self.file_bytes
                        },
                        self.size,
                    )?;
                    let len = (span.end - span.start) as usize;
                    last_offset = span.start;
                    if transferred + len > PAGE_LIMIT {
                        return Err(INVALID);
                    }
                    let data = fetch(span)?;
                    if data.len() > len || (!streamed && data.len() != len) {
                        return Err(INVALID);
                    }
                    transferred += data.len();
                    if streamed {
                        self.socket
                            .write_all(&(data.len() as u32).to_le_bytes())
                            .map_err(|_| INVALID)?;
                    }
                    self.socket.write_all(&data).map_err(|_| INVALID)?;
                }
                4 if self.size == Resolution::Uhd && frames.len() < FPS => {
                    let n = word(&mut self.socket)?;
                    if !(1..=crate::uhd::MAX_PACKET).contains(&n) || compressed + n > PAGE_LIMIT {
                        return Err(INVALID);
                    }
                    compressed += n;
                    let mut packet = reuse.pop().unwrap_or_default();
                    packet.resize(n, 0);
                    self.socket.read_exact(&mut packet).map_err(|_| INVALID)?;
                    frames.push(packet);
                }
                2 if self.size != Resolution::Uhd && frames.len() < FPS => {
                    let mut frame = reuse.pop().unwrap_or_else(|| vec![0; self.size.bytes()]);
                    if frame.len() != self.size.bytes() {
                        return Err(INVALID);
                    }
                    self.socket.read_exact(&mut frame).map_err(|_| INVALID)?;
                    frames.push(frame);
                }
                3 if frames.len() == FPS => {
                    let mut pcm = vec![0u8; RATE * 4 * self.audio_count];
                    self.socket.read_exact(&mut pcm).map_err(|_| INVALID)?;
                    let sound = pcm
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|p| u32::from_le_bytes(*p))
                        .collect();
                    println!(
                        "LUMO MP4 page {second} {transferred} {} ms last offset {last_offset}",
                        start.elapsed().as_millis()
                    );
                    self.next = Some(second + 1);
                    return Ok(Second { frames, sound });
                }
                _ => return Err(INVALID),
            }
        }
        Err(INVALID)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn range_must_fit_the_movie_and_the_network_block() {
        for (start, len, valid) in [
            (0, 1, true),
            (1, BLOCK, true),
            (0, 0, false),
            (0, BLOCK + 1, false),
            (1_000_000, 1, false),
            (u64::MAX, 1, false),
        ] {
            let data = [&start.to_le_bytes()[..], &(len as u32).to_le_bytes()].concat();
            assert_eq!(
                range(&mut &data[..], 1_000_000, Resolution::FullHd).is_ok(),
                valid
            );
        }
        assert!(range(&mut &[0_u8; 7][..], 1024, Resolution::Uhd).is_err());
        for len in [4 * BLOCK, 4 * BLOCK + 1] {
            let data = [&0u64.to_le_bytes()[..], &(len as u32).to_le_bytes()].concat();
            assert_eq!(
                range(&mut &data[..], len as u64, Resolution::Uhd).is_ok(),
                len == 4 * BLOCK
            );
            assert!(range(&mut &data[..], len as u64, Resolution::Hd).is_err());
        }
        let offset = (1u64 << 32) + 64;
        let request = [&offset.to_le_bytes()[..], &1024_u32.to_le_bytes()].concat();
        assert_eq!(
            range(&mut &request[..], offset + 1024, Resolution::Uhd),
            Ok(offset..offset + 1024)
        );
        assert!(range(&mut &request[..], offset + 1023, Resolution::Uhd).is_err());
    }
    #[test]
    fn only_whole_hd_frames_fit_the_display() {
        for (size, bytes) in [(Resolution::Hd, 1_382_400), (Resolution::FullHd, 3_110_400)] {
            let mut page = vec![0; display::WIDTH * display::HEIGHT];
            assert_eq!(size.bytes(), bytes);
            assert!(size.draw(&[0; 4], &mut page).is_err());
            assert!(size.draw(&vec![0; bytes], &mut page[1..]).is_err());
        }
    }
}
