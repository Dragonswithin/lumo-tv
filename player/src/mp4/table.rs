// SPDX-License-Identifier: GPL-2.0-or-later
//! Walk sizes, chunk layout, decode time and composition offset in
//! parallel. Never allocate an expanded timestamp or offset per sample.
use super::boxes::{Boxes, word};
use super::description::{Clock, Description, SECOND};
use super::{Step, bad, unsupported};
use crate::matroska::{Format, Track};
use lumo_line::cast::{media::PICTURE, sound::LONGEST};
use std::io::Result;

// About seven hours at 60 fps, or nine hours of 48 kHz AAC. Also
// bounds work for a fabricated constant-size track with one chunk.
const MAX: usize = 1_500_000;
const STRIDE: usize = 512;
const DAY: i64 = 24 * 3600 * SECOND;

fn rows(data: &[u8], width: usize, signed: bool) -> Result<&[u8]> {
    let version = word(data, 0)?;
    if version != 0 && !(signed && version == 1 << 24) {
        return Err(unsupported());
    }
    let count = word(data, 4)? as usize;
    if count == 0 || count > MAX || data.len() != 8 + count * width {
        return Err(bad());
    }
    Ok(&data[8..])
}

fn table<const N: usize>(data: &[u8], signed: bool) -> Result<Vec<[u32; N]>> {
    let raw = rows(data, N * 4, signed)?;
    let mut result = Vec::with_capacity(raw.len() / (N * 4));
    for row in raw.chunks_exact(N * 4) {
        let mut entry = [0; N];
        for (out, field) in entry.iter_mut().zip(row.as_chunks::<4>().0) {
            *out = u32::from_be_bytes(*field);
        }
        result.push(entry);
    }
    Ok(result)
}

/// Where the chunks begin, no larger in memory than in the file.
enum Offsets {
    Narrow(Vec<u32>),
    Wide(Vec<u64>),
}

impl Offsets {
    fn new(samples: &Boxes<'_>) -> Result<Self> {
        match (samples.get(b"stco")?, samples.get(b"co64")?) {
            (Some(narrow), None) => Ok(Self::Narrow(
                rows(narrow, 4, false)?
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| u32::from_be_bytes(*b))
                    .collect(),
            )),
            (None, Some(wide)) => Ok(Self::Wide(
                rows(wide, 8, false)?
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|b| u64::from_be_bytes(*b))
                    .collect(),
            )),
            _ => Err(bad()),
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Narrow(all) => all.len(),
            Self::Wide(all) => all.len(),
        }
    }

    fn get(&self, chunk: usize) -> Option<u64> {
        match self {
            Self::Narrow(all) => all.get(chunk).copied().map(u64::from),
            Self::Wide(all) => all.get(chunk).copied(),
        }
    }
}

struct Sizes {
    count: usize,
    fixed: u32,
    sizes: Vec<u32>,
}

impl Sizes {
    fn new(data: &[u8], limit: usize) -> Result<Self> {
        if word(data, 0)? != 0 {
            return Err(unsupported());
        }
        let fixed = word(data, 4)?;
        let count = word(data, 8)? as usize;
        if !(1..=MAX).contains(&count) {
            return Err(unsupported());
        }
        let n = if fixed == 0 { count } else { 0 };
        if data.len() != 12 + n * 4 {
            return Err(bad());
        }
        let sizes: Vec<_> = data[12..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_be_bytes(*b))
            .collect();
        if sizes.contains(&0) {
            return Err(bad());
        }
        if fixed as usize > limit || sizes.iter().any(|&s| s as usize > limit) {
            return Err(unsupported());
        }
        Ok(Self {
            count,
            fixed,
            sizes,
        })
    }
}

fn shift_ticks(raw: u32, signed: bool) -> i64 {
    if signed {
        i64::from(raw as i32)
    } else {
        i64::from(raw)
    }
}

