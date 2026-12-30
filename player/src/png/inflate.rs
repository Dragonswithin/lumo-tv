// SPDX-License-Identifier: GPL-2.0-or-later
//! Unpacks the data of a PNG file, as RFC 1950 and RFC 1951 describe it.
//!
//! The data comes from a server, and nothing in it is trusted. The caller says how much has to come
//! out, and it fails with more, with less, and with everything that no packer writes. The checksum at
//! the end is not read: a wrong color does no harm, and the connection has checks of its own.

/// No code of the format is longer.
const LONGEST: usize = 15;
/// What each length and distance begins with, and how many bits follow.
const LENGTHS: [(u16, u8); 29] = bases(
    [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ],
    3,
);
const DISTANCES: [(u16, u8); 30] = bases(
    [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ],
    1,
);
/// The order in which a block has the lengths of the codes for its other codes. The rare ones are at
/// the end, where a block can leave them out.
const ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Each one begins where the one before ends.
const fn bases<const N: usize>(bits: [u8; N], first: u16) -> [(u16, u8); N] {
    let mut all = [(0, 0); N];
    let (mut i, mut next) = (0, first);
    while i < N {
        all[i] = (next, bits[i]);
        next += 1 << bits[i];
        i += 1;
    }
    // The longest length has a code of its own, although the one before could say it as well.
    if first == 3 {
        all[N - 1].0 = 258;
    }
    all
}

/// The packed bytes, bit by bit from the low end of each.
struct Bits<'a> {
    data: &'a [u8],
    held: u64,
    count: u32,
}

impl Bits<'_> {
    /// The next bits, without taking them. After the end there are zeros.
    fn look(&mut self, count: u32) -> usize {
        while self.count < count
            && let Some((first, rest)) = self.data.split_first()
        {
            self.held |= u64::from(*first) << self.count;
            self.count += 8;
            self.data = rest;
        }
        (self.held & ((1 << count) - 1)) as usize
    }

    fn drop(&mut self, count: u32) -> Option<()> {
        self.count = self.count.checked_sub(count)?;
        self.held >>= count;
        Some(())
    }

    fn take(&mut self, count: u32) -> Option<usize> {
        let bits = self.look(count);
        self.drop(count)?;
        Some(bits)
    }

    /// Whole bytes. The two numbers before them have taken all bits that were held.
    fn bytes(&mut self, count: usize) -> Option<&[u8]> {
        if self.count != 0 {
            return None;
        }
        let (bytes, rest) = self.data.split_at_checked(count)?;
        self.data = rest;
        Some(bytes)
    }
}

/// For every possible run of `bits` bits the symbol that they begin with, and the length of its code
/// in the low four bits. Zero is no code.
struct Codes {
    bits: u32,
    table: Vec<u16>,
}

impl Codes {
    /// From the length of the code of each symbol. Zero means that it does not occur.
    fn new(lengths: &[u8]) -> Option<Self> {
        let bits = usize::from(lengths.iter().copied().max()?);
        let mut counts = [0u32; LONGEST + 1];
        for length in lengths.iter().filter(|length| **length != 0) {
            counts[usize::from(*length)] += 1;
        }
        let mut next = [0u32; LONGEST + 2];
        for length in 1..=LONGEST {
            next[length + 1] = (next[length] + counts[length]) << 1;
            // More codes than there are.
            if next[length] + counts[length] > 1 << length {
                return None;
            }
        }
        let mut table = vec![0; 1 << bits];
        for (symbol, length) in (0u16..).zip(lengths).filter(|(_, length)| **length != 0) {
            let length = usize::from(*length);
            let code = next[length];
            next[length] += 1;
            // The bits of a code come in the other order than all others.
            let first = (code.reverse_bits() >> (32 - length)) as usize;
            for place in table[first..].iter_mut().step_by(1 << length) {
                *place = symbol << 4 | length as u16;
            }
        }
        let bits = bits as u32;
        Some(Self { bits, table })
    }

    fn next(&self, from: &mut Bits) -> Option<usize> {
        let entry = self.table[from.look(self.bits)];
        from.drop(u32::from(entry & 15)).filter(|_| entry != 0)?;
        Some(usize::from(entry >> 4))
    }
}

