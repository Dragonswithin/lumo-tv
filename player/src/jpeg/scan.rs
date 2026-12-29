// SPDX-License-Identifier: GPL-2.0-or-later
//! One pass through the blocks of a photo.
//!
//! A plain file has one pass with all numbers of every block. A progressive one begins with a coarse
//! picture and has more passes, each for a band of numbers or for one more bit of them, see T.81
//! annex G. Such a pass has only one part of the picture, except for the first number of a block.
use super::entropy::{Bits, Code};
use super::{Frame, ORDER, Tables};

/// What a pass brings.
struct Pass {
    /// The band, in the order of the file.
    from: usize,
    to: usize,
    /// Below this bit nothing is known yet.
    bit: u32,
    /// Whether the numbers are known down to the bit above.
    is_finer: bool,
}

/// One part of the picture in a pass.
struct Source<'a> {
    part: usize,
    first: Option<&'a Code>,
    others: Option<&'a Code>,
    /// The first number of a block is the difference to the one before.
    last: i32,
}

/// All numbers of a block, each as large as it is.
fn whole(
    bits: &mut Bits,
    source: &mut Source,
    steps: &[u16; 64],
    block: &mut [i32; 64],
) -> Option<()> {
    let count = bits.value(source.first?)?;
    source.last = source.last.wrapping_add(bits.signed(u32::from(count & 15)));
    block[0] = source.last.wrapping_mul(steps[0].into());
    let others = source.others?;
    let mut at = 1;
    while at < 64 {
        let value = bits.value(others)?;
        let (zeros, count) = (usize::from(value >> 4), u32::from(value & 15));
        match (zeros, count) {
            (15, 0) => at += 16,
            (_, 0) => break,
            _ => {
                let place = *ORDER.get(at + zeros)?;
                block[place] = bits.signed(count) * i32::from(steps[place]);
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
    block: &mut [i16; 64],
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
    block: &mut [i16; 64],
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

/// Read a pass with this head from the beginning of `data`. Returns what comes after it.
pub(super) fn read<'a>(
    frame: &mut Frame,
    tables: &Tables,
    head: &[u8],
    restart: usize,
    data: &'a [u8],
) -> Option<&'a [u8]> {
    let (count, head) = head.split_first()?;
    let (sources, head) = head.split_at_checked(2 * usize::from(*count))?;
    let &[from, to, bits] = head.first_chunk::<3>()?;
    let mut parts = Vec::new();
    for [id, codes] in sources.as_chunks::<2>().0 {
        let part = frame.parts.iter().position(|part| part.id == *id)?;
        if parts.iter().any(|source: &Source| source.part == part) {
            return None;
        }
        parts.push(Source {
            part,
            first: tables.first.get(usize::from(codes >> 4))?.as_ref(),
            others: tables.others.get(usize::from(codes & 15))?.as_ref(),
            last: 0,
        });
    }
    let pass = Pass {
        from: from.into(),
        to: to.into(),
        bit: u32::from(bits & 15),
        is_finer: bits >> 4 != 0,
    };
    let is_band = match (pass.from, pass.to) {
        (0, 0) => true,
        (0, _) => false,
        (from, to) => from <= to && to < 64 && parts.len() == 1,
    };
    if parts.is_empty() || frame.is_progressive && (!is_band || pass.bit > 13) {
        return None;
    }
    // A pass with one part has only the blocks that can be seen, and no groups.
    let (groups, is_alone) = match &parts[..] {
        [one] => (frame.parts[one.part].blocks, true),
        _ => (frame.groups, false),
    };
    let mut bits = Bits::new(data);
    let mut empty = 0;
    for group in 0..groups[0] * groups[1] {
        if restart > 0 && group > 0 && group % restart == 0 {
            if bits.is_over() {
                return None;
            }
            bits.restart()?;
            parts.iter_mut().for_each(|source| source.last = 0);
            empty = 0;
        }
        let [x, y] = [group % groups[0], group / groups[0]];
        for source in &mut parts {
            let part = &mut frame.parts[source.part];
            let share = if is_alone { [1, 1] } else { part.share };
            for number in 0..share[0] * share[1] {
                let x = x * share[0] + number % share[0];
                let y = y * share[1] + number / share[0];
                if !frame.is_progressive {
                    let mut block = [0; 64];
                    let steps = tables.steps[part.steps].as_ref()?;
                    whole(&mut bits, source, steps, &mut block)?;
                    part.plane.draw([x, y], &block);
                    continue;
                }
                let at = y * part.kept[0] + x;
                let block = &mut part.waiting.as_chunks_mut::<64>().0[at];
                match (pass.from, pass.is_finer) {
                    (0, false) => {
                        let count = bits.value(source.first?)?;
                        let more = bits.signed(u32::from(count & 15));
                        source.last = source.last.wrapping_add(more);
                        block[0] = (source.last << pass.bit) as i16;
                    }
                    (0, true) => block[0] |= (bits.take(1) << pass.bit) as i16,
                    (_, false) => begin(&mut bits, source.others?, &pass, &mut empty, block)?,
                    (_, true) => go_on(&mut bits, source.others?, &pass, &mut empty, block)?,
                }
            }
        }
        if x + 1 == groups[0] && bits.is_over() {
            return None;
        }
    }
    Some(bits.rest())
}
