// SPDX-License-Identifier: GPL-2.0-or-later
//! A view of one song on a pinned, read-only file. Skip pictures,
//! lyrics and other tags by offset. Even a large cover costs only a
//! block header. Only the short format header and actual sound remain.
use super::{Music, bad};
use crate::library::File;
use std::io::{Read, Result, Seek, SeekFrom};
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use symphonia::core::io::MediaSource;

// A metadata block needs one read from a removable drive. Bound both
// the number of those reads and the search for an audio payload.
const BLOCKS: usize = 128;

pub(super) struct Input {
    file: Box<dyn File + Sync>,
    head: Vec<u8>,
    body: Range<u64>,
    at: u64,
    // A damaged stream can make a demuxer search for the next sync
    // word across the entire disk. Share the reader's time limit.
    pub(super) until: Arc<Mutex<Instant>>,
}

fn bytes<const N: usize>(file: &mut dyn File, at: u64) -> Result<[u8; N]> {
    let mut data = [0; N];
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut data)?;
    Ok(data)
}

// Some libraries put an ID3 tag even before a native FLAC or ADTS header.
// Keep the first bytes after it so probing does not cost another range.
fn untagged<const N: usize>(file: &mut dyn File, end: u64) -> Result<(u64, [u8; N])> {
    const { assert!(N >= 10) }
    let mut start = 0;
    for _ in 0..4 {
        let h = bytes::<N>(file, start)?;
        if !h.starts_with(b"ID3") {
            return Ok((start, h));
        }
        if !(2..=4).contains(&h[3]) || h[6..10].iter().any(|&b| b > 127) {
            return Err(bad());
        }
        let size = h[6..10].iter().fold(0u64, |n, &b| n * 128 + u64::from(b));
        let footer = h[3] == 4 && h[5] & 0x10 != 0;
        start += size + if footer { 20 } else { 10 };
        if start >= end {
            return Err(bad());
        }
    }
    Err(bad())
}

fn mp3(file: &mut dyn File, mut end: u64) -> Result<(Vec<u8>, Range<u64>)> {
    // An ID3v1 trailer is outside the last MPEG frame.
    if end >= 128 && &bytes::<3>(file, end - 128)? == b"TAG" {
        end -= 128;
    }
    let (mut start, h) = untagged::<10>(file, end)?;
    let layer_three = |h: &[u8]| {
        h[0] == 0xff
            && h[1] & 0xe6 == 0xe2
            && h[1] & 0x18 != 8
            && h[2] >> 4 != 15
            && h[2] & 12 != 12
    };
    if !layer_three(&h) {
        if start == 0 {
            return Err(bad());
        }
        // Some tag writers leave padding outside the size they declare.
        // Search only one block after a verified tag. The decoder checks the frame.
        let mut probe = [0; 4096];
        let n = (end - start).min(probe.len() as u64) as usize;
        if n < h.len() {
            return Err(bad());
        }
        probe[..h.len()].copy_from_slice(&h);
        file.read_exact(&mut probe[h.len()..n])?;
        start += probe[..n]
            .windows(4)
            .position(layer_three)
            .ok_or_else(bad)? as u64;
    }
    Ok((Vec::new(), start..end))
}

pub(super) fn adts(mut file: impl File + 'static, end: u64) -> Result<crate::library::Song> {
    use lumo_line::cast::sound::{Code, Frame};
    let (start, h) = untagged::<10>(&mut file, end)?;
    let length = crate::feed::song::length(&h)?.ok_or_else(bad)?;
    if start + length as u64 > end {
        return Err(bad());
    }
    let mut first = h.to_vec();
    if length > h.len() {
        first.resize(length, 0);
        file.read_exact(&mut first[h.len()..])?;
    }
    if !Frame::read(&first[..length]).is_some_and(|f| f.code == Code::Aac) {
        return Err(bad());
    }
    let stream = std::io::Cursor::new(first).chain(file);
    Ok(crate::library::Song::aac(
        Box::new(stream),
        std::time::Duration::ZERO,
    ))
}

