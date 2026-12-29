// SPDX-License-Identifier: GPL-2.0-or-later
//! Matroska SimpleBlock and BlockGroup. Preserve decode order even
//! when a block has a negative offset from the cluster timestamp.
use super::ebml::{Fields, delta, index};
use super::{Format, Tracks, bad, unsupported};
use lumo_line::cast::{media::PICTURE, sound::LONGEST};
use std::collections::VecDeque;
use std::io::Result;

#[derive(Debug)]
pub struct Packet {
    pub format: Format,
    /// Presentation time in nanoseconds, in the film's clock.
    pub pts: i64,
    pub key: bool,
    data: Vec<u8>,
    start: usize,
}
impl Packet {
    pub(crate) fn whole(format: Format, pts: i64, key: bool, data: Vec<u8>) -> Self {
        Self {
            format,
            pts,
            key,
            data,
            start: 0,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data[self.start..]
    }

    /// A VP9 block needs no length conversion or additional headers.
    pub(crate) fn into_bytes(mut self) -> Vec<u8> {
        self.data.drain(..self.start);
        self.data
    }
}

fn byte(data: &mut &[u8]) -> Result<u8> {
    let (b, rest) = data.split_first().ok_or_else(bad)?;
    *data = rest;
    Ok(*b)
}

/// The final frame takes exactly the remaining space.
fn lengths(data: &mut &[u8], lace: u8) -> Result<Vec<usize>> {
    if lace == 0 {
        return Ok(vec![data.len()]);
    }
    let count = usize::from(byte(data)?) + 1;
    if count < 2 {
        return Err(bad());
    }
    let mut sizes = Vec::with_capacity(count);
    let mut remaining = data.len();
    for i in 0..count - 1 {
        let n = match lace {
            1 => {
                let mut n = 0;
                loop {
                    let part = byte(data)?;
                    n += usize::from(part);
                    if part < 255 {
                        break;
                    }
                }
                n
            }
            2 => {
                if !data.len().is_multiple_of(count) {
                    return Err(bad());
                }
                data.len() / count
            }
            3 if i == 0 => usize::try_from(index(data)?).map_err(|_| bad())?,
            3 => {
                let size = sizes[i - 1] as i64 + delta(data)?;
                usize::try_from(size).map_err(|_| bad())?
            }
            _ => return Err(bad()),
        };
        remaining = remaining.checked_sub(n).ok_or_else(bad)?;
        sizes.push(n);
    }
    let sum = sizes.iter().sum::<usize>();
    sizes.push(data.len().checked_sub(sum).ok_or_else(bad)?);
    if sizes.contains(&0) {
        return Err(bad());
    }
    Ok(sizes)
}

pub(super) struct Clock {
    pub scale: u64,
    pub cluster: u64,
    pub base: i64,
}

impl Tracks {
    pub(super) fn packets(
        &self,
        data: Vec<u8>,
        group: bool,
        clock: Clock,
        queue: &mut VecDeque<Packet>,
    ) -> Result<()> {
        let (mut raw, duration, reference) = if group {
            let fields = Fields::read(&data)?;
            if fields.get(0xa4).is_some() {
                return Err(unsupported());
            }
            (
                fields.need(0xa1)?,
                fields.optional(0x9b)?,
                Some(fields.get(0xfb).is_some()),
            )
        } else {
            (data.as_slice(), None, None)
        };
        let Some(track) = self.named(index(&mut raw)?) else {
            return Ok(());
        };
        let delta = i16::from_be_bytes([byte(&mut raw)?, byte(&mut raw)?]);
        let flags = byte(&mut raw)?;
        let key = reference.map_or(flags & 0x80 != 0, |r| !r);
        let lace = (flags >> 1) & 3;
        let format = track.format;
        let video = matches!(format, Format::Video(..));
        if video && (lace != 0 || flags & 0x08 != 0) {
            return Err(unsupported());
        }
        let sizes = lengths(&mut raw, lace)?;
        let max = if video { PICTURE } else { LONGEST };
        if sizes.iter().any(|&n| n == 0 || n > max) {
            return Err(unsupported());
        }
        let start = (i128::from(clock.cluster) + i128::from(delta)) * i128::from(clock.scale)
            + i128::from(clock.base)
            - i128::from(track.delay);
        let pts = i64::try_from(start).map_err(|_| bad())?;
        if !group && lace == 0 {
            // A simple video block keeps its original buffer.
            let start = data.len() - raw.len();
            queue.push_back(Packet {
                format,
                pts,
                key,
                data,
                start,
            });
            return Ok(());
        }
        let step = match (sizes.len(), duration, track.duration) {
            (1, _, _) => 0,
            (n, Some(ticks), _) if ticks != 0 => {
                ticks.checked_mul(clock.scale).ok_or_else(bad)? / n as u64
            }
            (_, _, Some(ns)) => ns,
            _ => return Err(unsupported()),
        };
        for (i, n) in sizes.into_iter().enumerate() {
            let (frame, tail) = raw.split_at_checked(n).ok_or_else(bad)?;
            let pts = i64::try_from(start + i as i128 * i128::from(step)).map_err(|_| bad())?;
            queue.push_back(Packet::whole(format, pts, key, frame.to_vec()));
            raw = tail;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn laces_check_every_size_before_splitting() {
        for (mode, head, want) in [
            (1, vec![2, 4, 2], vec![4, 2, 3]),
            (2, vec![2], vec![3, 3, 3]),
            (3, vec![2, 0x84, 0xbd], vec![4, 2, 3]),
        ] {
            let mut data = head;
            data.extend_from_slice(b"123456789");
            let mut rest = data.as_slice();
            assert_eq!(lengths(&mut rest, mode).unwrap(), want);
            assert_eq!(rest, b"123456789");
        }
        for (mode, mut data) in [
            (1, &[1, 255][..]),
            (1, &[1, 3, 2, 3]),
            (2, &[1, 1, 2, 3]),
            (3, &[2, 0x81, 0xb0, 1, 2, 3]),
            (3, &[1, 0]),
        ] {
            assert!(lengths(&mut data, mode).is_err());
        }
    }
}
