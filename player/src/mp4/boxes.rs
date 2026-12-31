// SPDX-License-Identifier: GPL-2.0-or-later
//! Read bounded ISO BMFF boxes. Only moov lives in memory. Media
//! bytes stay in a single sequential range until the next real seek.
use super::{Brand, Step, bad, protected, unsupported};
use crate::library::{File, PATIENCE};
use std::io::{BufRead, BufReader, ErrorKind, Read, Result, Seek, SeekFrom};
use std::ops::Range;
use std::time::Instant;

// Player has 64 MiB of address space besides a film. The compact tables take at
// most twice their encoded size while the original metadata still exists.
// Drop that original before allocating any picture or codec buffers.
const METADATA: usize = 12 * 1024 * 1024;
const BUFFER: usize = 64 * 1024;
type Tag = [u8; 4];

pub(super) fn bytes<const N: usize>(data: &[u8], at: usize) -> Result<[u8; N]> {
    data.get(at..)
        .and_then(|rest| rest.first_chunk())
        .copied()
        .ok_or_else(bad)
}
pub(super) fn short(data: &[u8], at: usize) -> Result<u16> {
    bytes(data, at).map(u16::from_be_bytes)
}
pub(super) fn word(data: &[u8], at: usize) -> Result<u32> {
    bytes(data, at).map(u32::from_be_bytes)
}
pub(super) fn long(data: &[u8], at: usize) -> Result<u64> {
    bytes(data, at).map(u64::from_be_bytes)
}
pub(super) fn tail(data: &[u8], at: usize) -> Result<&[u8]> {
    data.get(at..).ok_or_else(bad)
}

// An unsupported format can go back to the server. A protected
// entry must never cause another request for the same content.
fn check(tag: &Tag) -> Result<()> {
    match tag {
        b"pssh" | b"sinf" | b"senc" | b"encv" | b"enca" | b"drms" | b"drmi" => Err(protected()),
        _ => Ok(()),
    }
}

pub(super) struct Boxes<'a>(Vec<(Tag, &'a [u8])>);

impl<'a> Boxes<'a> {
    pub(super) fn read(mut data: &'a [u8]) -> Result<Self> {
        let mut fields = Vec::new();
        while !data.is_empty() {
            if fields.len() >= 512 {
                return Err(unsupported());
            }
            let tag = bytes(data, 4)?;
            check(&tag)?;
            let (len, head) = match word(data, 0)? {
                0 => return Err(bad()),
                1 => (usize::try_from(long(data, 8)?).map_err(|_| bad())?, 16),
                n => (n as usize, 8),
            };
            let (field, rest) = data.split_at_checked(len).ok_or_else(bad)?;
            fields.push((tag, tail(field, head)?));
            data = rest;
        }
        Ok(Self(fields))
    }
    pub(super) fn all(&self, tag: &Tag) -> impl Iterator<Item = &'a [u8]> {
        let wanted = *tag;
        self.0
            .iter()
            .filter_map(move |(name, data)| (*name == wanted).then_some(*data))
    }
    pub(super) fn get(&self, tag: &Tag) -> Result<Option<&'a [u8]>> {
        let mut found = self.all(tag);
        let first = found.next();
        if found.next().is_some() {
            return Err(bad());
        }
        Ok(first)
    }
    pub(super) fn need(&self, tag: &Tag) -> Result<&'a [u8]> {
        self.get(tag)?.ok_or_else(bad)
    }
    pub(super) fn ordered<const N: usize>(&self, tags: [Tag; N]) -> Result<[&'a [u8]; N]> {
        if !self.0.iter().map(|field| field.0).eq(tags) {
            return Err(unsupported());
        }
        Ok(std::array::from_fn(|i| self.0[i].1))
    }
    pub(super) fn only(&self) -> Result<(Tag, &'a [u8])> {
        let [field] = self.0.as_slice() else {
            return Err(unsupported());
        };
        Ok(*field)
    }
    pub(super) fn exclude(&self, names: &[Tag]) -> Result<()> {
        if self.0.iter().any(|(name, _)| names.contains(name)) {
            return Err(unsupported());
        }
        Ok(())
    }
}

pub(super) struct Input {
    file: BufReader<Box<dyn File>>,
    at: u64,
}

impl Input {
    pub(super) fn new(file: Box<dyn File>) -> Self {
        Self {
            file: BufReader::with_capacity(BUFFER, file),
            at: 0,
        }
    }

    fn go(&mut self, to: u64) -> Result<()> {
        // Other tracks and small padding do not warrant a new HTTP request.
        if let Some(mut gap) = to.checked_sub(self.at).filter(|&n| n <= BUFFER as u64) {
            while gap != 0 {
                let n = self.file.fill_buf()?.len().min(gap as usize);
                if n == 0 {
                    return Err(ErrorKind::UnexpectedEof.into());
                }
                self.file.consume(n);
                self.at += n as u64;
                gap -= n as u64;
            }
        } else {
            if self.file.seek(SeekFrom::Start(to))? != to {
                return Err(bad());
            }
            self.at = to;
        }
        Ok(())
    }