/// Equal decode steps can still give uneven presentation. Each run
/// shifts a consecutive group of samples by the same amount. Require
/// them to cover every presentation slot exactly once, in any order.
/// Count, step and run lengths have already been checked. At MAX
/// samples the temporary bit set needs 187,500 bytes.
pub(super) fn steady(count: usize, step: u32, shifts: &[[u32; 2]], signed: bool) -> bool {
    if shifts.len() < 2 {
        return true;
    }
    let step = i64::from(step);
    let starts = || {
        let mut dts = 0;
        shifts.iter().map(move |&[length, raw]| {
            let first = dts + shift_ticks(raw, signed);
            dts += i64::from(length) * step;
            (first, length)
        })
    };
    let origin = starts().map(|(first, _)| first).min().unwrap();
    let mut used = vec![0u8; count.div_ceil(8)];
    for (first, length) in starts() {
        let elapsed = first - origin;
        let slot = elapsed / step;
        if elapsed % step != 0 || slot + i64::from(length) > count as i64 {
            return false;
        }
        for i in slot as usize..slot as usize + length as usize {
            let mask = 1 << (i % 8);
            if used[i / 8] & mask != 0 {
                return false;
            }
            used[i / 8] |= mask;
        }
    }
    true
}

#[derive(Clone, Copy, Default)]
struct Run {
    row: usize,
    used: u32,
}

impl Run {
    fn next(&mut self, runs: &[[u32; 2]]) -> Result<u32> {
        let &[length, value] = runs.get(self.row).ok_or_else(bad)?;
        self.used += 1;
        if self.used == length {
            self.used = 0;
            self.row += 1;
        }
        Ok(value)
    }
}

#[derive(Clone, Copy, Default)]
struct Cursor {
    sample: usize,
    chunk: usize,
    layout: usize,
    in_chunk: u32,
    byte: u64,
    dts: i64,
    step: Run,
    shift: Run,
    sync: usize,
}

pub(super) struct Sample {
    pub(super) at: u64,
    pub(super) len: usize,
    pub(super) pts: i64,
    end_tick: i64,
    pub(super) key: bool,
}

pub(super) struct Index {
    pub(super) format: Format,
    clock: Clock,
    sizes: Sizes,
    offsets: Offsets,
    chunks: Vec<[u32; 3]>,
    steps: Vec<[u32; 2]>,
    shifts: Vec<[u32; 2]>,
    signed: bool,
    keys: Vec<[u32; 1]>,
    cursor: Cursor,
    // Store at most one complete cursor per 512 samples. A seek
    // advances from here through tables alone without reading media.
    marks: Vec<(i64, Cursor)>,
    latest_key: Option<i64>,
    pub(super) last_pts: i64,
    end_tick: i64,
}

/// A phone recording can put two samples slightly closer together
/// and leave a longer gap after them. Count the extra work across
/// consecutive samples. At most one picture can be early, and the
/// whole track still has to fit the decoder rate (one tick of rounding).
/// Process a run in constant space. The balance within it is monotone.
fn within_rate(steps: &[[u32; 2]], timescale: u32, maximum: u16) -> bool {
    let scale = u128::from(timescale);
    let rate = u128::from(maximum);
    let mut early = 0u128;
    let mut total = 0u128;
    let mut time = 0u128;
    for &[count, duration] in steps {
        let work = u128::from(count) * scale;
        let budget = u128::from(count) * u128::from(duration) * rate;
        early = (early + work).saturating_sub(budget);
        if early > scale {
            return false;
        }
        total += work;
        time += budget;
    }
    total <= time + rate
}