/// The codes for bytes and lengths, and those for distances, of the block that begins here.
fn codes(from: &mut Bits) -> Option<[Codes; 2]> {
    let literals = from.take(5)? + 257;
    let distances = from.take(5)? + 1;
    let count = from.take(4)? + 4;
    let mut lengths = [0; ORDER.len()];
    for place in &ORDER[..count] {
        lengths[*place] = from.take(3)? as u8;
    }
    let codes = Codes::new(&lengths)?;
    let mut lengths = Vec::with_capacity(literals + distances);
    while lengths.len() < literals + distances {
        let (value, times) = match codes.next(from)? {
            16 => (*lengths.last()?, from.take(2)? + 3),
            17 => (0, from.take(3)? + 3),
            18 => (0, from.take(7)? + 11),
            length => (length as u8, 1),
        };
        lengths.resize(lengths.len() + times, value);
    }
    let (of_literals, of_distances) = lengths.split_at(literals);
    // The last run can go too far.
    if of_distances.len() != distances {
        return None;
    }
    Some([Codes::new(of_literals)?, Codes::new(of_distances)?])
}

/// The codes of a block that has none of its own.
fn usual() -> Option<[Codes; 2]> {
    let mut lengths = [8; 288];
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    Some([Codes::new(&lengths)?, Codes::new(&[5; 32])?])
}

/// A length and distance can refer back at most 32 KiB. Once an
/// entire row is older, the PNG filters may safely change its bytes.
const HISTORY: usize = 32 << 10;

fn deliver(
    out: &mut Vec<u8>,
    stride: usize,
    remaining: &mut usize,
    row: &mut impl FnMut(&mut [u8]) -> Option<()>,
) -> Option<()> {
    let ready = (out.len() - HISTORY) / stride * stride;
    for bytes in out[..ready].chunks_exact_mut(stride) {
        row(bytes)?;
    }
    out.copy_within(ready.., 0);
    out.truncate(out.len() - ready);
    *remaining -= ready;
    Some(())
}

/// Give the caller one complete row at a time. It must discard the
/// result if a later row fails or the total length is wrong.
pub fn rows(
    packed: &[u8],
    stride: usize,
    height: usize,
    mut row: impl FnMut(&mut [u8]) -> Option<()>,
) -> Option<()> {
    let mut remaining = stride.checked_mul(height)?;
    if stride == 0 || stride > HISTORY {
        return None;
    }
    let (head, data) = packed.split_first_chunk::<2>()?;
    // The method and the check of both bytes, and no words that both sides know beforehand.
    if head[0] & 15 != 8 || head[1] & 32 != 0 || u16::from_be_bytes(*head) % 31 != 0 {
        return None;
    }
    let mut from = Bits {
        data,
        held: 0,
        count: 0,
    };
    // Release rows at 64 KiB. A single stored block can add 65,535
    // bytes before the next opportunity to release them.
    let mut out = Vec::with_capacity(remaining.min(4 * HISTORY));
    loop {
        let is_last = from.take(1)? == 1;
        let [literals, distances] = match from.take(2)? {
            0 => {
                from.drop(from.count % 8)?;
                let [count, check] = [from.take(16)?, from.take(16)?];
                if count ^ check != 0xffff || count > remaining - out.len() {
                    return None;
                }
                out.extend_from_slice(from.bytes(count)?);
                if out.len() >= 2 * HISTORY {
                    deliver(&mut out, stride, &mut remaining, &mut row)?;
                }
                if is_last {
                    break;
                }
                continue;
            }
            1 => usual()?,
            2 => codes(&mut from)?,
            _ => return None,
        };
        loop {
            let symbol = literals.next(&mut from)?;
            if symbol == 256 {
                break;
            }
            let copy = if let Ok(byte) = u8::try_from(symbol) {
                out.push(byte);
                0
            } else {
                let (base, bits) = *LENGTHS.get(symbol - 257)?;
                usize::from(base) + from.take(bits.into())?
            };
            if out.len() + copy > remaining {
                return None;
            }
            if copy != 0 {
                let (base, bits) = *DISTANCES.get(distances.next(&mut from)?)?;
                let back = usize::from(base) + from.take(bits.into())?;
                let start = out.len().checked_sub(back)?;
                // What it copies can be what it has just written.
                let mut left = copy;
                while left != 0 {
                    let part = left.min(out.len() - start);
                    out.extend_from_within(start..start + part);
                    left -= part;
                }
            }
            if out.len() >= 2 * HISTORY {
                deliver(&mut out, stride, &mut remaining, &mut row)?;
            }
        }
        if is_last {
            break;
        }
    }
    if out.len() != remaining {
        return None;
    }
    for bytes in out.chunks_exact_mut(stride) {
        row(bytes)?;
    }
    Some(())
}
