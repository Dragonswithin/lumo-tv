// SPDX-License-Identifier: GPL-2.0-or-later
//! One pass through the blocks of a photo.
//!
//! A plain file has one pass with all numbers of every block. A progressive one begins with a coarse
//! picture and has more passes, each for a band of numbers or for one more bit of them, see T.81
//! annex G. Such a pass has only one part of the picture, except for the first number of a block.
//!
//! The bits can only be read one after the other. In a plain file each row of blocks is ready after
//! that, and `crew` turns it into points while this goes on with the next one.
use super::entropy::{Bits, Code};
use super::plane::Rows;
use super::{Block, Frame, ORDER, Tables, crew};

/// What a pass brings.
struct Pass {
    /// The band, in the order of the file.
    from: usize,
    to: usize,
    /// Below this bit nothing is known yet.
    bit: u32,
    /// Whether the numbers are known down to the bit above.
    is_finer: bool,
    is_progressive: bool,
}

/// One part of the picture in a pass.
struct Source<'a> {
    /// Its blocks in each group, across and down, and all beside each other in memory.
    share: [usize; 2],
    row: usize,
    first: Option<&'a Code>,
    others: Option<&'a Code>,
    /// The first number of a block is the difference to the one before.
    last: i32,
}

/// All numbers of a block.
fn whole(bits: &mut Bits, source: &mut Source, block: &mut Block) -> Option<()> {
    let count = bits.value(source.first?)?;
    source.last = source.last.wrapping_add(bits.signed(u32::from(count & 15)));
    block[0] = source.last as i16;
    let others = source.others?;
    let mut at = 1;
    while at < 64 {
        let value = bits.value(others)?;
        let (zeros, count) = (usize::from(value >> 4), u32::from(value & 15));
        match (zeros, count) {
            (15, 0) => at += 16,
            (_, 0) => break,
            _ => {
                block[*ORDER.get(at + zeros)?] = bits.signed(count) as i16;
                at += zeros + 1;
            }
        }
    }
    Some(())
}

/// The first bits of a band. `empty` is how many blocks after this one have nothing in it.
fn begin(
    bits: &mut Bits,
    code: &Code,
    pass: &Pass,
    empty: &mut u32,
    block: &mut Block,
) -> Option<()> {
    if let Some(left) = empty.checked_sub(1) {
        *empty = left;
        return Some(());
    }
    let mut at = pass.from;
    while at <= pass.to {
        let value = bits.value(code)?;
        let (zeros, count) = (u32::from(value >> 4), u32::from(value & 15));
        match (zeros, count) {
            (15, 0) => at += 16,
            (_, 0) => {
                *empty = (1 << zeros) - 1 + bits.take(zeros) as u32;
                break;
            }
            _ => {
                at += zeros as usize;
                let place = *ORDER.get(at)?;
                block[place] = (bits.signed(count) << pass.bit) as i16;
                at += 1;
            }
        }
    }
    Some(())
}

/// One more bit of a number that is known already.
fn refine(bits: &mut Bits, number: &mut i16, bit: i16) {
    if bits.take(1) == 1 && *number & bit == 0 {
        *number = number.wrapping_add(if *number > 0 { bit } else { -bit });
    }
}

/// One more bit of a band, and the numbers that begin with it.
fn go_on(
    bits: &mut Bits,
    code: &Code,
    pass: &Pass,
    empty: &mut u32,
    block: &mut Block,
) -> Option<()> {
    let bit = 1_i16 << pass.bit;
    let mut at = pass.from;
    while *empty == 0 && at <= pass.to {
        let value = bits.value(code)?;
        let (mut zeros, count) = (u32::from(value >> 4), value & 15);
        let new = match (zeros, count) {
            (15, 0) => 0,
            (_, 0) => {
                *empty = (1 << zeros) + bits.take(zeros) as u32;
                break;
            }
            (_, 1) if bits.take(1) == 1 => bit,
            (_, 1) => -bit,
            _ => return None,
        };
        // Only numbers that were zero until now count as zeros.
        while at <= pass.to {
            let number = &mut block[ORDER[at]];
            at += 1;
            if *number != 0 {
                refine(bits, number, bit);
            } else if zeros == 0 {
                *number = new;
                break;
            } else {
                zeros -= 1;
            }
        }
    }
    if *empty > 0 {
        while at <= pass.to {
            let number = &mut block[ORDER[at]];
            if *number != 0 {
                refine(bits, number, bit);
            }
            at += 1;
        }
        *empty -= 1;
    }
    Some(())
}

/// The way through all blocks of a pass.
struct Reader<'a, 'b> {
    bits: Bits<'a>,
    pass: Pass,
    sources: Vec<Source<'b>>,
    /// Groups of blocks beside each other, and how many are done.
    groups: usize,
    done: usize,
    /// After so many groups there is a mark. Zero means never.
    restart: usize,
    /// Blocks from here on that have nothing in this band.
    empty: u32,
}