impl Index {
    pub(super) fn new(desc: Description<'_>, stage: &mut Step) -> Result<(Track, Self)> {
        let Description {
            mut track,
            clock,
            samples,
        } = desc;
        let limit = match track.format {
            Format::Video(..) => PICTURE,
            Format::Sound(..) => LONGEST,
        };
        let sizes = Sizes::new(samples.need(b"stsz")?, limit)?;
        let offsets = Offsets::new(&samples)?;
        let chunks = table::<3>(samples.need(b"stsc")?, false)?;
        let mut covered = 0u64;
        for (i, &[first, n, id]) in chunks.iter().enumerate() {
            let end = chunks.get(i + 1).map_or(offsets.len() as u32 + 1, |r| r[0]);
            if (i == 0 && first != 1) || first >= end || end as usize > offsets.len() + 1 || n == 0
            {
                return Err(bad());
            }
            if id != 1 {
                return Err(unsupported());
            }
            covered += u64::from(end - first) * u64::from(n);
        }
        if covered != sizes.count as u64 {
            return Err(bad());
        }
        let steps = table::<2>(samples.need(b"stts")?, false)?;
        let composition = samples.get(b"ctts")?;
        let shifts = composition
            .map(|r| table::<2>(r, true))
            .transpose()?
            .unwrap_or_default();
        let signed = composition.is_some_and(|b| b[0] == 1);
        for runs in [&steps, &shifts] {
            if !runs.is_empty()
                && (runs.iter().any(|r| r[0] == 0)
                    || runs.iter().map(|r| u64::from(r[0])).sum::<u64>() != sizes.count as u64)
            {
                return Err(bad());
            }
        }
        let mut ticks = 0i64;
        for &[n, delta] in &steps {
            if delta == 0 {
                return Err(bad());
            }
            ticks += i64::from(n) * i64::from(delta);
        }
        let length = clock.span(ticks)?;
        if !(1..=DAY).contains(&length) {
            return Err(unsupported());
        }
        if let Format::Video(code, size) = track.format {
            let max = code.rate(size).ok_or_else(unsupported)?;
            if !within_rate(&steps, clock.scale, max) {
                *stage = Step::Rate;
                return Err(unsupported());
            }
        }
        let step = steps[0][1];
        if steps.iter().all(|s| s[1] == step)
            && (!matches!(track.format, Format::Video(..))
                || steady(sizes.count, step, &shifts, signed))
        {
            track.duration = Some(clock.span(i64::from(step))? as u64);
        }
        let keys = samples
            .get(b"stss")?
            .map(|d| table::<1>(d, false))
            .transpose()?
            .unwrap_or_default();
        if keys.first().is_some_and(|k| k[0] != 1) {
            return Err(unsupported());
        }
        if keys.last().is_some_and(|k| k[0] as usize > sizes.count)
            || keys.windows(2).any(|w| w[0][0] >= w[1][0])
        {
            return Err(bad());
        }
        let format = track.format;
        Ok((
            track,
            Self {
                format,
                clock,
                sizes,
                offsets,
                chunks,
                steps,
                shifts,
                signed,
                keys,
                cursor: Cursor::default(),
                marks: Vec::new(),
                latest_key: None,
                last_pts: i64::MIN,
                end_tick: i64::MIN,
            },
        ))
    }

    pub(super) fn position(&self) -> Option<u64> {
        let c = self.cursor;
        if c.sample == self.sizes.count {
            return None;
        }
        if c.in_chunk == 0 {
            self.offsets.get(c.chunk)
        } else {
            Some(c.byte)
        }
    }

    pub(super) fn next(&mut self) -> Result<Sample> {
        let at = self.position().ok_or_else(bad)?;
        let c = &mut self.cursor;
        let key = self.keys.is_empty() || self.keys.get(c.sync) == Some(&[c.sample as u32 + 1]);
        if key {
            c.sync += 1;
        }
        let len = self
            .sizes
            .sizes
            .get(c.sample)
            .copied()
            .unwrap_or(self.sizes.fixed) as usize;
        if self
            .chunks
            .get(c.layout + 1)
            .is_some_and(|row| row[0] as usize == c.chunk + 1)
        {
            c.layout += 1;
        }
        c.in_chunk += 1;
        c.byte = at.checked_add(len as u64).ok_or_else(bad)?;
        if c.in_chunk == self.chunks[c.layout][1] {
            c.chunk += 1;
            c.in_chunk = 0;
        }
        let shift = if self.shifts.is_empty() {
            0
        } else {
            c.shift.next(&self.shifts)?
        };
        let offset = shift_ticks(shift, self.signed);
        let pts = self.clock.stamp(c.dts + offset)?;
        c.dts += i64::from(c.step.next(&self.steps)?);
        c.sample += 1;
        Ok(Sample {
            at,
            len,
            pts,
            end_tick: c.dts + offset,
            key,
        })
    }

