// SPDX-License-Identifier: GPL-2.0-or-later
//! Bounded readers for the codec headers inspected by Cast and Base.

/// What a NAL unit is for the search below.
pub enum Unit {
    Sequence,
    Slice,
    Other,
}

/// Each parameter set before the first slice, without its start code. Stop at the
/// slice header so ordinary pictures never need a second walk over their payload.
pub fn sequences(mut data: &[u8], kind: impl Fn(&[u8]) -> Unit) -> impl Iterator<Item = &[u8]> {
    fn prefix(bytes: &[u8]) -> Option<usize> {
        bytes.windows(3).position(|start| start == [0, 0, 1])
    }
    std::iter::from_fn(move || {
        while let Some(start) = prefix(data) {
            data = &data[start + 3..];
            match kind(data) {
                Unit::Sequence => {
                    let end = prefix(data).unwrap_or(data.len());
                    let (set, rest) = data.split_at(end);
                    data = rest;
                    return Some(set);
                }
                Unit::Slice => {
                    data = &[];
                    break;
                }
                Unit::Other => {}
            }
        }
        None
    })
}

/// Reads a head from its first bit on, without a copy of the stream.
pub struct Bits<'a> {
    bytes: &'a [u8],
    /// NAL units have a 3 after two zeros wherever a start code could appear by chance.
    is_unit: bool,
    zeros: u8,
    current: u8,
    left: u8,
}

impl<'a> Bits<'a> {
    /// What follows the head of a NAL unit. The bytes against false start codes drop out.
    pub fn of_unit(bytes: &'a [u8]) -> Self {
        Self {
            is_unit: true,
            ..Self::plain(bytes)
        }
    }

    pub fn plain(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            is_unit: false,
            zeros: 0,
            current: 0,
            left: 0,
        }
    }

    pub fn bit(&mut self) -> Option<u32> {
        if self.left == 0 {
            let (&byte, mut rest) = self.bytes.split_first()?;
            let mut value = byte;
            if self.is_unit && self.zeros == 2 && byte == 3 {
                self.zeros = 0;
                let (&next, after) = rest.split_first()?;
                value = next;
                rest = after;
            }
            self.zeros = if value == 0 {
                (self.zeros + 1).min(2)
            } else {
                0
            };
            self.bytes = rest;
            self.current = value;
            self.left = 8;
        }
        self.left -= 1;
        Some(u32::from((self.current >> self.left) & 1))
    }

    pub fn flag(&mut self) -> Option<bool> {
        Some(self.bit()? != 0)
    }

    pub fn read(&mut self, n: u32) -> Option<u32> {
        (0..n).try_fold(0, |v, _| Some((v << 1) | self.bit()?))
    }

    pub fn skip(&mut self, n: u32) -> Option<()> {
        (0..n).try_for_each(|_| self.bit().map(drop))
    }

    /// Unsigned exponential-Golomb. Signed fields we only skip have the same length.
    pub fn number(&mut self) -> Option<u32> {
        let mut n = 0;
        while self.bit()? == 0 {
            n += 1;
            if n >= 32 {
                return None;
            }
        }
        Some((1 << n) - 1 + self.read(n)?)
    }

    pub fn skip_numbers(&mut self, n: u32) -> Option<()> {
        (0..n).try_for_each(|_| self.number().map(drop))
    }

    /// The width and height of a dot, from the first field of the optional VUI. H.264 and H.265
    /// have the same Table E-1. Unknown and incomplete ratios leave the visible size usable.
    pub fn dot(&mut self) -> Option<(i32, i32)> {
        self.flag()?.then_some(())?;
        self.aspect()
    }

    /// Start just after the VUI presence flag. The timing fields in
    /// AVC follow the optional pixel aspect and colour information.
    pub(crate) fn aspect(&mut self) -> Option<(i32, i32)> {
        if !self.flag()? {
            return None;
        }
        Some(match self.read(8)? {
            1 => (1, 1),
            2 => (12, 11),
            3 => (10, 11),
            4 => (16, 11),
            5 => (40, 33),
            6 => (24, 11),
            7 => (20, 11),
            8 => (32, 11),
            9 => (80, 33),
            10 => (18, 11),
            11 => (15, 11),
            12 => (64, 33),
            13 => (160, 99),
            14 => (4, 3),
            15 => (3, 2),
            16 => (2, 1),
            255 => (self.read(16)? as i32, self.read(16)? as i32),
            _ => return None,
        })
    }
}