impl Reader<'_, '_> {
    /// The next row of groups. `rows` has the blocks of each source in it.
    fn row(&mut self, rows: &mut [&mut [Block]]) -> Option<()> {
        for x in 0..self.groups {
            if self.restart > 0 && self.done > 0 && self.done.is_multiple_of(self.restart) {
                if self.bits.is_over() {
                    return None;
                }
                self.bits.restart()?;
                self.sources.iter_mut().for_each(|source| source.last = 0);
                self.empty = 0;
            }
            self.done += 1;
            for (source, blocks) in self.sources.iter_mut().zip(rows.iter_mut()) {
                let [across, down] = source.share;
                for y in 0..down {
                    let first = y * source.row + x * across;
                    for block in blocks.get_mut(first..first + across)? {
                        let (bits, pass) = (&mut self.bits, &self.pass);
                        read_block(bits, pass, source, &mut self.empty, block)?;
                    }
                }
            }
        }
        (!self.bits.is_over()).then_some(())
    }
}

/// What this pass has of a block.
fn read_block(
    bits: &mut Bits,
    pass: &Pass,
    source: &mut Source,
    empty: &mut u32,
    block: &mut Block,
) -> Option<()> {
    match (pass.from, pass.is_finer) {
        _ if !pass.is_progressive => whole(bits, source, block)?,
        (0, false) => {
            let count = bits.value(source.first?)?;
            let more = bits.signed(u32::from(count & 15));
            source.last = source.last.wrapping_add(more);
            block[0] = (source.last << pass.bit) as i16;
        }
        (0, true) => block[0] |= (bits.take(1) << pass.bit) as i16,
        (_, false) => begin(bits, source.others?, pass, empty, block)?,
        (_, true) => go_on(bits, source.others?, pass, empty, block)?,
    }
    Some(())
}

/// Read a pass with this head from the beginning of `data`. Returns what comes after it.
pub(super) fn read<'a>(
    frame: &mut Frame,
    tables: &Tables,
    head: &[u8],
    restart: usize,
    data: &'a [u8],
) -> Option<&'a [u8]> {
    let (count, head) = head.split_first()?;
    let (ids, head) = head.split_at_checked(2 * usize::from(*count))?;
    let &[from, to, bits] = head.first_chunk::<3>()?;
    let pass = Pass {
        from: from.into(),
        to: to.into(),
        bit: u32::from(bits & 15),
        is_finer: bits >> 4 != 0,
        is_progressive: frame.is_progressive,
    };
    let is_band = match (pass.from, pass.to) {
        (0, 0) => true,
        (0, _) => false,
        (from, to) => from <= to && to < 64 && *count == 1,
    };
    if *count == 0 || pass.is_progressive && (!is_band || pass.bit > 13) {
        return None;
    }
    let mut groups = frame.groups;
    let mut left: Vec<_> = frame.parts.iter_mut().collect();
    let (mut parts, mut sources) = (Vec::new(), Vec::new());
    for [id, codes] in ids.as_chunks::<2>().0 {
        // A part that is here twice is not left the second time.
        let part = left.swap_remove(left.iter().position(|part| part.id == *id)?);
        let mut share = part.share;
        if *count == 1 {
            // A pass with one part has only the blocks that can be seen, and no groups.
            (groups, share) = (part.blocks, [1, 1]);
        }
        sources.push(Source {
            share,
            row: part.kept[0],
            first: tables.first.get(usize::from(codes >> 4))?.as_ref(),
            others: tables.others.get(usize::from(codes & 15))?.as_ref(),
            last: 0,
        });
        parts.push(part);
    }
    let sizes: Vec<_> = sources.iter().map(|one| one.row * one.share[1]).collect();
    let downs: Vec<_> = sources.iter().map(|one| one.share[1]).collect();
    let mut reader = Reader {
        bits: Bits::new(data),
        pass,
        sources,
        groups: groups[0],
        done: 0,
        restart,
        empty: 0,
    };
    if reader.pass.is_progressive {
        let waiting = parts.into_iter().zip(&sizes);
        let mut waiting: Vec<_> = waiting
            .map(|(part, size)| part.waiting.chunks_mut(*size))
            .collect();
        for _ in 0..groups[1] {
            let rows = waiting.iter_mut().map(Iterator::next);
            reader.row(&mut rows.collect::<Option<Vec<_>>>()?)?;
        }
        return Some(reader.bits.rest());
    }
    let mut planes = Vec::new();
    for (part, down) in parts.into_iter().zip(downs) {
        let steps = tables.steps[part.steps].as_ref()?;
        planes.push((steps, part.plane.divide(down)));
    }
    crew::share(Rows::draw, |give| {
        for _ in 0..groups[1] {
            let mut rows: Vec<_> = sizes.iter().map(|size| vec![[0; 64]; *size]).collect();
            reader.row(&mut rows.iter_mut().map(Vec::as_mut_slice).collect::<Vec<_>>())?;
            for ((steps, (turn, points)), blocks) in planes.iter_mut().zip(rows) {
                give(Rows {
                    turn,
                    steps,
                    blocks: blocks.into(),
                    points: points.next()?,
                });
            }
        }
        Some(())
    })?;
    Some(reader.bits.rest())
}
