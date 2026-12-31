// SPDX-License-Identifier: GPL-2.0-or-later
//! Reads photos, as ITU-T T.81 describes JPEG, in the size in which the TV shows them.
//!
//! Immich sends its previews in this format alone and in one size for every device: 1440 points on the
//! short side, in one pass, with a color for each point and in the colors of newer phones. A photo is made of
//! blocks with eight by eight points, and each has its coarse parts first. So a smaller picture
//! needs only a part of every block. `plane` makes each block as small as the room allows and then
//! brings the color, which most files have in fewer points, and the brightness to the same size.
//!
//! `read` goes through the pieces of a file. `scan` reads the blocks of one pass, with `entropy` for
//! the bits. A file has all of a block at once, or, if it is progressive, a little more in each
//! pass. Then all blocks wait in memory. `gamut` turns the colors of newer phones into the ones of
//! the screen. `crew` lets more than one core work on a photo. Arithmetic coding, twelve bits and the four colors of a printer have no picture here,
//! because no preview has them.
//!
//! Every file comes from outside. One that is damaged or too large is no picture, and nothing here
//! can fail in another way.
mod crew;
mod entropy;
mod gamut;
mod orientation;
mod plane;
mod scan;
#[cfg(test)]
mod tests;

use crate::png::Image;
use entropy::Code;
use gamut::Gamut;
use orientation::Orientation;
use plane::{Plane, Rows};

// A progressive camera photo can occupy 24 MiB of coefficients alone.
// Only one such decode fits into the 64 MiB that Player has besides a film. Hold
// this only on the two artwork threads, never across a server request.
pub(crate) static PHOTO: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Points of a file. A camera has fewer, and more would take too long.
const MOST_POINTS: usize = 64 << 20;
/// Numbers of a progressive file that wait in memory, two bytes each. The base lets Player have 64 MB
/// besides a film, and Player ends if it needs more. This is enough for 2900 by 1440 points, each with a color.
const MOST_WAITING: usize = 12 << 20;
/// A progressive file has about ten passes. Each one more costs time for all blocks.
const MOST_SCANS: usize = 64;

/// The numbers of a block, row by row, as the file has them.
type Block = [i16; 64];

/// The place in a block, row by row, of each number in the order of a file: from the coarse ones at
/// the upper left to the fine ones, along the diagonals and back again.
const ORDER: [usize; 64] = {
    let mut order = [0; 64];
    let (mut x, mut y, mut at) = (0, 0, 0);
    while at < 64 {
        order[at] = 8 * y + x;
        let goes_up = (x + y) % 2 == 0;
        // At an edge the way turns around.
        (x, y) = match goes_up {
            true if x == 7 => (x, y + 1),
            true if y == 0 => (x + 1, y),
            true => (x + 1, y - 1),
            false if y == 7 => (x + 1, y),
            false if x == 0 => (x, y + 1),
            false => (x - 1, y + 1),
        };
        at += 1;
    }
    order
};

/// The tables that a file brings along. Each kind has four places.
#[derive(Default)]
struct Tables {
    /// How coarse each number of a block is, row by row.
    steps: [Option<[u16; 64]>; 4],
    /// For the first number of a block, and for the others.
    first: [Option<Code>; 4],
    others: [Option<Code>; 4],
}

/// Brightness or a part of the color.
struct Part {
    id: u8,
    /// Blocks of each group, across and down. The part with most of them has the most points.
    share: [usize; 2],
    steps: usize,
    /// Blocks that belong to the picture, and those in memory, which fill the last group.
    blocks: [usize; 2],
    kept: [usize; 2],
    plane: Plane,
    /// The numbers of all blocks of a progressive file.
    waiting: Vec<Block>,
}

struct Frame {
    size: [usize; 2],
    is_progressive: bool,
    parts: Vec<Part>,
    /// Groups of blocks, across and down.
    groups: [usize; 2],
}

