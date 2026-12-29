// SPDX-License-Identifier: GPL-2.0-or-later
//! The bits of a pass, and the codes with which a file says its most frequent numbers in few of them.
//!
//! In the data a byte `ff` has a zero after it, and with anything else after it a new piece begins. From
//! there on `Bits` gives zeros, so nothing has to look for the end at each bit. `is_over` says
//! afterwards whether somebody has used one that was never there.

/// Nearly all codes are no longer. They need one look.
const QUICK: u32 = 9;

/// A set of codes, see T.81 annex C. All codes of one length follow each other, and the first one of
/// the next length comes after them.
pub(super) struct Code {
    /// By the next bits: the length of the code and its value. The length is zero if it has more bits.
    quick: [(u8, u8); 1 << QUICK],
    /// For each length the first sixteen bits that are too large for it, and how far its values are away
    /// from its codes.
    ends: [(u32, i32); 17],
    values: Vec<u8>,
}

impl Code {
    /// How many codes each length has, from one bit on, and what they stand for.
    pub fn new(counts: &[u8; 16], values: &[u8]) -> Option<Self> {
        let mut code = Self {
            quick: [(0, 0); 1 << QUICK],
            ends: [(0, 0); 17],
            values: values.into(),
        };
        let (mut next, mut at) = (0_u32, 0_usize);
        for (length, count) in (1_u32..).zip(counts) {
            let count = u32::from(*count);
            next <<= 1;
            if next + count > 1 << length {
                return None;
            }
            code.ends[length as usize] = ((next + count) << (16 - length), at as i32 - next as i32);
            for _ in 0..count {
                let value = *values.get(at)?;
                if let Some(free) = QUICK.checked_sub(length) {
                    let first = (next << free) as usize;
                    code.quick[first..first + (1 << free)].fill((length as u8, value));
                }
                next += 1;
                at += 1;
            }
        }
        Some(code)
    }
}

/// Whether one of the four bytes is `ff`. Its opposite is zero, and only a zero gets its highest bit by
/// losing one.
fn has_ff(four: u32) -> bool {
    (!four).wrapping_sub(0x0101_0101) & four & 0x8080_8080 != 0
}

pub(super) struct Bits<'a> {
    data: &'a [u8],
    /// The next ones, from the highest on, and how many there are.
    next: u32,
    count: u32,
    /// Bits after the end.
    added: u32,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            next: 0,
            count: 0,
            added: 0,
        }
    }

    /// At least 25 bits.
    fn fill(&mut self) {
        if let Some(four) = self.data.first_chunk() {
            let four = u32::from_be_bytes(*four);
            // Without a byte `ff` nothing in them is special, and they need only one step.
            if !has_ff(four) {
                let bytes = (32 - self.count) / 8;
                let bits = 8 * bytes;
                if bits > 0 {
                    self.next |= (four >> (32 - bits)) << (32 - bits - self.count);
                    self.count += bits;
                    self.data = &self.data[bytes as usize..];
                }
                return;
            }
        }
        while self.count <= 24 {
            let byte = match self.data {
                [0xff, 0, rest @ ..] => {
                    self.data = rest;
                    0xff
                }
                [] | [0xff, ..] => {
                    self.added = self.added.saturating_add(8);
                    0
                }
                [byte, rest @ ..] => {
                    self.data = rest;
                    *byte
                }
            };
            self.next |= u32::from(byte) << (24 - self.count);
            self.count += 8;
        }
    }

    /// The next sixteen bits at most, as a number.
    pub fn take(&mut self, count: u32) -> i32 {
        if count == 0 {
            return 0;
        }
        if self.count < count {
            self.fill();
        }
        let number = self.next >> (32 - count);
        self.next <<= count;
        self.count -= count;
        number as i32
    }

    /// A number with a sign. Its first bit says whether it is above zero.
    pub fn signed(&mut self, count: u32) -> i32 {
        let number = self.take(count);
        match count {
            0 => 0,
            _ if number >> (count - 1) == 0 => number - (1 << count) + 1,
            _ => number,
        }
    }

    pub fn value(&mut self, code: &Code) -> Option<u8> {
        if self.count < 16 {
            self.fill();
        }
        let (length, value) = code.quick[(self.next >> (32 - QUICK)) as usize];
        let (length, value) = match length {
            0 => {
                let next = self.next >> 16;
                let ends = code.ends.iter().enumerate().skip(1);
                let (length, (_, away)) = ends.into_iter().find(|(_, (end, _))| next < *end)?;
                let at = (next >> (16 - length)) as i32 + away;
                (length as u32, *code.values.get(at as usize)?)
            }
            length => (length.into(), value),
        };
        self.next <<= length;
        self.count -= length;
        Some(value)
    }

    /// Whether somebody has used more bits than there are.
    pub fn is_over(&self) -> bool {
        self.added > self.count
    }

    /// What comes after the data.
    pub fn rest(self) -> &'a [u8] {
        self.data
    }

    /// Go on after one of the marks that divide long data.
    pub fn restart(&mut self) -> Option<()> {
        let mut data = self.data;
        while let [0xff, 0xff, ..] = data {
            data = &data[1..];
        }
        let [0xff, 0xd0..=0xd7, rest @ ..] = data else {
            return None;
        };
        *self = Self::new(rest);
        Some(())
    }
}
