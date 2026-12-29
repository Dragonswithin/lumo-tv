// SPDX-License-Identifier: GPL-2.0-or-later
//! The packet conversion used by Cast and Player. Each stream
//! owns its configuration and asks for headers again on seek.
use super::Code;
use crate::cast::media::PICTURE;
use std::borrow::Cow;

pub const PREFIX: [u8; 4] = [0, 0, 0, 1];

pub struct AnnexB {
    lengths: Option<usize>,
    sets: Vec<u8>,
}

/// How long the lengths in front of the units are if there are any, and the parameter sets in
/// Annex B.
type Record = (Option<usize>, Vec<u8>);

/// A picture as the decoders take it. The second piece follows the first. Both still lie where they
/// were if nothing had to change, because a film in 4K has megabytes of them per second.
pub type Pieces<'a> = [Cow<'a, [u8]>; 2];

fn append(output: &mut Vec<u8>, unit: &[u8]) -> Option<()> {
    if unit.is_empty() || unit[0] & 0x80 != 0 || output.len() + 4 + unit.len() > PICTURE {
        return None;
    }
    output.extend(PREFIX);
    output.extend_from_slice(unit);
    Some(())
}

fn unit<'a>(data: &mut &'a [u8], field: usize) -> Option<&'a [u8]> {
    let (len, rest) = data.split_at_checked(field)?;
    let n = len.iter().fold(0usize, |n, &byte| n << 8 | byte as usize);
    let (nal, next) = rest.split_at_checked(n)?;
    *data = next;
    Some(nal)
}

fn annex_b(data: &[u8]) -> bool {
    data.starts_with(&PREFIX) || data.starts_with(&PREFIX[1..])
}

/// All units in Annex B, if each has its length of so many bytes in front of it.
fn separate(mut data: &[u8], width: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    while !data.is_empty() {
        append(&mut out, unit(&mut data, width)?)?;
    }
    Some(out)
}

/// One, two or four bytes, less one in the last two bits.
fn length_size(byte: u8) -> Option<usize> {
    Some(1 + usize::from(byte & 3)).filter(|&width| width != 3)
}

/// AVCDecoderConfigurationRecord. The fields for high profiles following the
/// picture sets do not change the length prefix.
fn avc(extra: &[u8]) -> Option<Record> {
    let (head, mut rest) = extra.split_at_checked(6)?;
    if head[0] != 1 {
        return None;
    }
    let lengths = length_size(head[4])?;
    let mut sets = Vec::new();
    for _ in 0..head[5] & 31 {
        append(&mut sets, unit(&mut rest, 2)?)?;
    }
    let (&count, mut rest) = rest.split_first()?;
    for _ in 0..count {
        append(&mut sets, unit(&mut rest, 2)?)?;
    }
    Some((Some(lengths), sets))
}

/// HEVCDecoderConfigurationRecord. Each array has the units of one kind. Take them all: besides
/// the parameter sets, the brightness of an HDR movie can be there and nowhere else.
///
/// Files from before the standard was complete have version 0 with the same fields.
fn hevc(extra: &[u8]) -> Option<Record> {
    let (head, mut rest) = extra.split_at_checked(23)?;
    if head[0] > 1 {
        return None;
    }
    let lengths = length_size(head[21])?;
    let mut sets = Vec::new();
    for _ in 0..head[22] {
        let (&[_kind, high, low], units) = rest.split_first_chunk()?;
        rest = units;
        for _ in 0..u16::from_be_bytes([high, low]) {
            append(&mut sets, unit(&mut rest, 2)?)?;
        }
    }
    Some((Some(lengths), sets))
}

impl AnnexB {
    /// The public decoder configuration or parameter sets already
    /// in the decoder's format. VP packets need neither.
    pub fn open(code: Code, extra: &[u8]) -> Option<Self> {
        let is_record = !extra.is_empty() && !annex_b(extra);
        let (lengths, sets) = match code {
            Code::Vp9 | Code::Vp8 => (None, Vec::new()),
            Code::H264 if is_record => avc(extra)?,
            Code::Hevc if is_record => hevc(extra)?,
            _ => (None, extra.to_vec()),
        };
        Some(Self { lengths, sets })
    }

    /// The receiver sometimes sends Annex B despite a record.
    pub fn convert<'a>(&'a self, data: &'a [u8], first: bool) -> Option<Pieces<'a>> {
        self.parts(data, first, true)
    }

    /// A Matroska AVC or HEVC track requires the declared lengths.
    pub fn recorded<'a>(&'a self, data: &'a [u8], first: bool) -> Option<Pieces<'a>> {
        self.lengths?;
        self.parts(data, first, false)
    }

    fn parts<'a>(&'a self, data: &'a [u8], first: bool, allow_prefix: bool) -> Option<Pieces<'a>> {
        if data.is_empty() || data.len() > PICTURE {
            return None;
        }
        // Some receivers have already converted to Annex B despite the
        // record. Try the declared format first. A length of 256, for
        // example, also begins with the three bytes 00 00 01.
        let units = match self.lengths.and_then(|width| separate(data, width)) {
            Some(units) => Cow::Owned(units),
            None if allow_prefix && annex_b(data) => Cow::Borrowed(data),
            None => return None,
        };
        let sets = if first { &self.sets[..] } else { &[] };
        if units.len() <= 3 || sets.len() + units.len() > PICTURE {
            return None;
        }
        Some([Cow::Borrowed(sets), units])
    }
}