fn word(bytes: &[u8]) -> Option<usize> {
    bytes
        .first_chunk()
        .map(|two| u16::from_be_bytes(*two).into())
}

/// The largest size with the same form that has room. A picture never gets larger.
pub(crate) fn fit([width, height]: [usize; 2], room: [u16; 2]) -> [usize; 2] {
    let [most_wide, most_high] = room.map(usize::from);
    if width <= most_wide && height <= most_high {
        return [width, height];
    }
    let scaled = |way: usize, to: usize, from: usize| ((way * to + from / 2) / from).max(1);
    if width * most_high >= height * most_wide {
        [most_wide, scaled(height, most_wide, width)]
    } else {
        [scaled(width, most_high, height), most_high]
    }
}

impl Tables {
    fn read_steps(&mut self, mut data: &[u8]) -> Option<()> {
        while let Some((&head, rest)) = data.split_first() {
            let is_wide = match head >> 4 {
                0 => false,
                1 => true,
                _ => return None,
            };
            let (numbers, rest) = rest.split_at_checked(if is_wide { 128 } else { 64 })?;
            let mut steps = [0; 64];
            for (at, place) in ORDER.into_iter().enumerate() {
                steps[place] = match is_wide {
                    true => word(&numbers[2 * at..])? as u16,
                    false => numbers[at].into(),
                };
            }
            *self.steps.get_mut(usize::from(head & 15))? = Some(steps);
            data = rest;
        }
        Some(())
    }

    fn read_codes(&mut self, mut data: &[u8]) -> Option<()> {
        while let Some((&head, rest)) = data.split_first() {
            let (counts, rest) = rest.split_first_chunk::<16>()?;
            let count = counts.iter().map(|count| usize::from(*count)).sum();
            let (values, rest) = rest.split_at_checked(count)?;
            let codes = match head >> 4 {
                0 => &mut self.first,
                1 => &mut self.others,
                _ => return None,
            };
            *codes.get_mut(usize::from(head & 15))? = Some(Code::new(counts, values)?);
            data = rest;
        }
        Some(())
    }
}

impl Frame {
    fn read(data: &[u8], is_progressive: bool, room: [u16; 2]) -> Option<Self> {
        let (&[8, high, higher, wide, wider, count], parts) = data.split_first_chunk::<6>()? else {
            return None;
        };
        let size = [word(&[wide, wider])?, word(&[high, higher])?];
        let points = size[0] * size[1];
        let count = usize::from(count);
        if points == 0 || points > MOST_POINTS || ![1, 3].contains(&count) {
            return None;
        }
        let parts = parts.as_chunks::<3>().0.get(..count)?;
        let share = |part: &[u8; 3]| [part[1] >> 4, part[1] & 15].map(usize::from);
        let is_share = |part| share(part).iter().all(|way| (1..=4).contains(way));
        if !parts.iter().all(is_share) {
            return None;
        }
        let most = [0, 1].map(|way| parts.iter().map(|part| share(part)[way]).max().unwrap_or(1));
        let groups = [0, 1].map(|way| size[way].div_ceil(8 * most[way]));
        let target = fit(size, room);
        let mut waiting = 0;
        let parts = parts.iter().map(|part| {
            let share = share(part);
            let kept = [0, 1].map(|way| groups[way] * share[way]);
            let blocks = [0, 1].map(|way| (size[way] * share[way]).div_ceil(8 * most[way]));
            // How many points it has, in parts of one that `most` counts.
            let points = [0, 1].map(|way| size[way] * share[way]);
            waiting += if is_progressive {
                64 * kept[0] * kept[1]
            } else {
                0
            };
            Some(Part {
                id: part[0],
                share,
                steps: Some(usize::from(part[2])).filter(|table| *table < 4)?,
                blocks,
                kept,
                plane: Plane::new(points, most, target, kept),
                waiting: Vec::new(),
            })
        });
        let mut parts = parts.collect::<Option<Vec<_>>>()?;
        if waiting > MOST_WAITING {
            return None;
        }
        for part in &mut parts {
            if is_progressive {
                part.waiting = vec![[0; 64]; part.kept[0] * part.kept[1]];
            } else {
                part.plane.make_room();
            }
        }
        Some(Self {
            size: target,
            is_progressive,
            parts,
            groups,
        })
    }

