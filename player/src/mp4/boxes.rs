// SPDX-License-Identifier: GPL-2.0-or-later
//! Read bounded ISO BMFF boxes. Only moov lives in memory, without the
//! sample tables of tracks that are not played. Media bytes stay in a
//! single sequential range until the next real seek.
use super::{Brand, Step, bad, protected, unsupported};
use crate::library::{File, PATIENCE};
use std::io::{BufRead, BufReader, ErrorKind, Read, Result, Seek, SeekFrom};
use std::ops::Range;
use std::time::Instant;

// Player has 64 MiB of address space besides a film. The compact tables take as
// much as they do in the file, while the original metadata still exists: 36 MiB
// together. Drop that original before allocating any picture or codec buffers.
pub(super) const METADATA: usize = 18 * 1024 * 1024;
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

/// Set the size of the box at `at`, whose content is complete and ends the data.
fn fit(data: &mut [u8], at: usize) {
    let len = data.len() - at;
    let head = &mut data[at..];
    if head[..4] == [0, 0, 0, 1] {
        head[8..16].copy_from_slice(&(len as u64).to_be_bytes());
    } else {
        // Its content only got shorter, and the size fitted before.
        head[..4].copy_from_slice(&(len as u32).to_be_bytes());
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

    /// The header of the next box goes to `data` as it is. Returns its name and where it ends.
    fn head(&mut self, end: u64, data: &mut Vec<u8>) -> Result<(Tag, u64)> {
        let (from, at) = (data.len(), self.at);
        if end - at < 8 {
            return Err(bad());
        }
        self.copy(at + 8, data)?;
        let size = match word(data, from)? {
            0 => return Err(bad()),
            1 if end - at < 16 => return Err(bad()),
            1 => {
                self.copy(at + 16, data)?;
                long(data, from + 8)?
            }
            n => u64::from(n),
        };
        let stop = at
            .checked_add(size)
            .filter(|&stop| stop >= self.at && stop <= end)
            .ok_or_else(bad)?;
        Ok((bytes(data, from + 4)?, stop))
    }

    /// `movie` has reserved the room, so this never moves what is there.
    fn copy(&mut self, end: u64, data: &mut Vec<u8>) -> Result<()> {
        let from = data.len();
        let len = usize::try_from(end - self.at)
            .ok()
            .and_then(|n| n.checked_add(from))
            .filter(|&n| n <= METADATA)
            .ok_or_else(unsupported)?;
        data.resize(len, 0);
        self.read(&mut data[from..])
    }

    /// The whole index up to `end`, except for the sample tables of tracks that `unused` names. A
    /// film can have several sound tracks, and the tables of a lossless one alone can take 20 MiB.
    /// `unused` gets the number of the track, its kind and the complete boxes before it. A track
    /// that tells its kind only behind its tables keeps them.
    fn movie(
        &mut self,
        end: u64,
        until: Instant,
        unused: &mut dyn FnMut(usize, &Tag, &[u8]) -> bool,
    ) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        data.try_reserve_exact((end - self.at).min(METADATA as u64) as usize)
            .map_err(|_| ErrorKind::OutOfMemory)?;
        let mut number = 0;
        while self.at < end {
            let track = data.len();
            let (tag, track_end) = self.head(end, &mut data)?;
            if &tag != b"trak" {
                self.copy(track_end, &mut data)?;
                continue;
            }
            let mut kind: Option<Tag> = None;
            while self.at < track_end {
                let media = data.len();
                let (tag, media_end) = self.head(track_end, &mut data)?;
                if &tag != b"mdia" {
                    self.copy(media_end, &mut data)?;
                    continue;
                }
                while self.at < media_end {
                    // Left out parts need no room, so that alone does not end a made-up file.
                    if Instant::now() >= until {
                        return Err(ErrorKind::TimedOut.into());
                    }
                    let field = data.len();
                    let (tag, field_end) = self.head(media_end, &mut data)?;
                    if &tag == b"minf" && kind.is_some_and(|k| unused(number, &k, &data[..track])) {
                        data.truncate(field);
                        self.go(field_end)?;
                        continue;
                    }
                    let content = data.len();
                    self.copy(field_end, &mut data)?;
                    if &tag == b"hdlr" {
                        kind = bytes(&data[content..], 8).ok();
                    }
                }
                fit(&mut data, media);
            }
            fit(&mut data, track);
            number += 1;
        }
        Ok(data)
    }

    // A copy of the index is harmless only if both copies describe
    // the same packets. Do not hold another index while comparing.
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
        unused: &mut dyn FnMut(usize, &Tag, &[u8]) -> bool,
    ) -> Result<(Vec<u8>, Range<u64>)> {
        let mut info: Option<(Vec<u8>, u64)> = None;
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
                    match &info {
                        // Parts of the first one were left out, so there is nothing to compare with.
                        Some((index, whole)) if index.len() as u64 != *whole => {
                            return Err(unsupported());
                        }
                        Some((index, _)) => self.repeated_index(index, len, until)?,
                        None => info = Some((self.movie(end, until, unused)?, len)),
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
        if let (Some((info, _)), Some(media)) = (info, media) {
            return Ok((info, media));
        }
        *step = Step::Ending;
        Err(bad())
    }
}