    pub(super) fn check(&mut self) -> Result<(u64, i64)> {
        let before = self.cursor;
        let sample = self.next()?;
        if !(-10 * SECOND..=DAY + 10 * SECOND).contains(&sample.pts) {
            return Err(unsupported());
        }
        // The last sample in file order need not be last on screen.
        // Add each sample's own duration before comparing their ends.
        // Convert just the latest end to avoid another division per packet.
        self.last_pts = self.last_pts.max(sample.pts);
        self.end_tick = self.end_tick.max(sample.end_tick);
        if sample.key {
            if self.latest_key.is_some_and(|prev| sample.pts <= prev) {
                return Err(unsupported());
            }
            self.latest_key = Some(sample.pts);
            if self
                .marks
                .last()
                .is_none_or(|(_, old)| before.sample >= old.sample + STRIDE)
            {
                self.marks.push((sample.pts, before));
            }
        }
        Ok((self.cursor.byte, sample.pts))
    }

    pub(super) fn end(&self) -> Result<i64> {
        self.clock.stamp(self.end_tick)
    }

    pub(super) fn reset(&mut self) -> Result<()> {
        if self.cursor.sample != self.sizes.count
            || self.cursor.chunk != self.offsets.len()
            || self.marks.is_empty()
        {
            return Err(bad());
        }
        // Keep one complete timeline. A trimmed or repeated edit needs
        // a different sequence of packets from the server.
        let until = self.end()?;
        if until > DAY + 10 * SECOND
            || self
                .clock
                .end()
                .is_some_and(|end| end.abs_diff(until) > 100_000_000)
        {
            return Err(unsupported());
        }
        self.cursor = Cursor::default();
        Ok(())
    }

    pub(super) fn seek(&mut self, to: i64) -> Result<()> {
        let next = self.marks.partition_point(|(time, _)| *time <= to);
        let mut best = self.marks[next.saturating_sub(1)].1;
        self.cursor = best;
        while self.position().is_some() {
            let before = self.cursor;
            let sample = self.next()?;
            if sample.key {
                if sample.pts > to {
                    break;
                }
                best = before;
            }
        }
        self.cursor = best;
        Ok(())
    }
}

#[cfg(test)]
mod rate_tests {
    use super::within_rate;

    #[test]
    fn phone_timing_may_advance_one_picture_but_cannot_bank_idle_time() {
        // Identical counts and total duration. Three adjacent short
        // samples would put the decoder more than one frame behind.
        let short = [1, 8];
        let long = [1, 26];
        assert!(within_rate(
            &[short, long, short, long, short, long],
            1000,
            60
        ));
        assert!(!within_rate(&[[3, 26], [3, 8]], 1000, 60));
        assert!(!within_rate(&[[3, 8], [3, 26]], 1000, 60));
        // A truncated final hold is not a second frame at this rate.
        assert!(within_rate(&[[29, 33], [1, 1]], 1000, 60));
        assert!(within_rate(&[[1, 16], [2, 17]], 1000, 60));
        assert!(within_rate(&[[2, 16], [1, 17]], 1000, 60));
        assert!(!within_rate(&[[3, 16]], 1000, 60));
        assert!(!within_rate(&[[60, 1499]], 90000, 60));
        assert!(within_rate(&[[60, 1500]], 90000, 60));
    }
}