    /// Bring the blocks that have waited into the picture. Each part makes room for the next one.
    fn finish(&mut self, tables: &Tables) -> Option<()> {
        for part in self
            .parts
            .iter_mut()
            .filter(|part| !part.waiting.is_empty())
        {
            let steps = tables.steps[part.steps].as_ref()?;
            let waiting = std::mem::take(&mut part.waiting);
            part.plane.make_room();
            let (turn, points) = part.plane.divide(1);
            let rows = waiting.chunks(part.kept[0]).zip(points);
            crew::share(Rows::draw, |give| {
                for (blocks, points) in rows {
                    give(Rows {
                        turn,
                        steps,
                        blocks: blocks.into(),
                        points,
                    });
                }
            });
        }
        Some(())
    }
}

/// The picture in a file, no larger than `room`.
pub fn read(file: &[u8], room: [u16; 2]) -> Option<Image> {
    let mut rest = file.strip_prefix(b"\xff\xd8")?;
    let mut tables = Tables::default();
    let mut header = None;
    let mut orientation = None;
    let mut frame: Option<Frame> = None;
    let mut gamut = Gamut::default();
    let mut is_plain = false;
    let mut restart = 0;
    let mut scans = 0;
    loop {
        // Between two pieces can be anything but a mark.
        let start = rest.iter().position(|byte| *byte == 0xff)?;
        let (kind, after) = rest[start + 1..].split_first()?;
        match kind {
            0xff => {
                rest = &rest[start + 1..];
                continue;
            }
            0 | 1 | 0xd0..=0xd8 => {
                rest = after;
                continue;
            }
            0xd9 => break,
            _ => {}
        }
        let length = word(after)?;
        let data = after.get(2..length)?;
        rest = &after[length..];
        match kind {
            0xc0..=0xc2 if header.is_none() => header = Some((data, *kind == 0xc2)),
            0xc4 => tables.read_codes(data)?,
            0xdb => tables.read_steps(data)?,
            0xdd => restart = word(data)?,
            // Other forms of the format, or a second picture in the first one.
            0xc0..=0xcf => return None,
            0xe1 if frame.is_none() && orientation.is_none() => {
                orientation = Orientation::read(data)
            }
            0xe2 => gamut.read(data),
            0xee if data.starts_with(b"Adobe") => is_plain = data.get(11) == Some(&0),
            0xda => {
                // Camera metadata may follow the size. Decide the
                // reduction only when we have to decode the first scan.
                if frame.is_none() {
                    let (header, progressive) = header?;
                    let room = orientation.unwrap_or_default().room(room);
                    frame = Some(Frame::read(header, progressive, room)?);
                }
                scans += 1;
                let frame = frame.as_mut().filter(|_| scans <= MOST_SCANS)?;
                rest = scan::read(frame, &tables, data, restart, rest)?;
            }
            _ => {}
        }
    }
    let mut frame = frame?;
    frame.finish(&tables)?;
    is_plain |= frame.parts.iter().map(|part| part.id).eq(*b"RGB");
    let planes: Vec<_> = frame.parts.iter().map(|part| &part.plane).collect();
    let change = gamut.change();
    let colors = plane::together(&planes, frame.size, is_plain, change.as_ref());
    let size = frame.size.map(|way| way as u16);
    // Release the decoded component planes before a possible transpose.
    drop(frame);
    Some(
        orientation
            .unwrap_or_default()
            .display(Image { size, colors }),
    )
}