    fn read(&mut self, data: &mut [u8]) -> Result<()> {
        let end = self.at.checked_add(data.len() as u64).ok_or_else(bad)?;
        self.file.read_exact(data)?;
        self.at = end;
        Ok(())
    }

    pub(super) fn take(&mut self, at: u64, n: usize) -> Result<Vec<u8>> {
        self.go(at)?;
        let mut data = Vec::new();
        data.try_reserve_exact(n)
            .map_err(|_| ErrorKind::OutOfMemory)?;
        data.resize(n, 0);
        self.read(&mut data)?;
        Ok(data)
    }

    // A copy of the index is harmless only if both copies describe
    // the same packets. Do not hold another 12 MiB while comparing.
    fn repeated_index(&mut self, index: &[u8], len: u64, until: Instant) -> Result<()> {
        if len != index.len() as u64 {
            return Err(bad());
        }
        let mut buf = [0; 4096];
        for part in index.chunks(buf.len()) {
            if Instant::now() >= until {
                return Err(ErrorKind::TimedOut.into());
            }
            let bytes = &mut buf[..part.len()];
            self.read(bytes)?;
            if bytes != part {
                return Err(bad());
            }
        }
        Ok(())
    }

    // A short or impossible size can be the start of a phone's trailer.
    // A failed read of a promised header is always an error.
    fn box_end(&mut self, at: u64, size: u32, length: u64) -> Result<Option<u64>> {
        let size = match size {
            0 => length - at,
            1 if length - at < 16 => return Ok(None),
            1 => {
                let mut extended = [0; 8];
                self.read(&mut extended)?;
                u64::from_be_bytes(extended)
            }
            n => u64::from(n),
        };
        Ok(at
            .checked_add(size)
            .filter(|&p| p >= self.at && p <= length))
    }

    // Length comes from the same range response. Never probe for it
    // by closing and reopening an already positioned network stream.
    // Phones and old tags can leave bytes behind the last box that are
    // no box. With the index and the media complete they do not matter.
    // Some files repeat the index or put an empty media box first.
    pub(super) fn index(
        &mut self,
        length: u64,
        brand: Brand,
        step: &mut Step,
    ) -> Result<(Vec<u8>, Range<u64>)> {
        let mut info: Option<Vec<u8>> = None;
        let mut media = None;
        let mut at = 0;
        let until = Instant::now() + PATIENCE;
        for count in 0.. {
            if length - at < 8 {
                break;
            }
            *step = Step::Container;
            if count == 64 {
                return Err(unsupported());
            }
            if Instant::now() >= until {
                return Err(ErrorKind::TimedOut.into());
            }
            self.go(at)?;
            let mut head = [0; 8];
            self.read(&mut head)?;
            let tag: Tag = bytes(&head, 4)?;
            check(&tag)?;
            if count == 0 || &tag == b"ftyp" {
                *step = Step::FileType;
                if &tag != b"ftyp" {
                    return Err(unsupported());
                }
            }
            if matches!(&tag, b"moof" | b"mfra" | b"sidx") {
                *step = Step::Movie;
                return Err(unsupported());
            }
            let Some(end) = self.box_end(at, word(&head, 0)?, length)? else {
                // Never discard a recognizable movie box as trailing padding.
                match &tag {
                    b"ftyp" => return Err(bad()),
                    b"moov" | b"mdat" => {
                        *step = Step::Ending;
                        return Err(bad());
                    }
                    _ => break,
                }
            };
            let len = end - self.at;
            match &tag {
                b"ftyp" => {
                    if count != 0 || !(8..=4096).contains(&len) || !len.is_multiple_of(4) {
                        return Err(bad());
                    }
                    let desc = self.take(self.at, len as usize)?;
                    if (&desc[..4] == b"qt  ") != (brand == Brand::QuickTime) {
                        return Err(unsupported());
                    }
                }
                b"moov" => {
                    *step = Step::Movie;
                    if len > METADATA as u64 {
                        return Err(unsupported());
                    }
                    if let Some(index) = &info {
                        self.repeated_index(index, len, until)?;
                    } else {
                        info = Some(self.take(self.at, len as usize)?);
                    }
                }
                b"mdat" if len != 0 => {
                    if media.is_some() {
                        *step = Step::Pieces;
                        return Err(unsupported());
                    }
                    media = Some(self.at..end);
                }
                _ => {}
            }
            at = end;
        }
        if let (Some(info), Some(media)) = (info, media) {
            return Ok((info, media));
        }
        *step = Step::Ending;
        Err(bad())
    }
}