fn flac(file: &mut dyn File, end: u64) -> Result<(Vec<u8>, Range<u64>)> {
    let (offset, mut head) = untagged::<42>(file, end)?;
    // Keep only STREAMINFO. An advertised maximum coded frame larger
    // than a MiB is well beyond a full block of stereo 32-bit samples.
    if &head[..4] != b"fLaC"
        || head[4] & 127 != 0
        || head[5..8] != [0, 0, 34]
        || u32::from_be_bytes([0, head[15], head[16], head[17]]) > 1 << 20
    {
        return Err(bad());
    }
    let mut last = head[4] == 0x80;
    head[4] = 0x80;
    let mut start = offset + head.len() as u64;
    for _ in 0..BLOCKS {
        if last {
            return Ok((head.to_vec(), start..end));
        }
        let [kind, a, b, c] = bytes(file, start)?;
        if matches!(kind & 127, 0 | 127) {
            return Err(bad());
        }
        last = kind & 128 != 0;
        start += 4 + u64::from(u32::from_be_bytes([0, a, b, c]));
        if start >= end {
            return Err(bad());
        }
    }
    Err(bad())
}

fn wave(file: &mut dyn File, length: u64) -> Result<(Vec<u8>, Range<u64>)> {
    let mut head = bytes::<12>(file, 0)?.to_vec();
    if &head[..4] != b"RIFF" || &head[8..] != b"WAVE" {
        return Err(bad());
    }
    let end = 8 + u64::from(u32::from_le_bytes(bytes(file, 4)?));
    if end > length {
        return Err(bad());
    }
    let mut pos = 12;
    let mut block = None;
    for _ in 0..BLOCKS {
        let chunk = bytes::<8>(file, pos)?;
        let size = u64::from(u32::from_le_bytes(chunk[4..].try_into().unwrap()));
        pos += 8;
        if pos + size > end {
            return Err(bad());
        }
        match &chunk[..4] {
            b"fmt " => {
                if block.is_some() || !matches!(size, 16 | 18 | 40) {
                    return Err(bad());
                }
                let mut fmt = vec![0; size as usize];
                file.seek(SeekFrom::Start(pos))?;
                file.read_exact(&mut fmt)?;
                let word = |i: usize| u16::from_le_bytes([fmt[i], fmt[i + 1]]);
                let (code, channels, align, bits) = (word(0), word(2), word(12), word(14));
                if !matches!(code, 1 | 3 | 0xfffe)
                    || !(1..=2).contains(&channels)
                    || !matches!(bits, 8 | 16 | 24 | 32)
                    || align != channels * (bits / 8)
                {
                    return Err(bad());
                }
                block = Some(u64::from(align));
                head.extend(chunk);
                head.extend(fmt);
            }
            b"data" => {
                if !size.is_multiple_of(block.ok_or_else(bad)?) {
                    return Err(bad());
                }
                head.extend(chunk);
                let riff_size = u32::try_from(head.len() as u64 - 8 + size).map_err(|_| bad())?;
                head[4..8].copy_from_slice(&riff_size.to_le_bytes());
                return Ok((head, pos..pos + size));
            }
            _ => {}
        }
        pos += size + size % 2;
    }
    Err(bad())
}

impl Input {
    pub(super) fn open(
        mut file: impl File + Sync + 'static,
        length: u64,
        kind: Music,
    ) -> Result<Self> {
        let (head, body) = match kind {
            Music::Mp3 => mp3(&mut file, length)?,
            Music::Flac => flac(&mut file, length)?,
            Music::Opus => (Vec::new(), 0..length),
            Music::Wave => wave(&mut file, length)?,
            _ => return Err(bad()),
        };
        if body.is_empty() || body.end > length {
            return Err(bad());
        }
        file.seek(SeekFrom::Start(body.start))?;
        Ok(Self {
            file: Box::new(file),
            head,
            body,
            at: 0,
            until: Arc::new(Mutex::new(Instant::now() + super::PATIENCE)),
        })
    }

    fn len(&self) -> u64 {
        self.head.len() as u64 + (self.body.end - self.body.start)
    }
}

impl MediaSource for Input {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.len())
    }
}

impl Seek for Input {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.len().checked_add_signed(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
        }
        .ok_or_else(bad)?;
        let offset = at.min(self.len()).saturating_sub(self.head.len() as u64);
        self.file.seek(SeekFrom::Start(self.body.start + offset))?;
        self.at = at;
        Ok(at)
    }
}

impl Read for Input {
    fn read(&mut self, dst: &mut [u8]) -> Result<usize> {
        let head = self.head.len() as u64;
        if self.at >= self.len() || dst.is_empty() {
            return Ok(0);
        }
        if Instant::now() >= *self.until.lock().map_err(|_| bad())? {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        let n = if self.at < head {
            self.head[self.at as usize..].as_ref().read(dst)?
        } else {
            let count = (self.len() - self.at).min(dst.len() as u64) as usize;
            let n = self.file.read(&mut dst[..count])?;
            if n == 0 {
                return Err(bad());
            }
            n
        };
        self.at += n as u64;
        Ok(n)
    }
}
