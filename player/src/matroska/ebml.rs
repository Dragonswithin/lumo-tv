// SPDX-License-Identifier: GPL-2.0-or-later
//! EBML lengths and bounded containers. See RFC 8794, sections 4–7.
//! Only the segment and clusters can have an unknown end here.
use super::{bad, unsupported};
use crate::library::File;
use std::io::{self, BufReader, ErrorKind, Read, Result, Seek, SeekFrom};

fn width(first: u8, limit: usize) -> Result<usize> {
    let n = (first.leading_zeros() + 1) as usize;
    if n > limit {
        return Err(bad());
    }
    Ok(n)
}

fn value(first: u8, rest: &[u8], id: bool) -> u64 {
    let first = if id {
        first
    } else {
        first & (0x7f >> rest.len())
    };
    rest.iter()
        .fold(u64::from(first), |n, b| n << 8 | u64::from(*b))
}

fn maximum(n: usize) -> u64 {
    (1_u64 << (7 * n)) - 1
}

fn vint(bytes: &mut &[u8], is_id: bool) -> Result<(u64, usize)> {
    let first = *bytes.first().ok_or_else(bad)?;
    let n = width(first, if is_id { 4 } else { 8 })?;
    let (part, tail) = bytes.split_at_checked(n).ok_or_else(bad)?;
    *bytes = tail;
    Ok((value(first, &part[1..], is_id), n))
}

pub(super) fn index(bytes: &mut &[u8]) -> Result<u64> {
    vint(bytes, false).map(|p| p.0)
}
pub(super) fn delta(bytes: &mut &[u8]) -> Result<i64> {
    let (unsigned, n) = vint(bytes, false)?;
    Ok(unsigned as i64 - (maximum(n) >> 1) as i64)
}

pub(super) fn integer(data: &[u8]) -> Result<u64> {
    if data.len() > 8 {
        return Err(bad());
    }
    Ok(data.iter().fold(0, |v, b| v << 8 | u64::from(*b)))
}

pub(super) fn real(data: &[u8]) -> Result<f64> {
    let n = match data.len() {
        4 => f32::from_be_bytes(data.try_into().map_err(|_| bad())?) as f64,
        8 => f64::from_be_bytes(data.try_into().map_err(|_| bad())?),
        _ => return Err(bad()),
    };
    n.is_finite().then_some(n).ok_or_else(bad)
}

/// A small container in memory. This never descends into an element
/// unless the caller asks for that part of the schema.
pub(super) struct Fields<'a>(Vec<(u32, &'a [u8])>);
impl<'a> Fields<'a> {
    pub fn read(mut bytes: &'a [u8]) -> Result<Self> {
        let mut fields = Vec::new();
        while let Some(item) = child(&mut bytes)? {
            if fields.len() >= 512 {
                return Err(bad());
            }
            fields.push(item);
        }
        Ok(Self(fields))
    }
    pub fn all<'s>(&'s self, tag: u32) -> impl Iterator<Item = &'a [u8]> + 's {
        self.0
            .iter()
            .filter_map(move |(id, data)| (*id == tag).then_some(*data))
    }
    pub fn get(&self, tag: u32) -> Option<&'a [u8]> {
        self.all(tag).next()
    }
    pub fn need(&self, tag: u32) -> Result<&'a [u8]> {
        self.get(tag).ok_or_else(bad)
    }
    pub fn number(&self, tag: u32) -> Result<u64> {
        integer(self.need(tag)?)
    }
    pub fn optional(&self, tag: u32) -> Result<Option<u64>> {
        self.get(tag).map(integer).transpose()
    }
}

pub(super) fn child<'a>(bytes: &mut &'a [u8]) -> Result<Option<(u32, &'a [u8])>> {
    if bytes.is_empty() {
        return Ok(None);
    }
    let tag = vint(bytes, true)?.0 as u32;
    let (len, n) = vint(bytes, false)?;
    if len == maximum(n) {
        return Err(bad());
    }
    let (field, tail) = bytes
        .split_at_checked(usize::try_from(len).map_err(|_| bad())?)
        .ok_or_else(bad)?;
    *bytes = tail;
    Ok(Some((tag, field)))
}

