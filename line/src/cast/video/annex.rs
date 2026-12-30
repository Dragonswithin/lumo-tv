// SPDX-License-Identifier: GPL-2.0-or-later
//! The packet conversion used by Cast and Player. Each stream
//! owns its configuration and asks for headers again on seek.
use super::{Code, hevc};
use crate::cast::media::PICTURE;
use std::borrow::Cow;

pub const PREFIX: [u8; 4] = [0, 0, 0, 1];

pub struct AnnexB {
    lengths: Option<usize>,
    sets: Vec<u8>,
    hevc: bool,
    sets_need_vision: bool,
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
fn separate(mut data: &[u8], width: usize, mut inspect: impl FnMut(&[u8])) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    while !data.is_empty() {
        let nal = unit(&mut data, width)?;
        append(&mut out, nal)?;
        inspect(nal);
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

fn needs_vision(unit: &[u8]) -> bool {
    matches!(unit, [head, _, rpu @ ..] if head >> 1 & 63 == hevc::RPU && hevc::requires_vision(rpu))
}

/// HEVCDecoderConfigurationRecord. Each array has the units of one kind. Take them all: besides
/// the parameter sets, the brightness of an HDR movie can be there and nowhere else.
///
/// Files from before the standard was complete have version 0 with the same fields.
fn hevc(extra: &[u8], vision: &mut bool) -> Option<Record> {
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
            let nal = unit(&mut rest, 2)?;
            append(&mut sets, nal)?;
            *vision |= needs_vision(nal);
        }
    }
    Some((Some(lengths), sets))
}

impl AnnexB {
    /// The public decoder configuration or parameter sets already
    /// in the decoder's format. VP packets need neither.
    pub fn open(code: Code, extra: &[u8]) -> Option<Self> {
        let mut sets_need_vision = false;
        let is_record = !extra.is_empty() && !annex_b(extra);
        let (lengths, sets) = match code {
            Code::Vp9 | Code::Vp8 => (None, Vec::new()),
            Code::H264 if is_record => avc(extra)?,
            Code::Hevc if is_record => hevc(extra, &mut sets_need_vision)?,
            _ => (None, extra.to_vec()),
        };
        Some(Self {
            lengths,
            sets,
            hevc: code == Code::Hevc,
            sets_need_vision,
        })
    }

    /// Parameter sets in Annex B before the first picture arrives.
    pub fn parameter_sets(&self) -> &[u8] {
        &self.sets
    }

    /// The receiver sometimes sends Annex B despite a record.
    pub fn convert<'a>(&'a self, data: &'a [u8], first: bool) -> Option<Pieces<'a>> {
        self.parts(data, first, true, |_| {})
    }

    /// A Matroska AVC or HEVC track requires the declared lengths.
    pub fn recorded<'a>(&'a self, data: &'a [u8], first: bool) -> Option<Pieces<'a>> {
        self.lengths?;
        self.parts(data, first, false, |_| {})
    }

    /// Tell Player when a picture needs Dolby Vision even if the catalog omitted it.
    /// Inspect each declared unit during the existing copy. Metadata
    /// can follow the last slice of a multi-megabyte key picture.
    pub fn recorded_video<'a>(&'a self, data: &'a [u8], first: bool) -> Option<(Pieces<'a>, bool)> {
        if !self.hevc {
            return self.recorded(data, first).map(|pieces| (pieces, false));
        }
        self.lengths?;
        let mut vision = first && self.sets_need_vision;
        let parts = self.parts(data, first, false, |unit| vision |= needs_vision(unit))?;
        Some((parts, vision))
    }

    fn parts<'a>(
        &'a self,
        data: &'a [u8],
        first: bool,
        allow_prefix: bool,
        inspect: impl FnMut(&[u8]),
    ) -> Option<Pieces<'a>> {
        if data.is_empty() || data.len() > PICTURE {
            return None;
        }
        // Some receivers have already converted to Annex B despite the
        // record. Try the declared format first. A length of 256, for
        // example, also begins with the three bytes 00 00 01.
        let units = match self
            .lengths
            .and_then(|width| separate(data, width, inspect))
        {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn hevc_track(metadata: Option<&[u8]>) -> AnnexB {
        let mut record = vec![0; 23];
        record[0] = 1;
        record[21] = 3;
        if let Some(unit) = metadata {
            record[22] = 1;
            record.extend([hevc::RPU, 0, 1, 0, unit.len() as u8]);
            record.extend(unit);
        }
        AnnexB::open(Code::Hevc, &record).unwrap()
    }

    #[test]
    fn a_description_in_the_record_applies_on_open_and_seek() {
        let slice = [0, 0, 0, 3, 38, 1, 175];
        for (profile, needed) in [(0, true), (8, false)] {
            let unit = [124, 1, 0x19, 8, 9, profile, 0x80];
            let stream = hevc_track(Some(&unit));
            for first in [true, false, true] {
                let (picture, vision) = stream.recorded_video(&slice, first).unwrap();
                assert_eq!(vision, first && needed);
                assert_eq!(picture, stream.convert(&slice, first).unwrap());
            }
        }
    }

    #[test]
    fn embedded_or_cut_off_metadata_does_not_change_the_format() {
        let stream = hevc_track(None);
        let bytes = [0, 0, 0, 9, 38, 1, 124, 1, 0x19, 8, 9, 0, 128];
        assert!(!stream.recorded_video(&bytes, true).unwrap().1);
        let short = [0, 0, 0, 5, 124, 1, 0x19, 8, 9];
        assert!(!stream.recorded_video(&short, true).unwrap().1);
        assert!(stream.recorded_video(&bytes[..10], true).is_none());
    }
}