pub(super) enum Input {
    File(Box<dyn File>),
    Stream(Box<dyn Read + Send>),
}
impl Read for Input {
    fn read(&mut self, data: &mut [u8]) -> Result<usize> {
        match self {
            Self::File(f) => f.read(data),
            Self::Stream(s) => s.read(data),
        }
    }
}
impl Seek for Input {
    fn seek(&mut self, how: SeekFrom) -> Result<u64> {
        match self {
            Self::File(f) => f.seek(how),
            Self::Stream(_) => Err(unsupported()),
        }
    }
}

pub(super) struct Reader {
    input: BufReader<Input>,
    pub at: u64,
}
#[derive(Clone, Copy)]
pub(super) struct Element {
    pub start: u64,
    pub tag: u32,
    pub end: Option<u64>,
}

impl Reader {
    pub fn new(input: Input) -> Self {
        Self {
            input: BufReader::with_capacity(64 * 1024, input),
            at: 0,
        }
    }
    pub fn random(&self) -> bool {
        matches!(self.input.get_ref(), Input::File(_))
    }
    pub fn jump(&mut self, to: u64) -> Result<()> {
        if to != self.at {
            if !self.random() {
                return Err(unsupported());
            }
            if self.input.seek(SeekFrom::Start(to))? != to {
                return Err(bad());
            }
            self.at = to;
        }
        Ok(())
    }
    fn exact(&mut self, data: &mut [u8]) -> Result<()> {
        self.input.read_exact(data)?;
        self.at = self.at.checked_add(data.len() as u64).ok_or_else(bad)?;
        Ok(())
    }
    fn number(&mut self, b: u8, id: bool) -> Result<(u64, usize)> {
        let mut rest = [0; 7];
        let n = width(b, if id { 4 } else { 8 })?;
        self.exact(&mut rest[..n - 1])?;
        Ok((value(b, &rest[..n - 1], id), n))
    }
    pub fn head(&mut self, bound: Option<u64>) -> Result<Option<Element>> {
        let start = self.at;
        if bound == Some(start) {
            return Ok(None);
        }
        if bound.is_some_and(|e| start > e) {
            return Err(bad());
        }
        let mut byte = [0];
        loop {
            match self.input.read(&mut byte) {
                Ok(0) if bound.is_none() => return Ok(None),
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(_) => {
                    self.at = self.at.checked_add(1).ok_or_else(bad)?;
                    break;
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        let tag = self.number(byte[0], true)?.0 as u32;
        self.exact(&mut byte)?;
        let (size, n) = self.number(byte[0], false)?;
        let end = if size == maximum(n) {
            None
        } else {
            Some(self.at.checked_add(size).ok_or_else(bad)?)
        };
        if bound.is_some_and(|b| end.unwrap_or(self.at) > b) {
            return Err(bad());
        }
        Ok(Some(Element { start, tag, end }))
    }
    pub fn take(&mut self, element: Element, limit: usize) -> Result<Vec<u8>> {
        let count = element
            .end
            .and_then(|v| v.checked_sub(self.at))
            .filter(|v| *v <= limit as u64)
            .ok_or_else(bad)?;
        let mut data = vec![0; count as usize];
        self.exact(&mut data)?;
        Ok(data)
    }
    pub fn skip(&mut self, element: Element) -> Result<()> {
        let end = element.end.ok_or_else(bad)?;
        let size = end.checked_sub(self.at).ok_or_else(bad)?;
        if self.random() && size > 128 * 1024 {
            self.jump(end - 1)?;
            return self.exact(&mut [0]);
        }
        if size > 8 * 1024 * 1024 {
            return Err(unsupported());
        }
        if io::copy(&mut self.input.by_ref().take(size), &mut io::sink())? != size {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        self.at = end;
        Ok(())
    }
}
