// SPDX-License-Identifier: GPL-2.0-or-later
//! A picture in ordinary memory that knows where it is flat.
//!
//! Most of the screen is clear, and most of what Lumo draws has a single color: the ground
//! of a panel, the bar, a key. So a `Raster` divides each row into blocks of `BLOCK`
//! pixels. A block with a single color is only that color, in one word. Its pixels mean
//! nothing until a part of it gets another color, and then `Row::open` writes them. To
//! clear, fill, copy or compare such a block takes one step instead of one for each pixel.
//!
//! `Canvas` draws on one. `Layer` has one for each of its frames, which tells what is in
//! it. The kernel gives a page of the pixels only when something is written into it.
use std::ops::Range;

/// The pixels of a block, a multiple of 2. The more there are, the less it costs where the
/// picture is flat, and the more around every letter.
pub const BLOCK: usize = 16;

const PAIRS: usize = BLOCK / 2;

/// Changes with this many other blocks between them are reported on their own. A call of
/// the driver's `write` costs as much as five blocks in it.
const APART: usize = 6;

/// In the place of the color of a block that has more than one. No pixel has this value,
/// because a clear one is always 0.
const MIXED: u32 = 1;

/// The color of everything that nobody knows. No pixel has this value either.
const UNKNOWN: u32 = 2;

/// A picture. It starts clear.
#[derive(Default)]
pub struct Raster {
    /// The blocks in a row.
    blocks: usize,
    /// The color of each block, or `MIXED`.
    colors: Vec<u32>,
    pixels: Vec<[u32; BLOCK]>,
}

/// A part of a row.
pub enum Piece<'a> {
    /// All of its pixels have this color.
    Flat(u32),
    Mixed(&'a [u32]),
}

/// The blocks that have a part of these columns.
fn around(columns: &Range<usize>) -> Range<usize> {
    columns.start / BLOCK..columns.end.div_ceil(BLOCK)
}

/// Columns as whole blocks, and the parts of a block at their ends, each with its block.
/// Everything can be empty.
fn divided(columns: Range<usize>) -> (Range<usize>, [(usize, Range<usize>); 2]) {
    let (start, end) = (columns.start % BLOCK, columns.end % BLOCK);
    let (first, last) = (columns.start / BLOCK, columns.end / BLOCK);
    if first == last {
        return (0..0, [(first, start..end), (0, 0..0)]);
    }
    let before = if start > 0 { start..BLOCK } else { 0..0 };
    let whole = first + usize::from(start > 0)..last;
    (whole, [(first, before), (last, 0..end)])
}

impl Raster {
    /// The width grows to whole blocks.
    pub fn new(width: usize, height: usize) -> Self {
        Self::default().renewed(width, height)
    }

    /// Another picture in the same memory.
    pub fn renewed(mut self, width: usize, height: usize) -> Self {
        self.blocks = width.div_ceil(BLOCK);
        self.colors.clear();
        self.colors.resize(self.blocks * height, 0);
        // What is in them means nothing now, so nothing has to be written.
        if self.pixels.len() < self.colors.len() {
            self.pixels = vec![[0; BLOCK]; self.colors.len()];
        }
        self
    }

    /// Copy the blocks of a row that have a part of these columns.
    pub fn copy(&self, y: usize, columns: Range<usize>, to: &mut [[u32; BLOCK]]) {
        let (row, blocks) = (self.blocks(y), around(&columns));
        let colors = self.colors[row.clone()][blocks.clone()].iter();
        for ((color, pixels), to) in colors.zip(&self.pixels[row][blocks]).zip(to) {
            match *color {
                MIXED => *to = *pixels,
                color => *to = [color; BLOCK],
            }
        }
    }

    /// Be different from every other picture.
    pub fn forget(&mut self) {
        self.colors.fill(UNKNOWN);
    }

    fn blocks(&self, y: usize) -> Range<usize> {
        y * self.blocks..(y + 1) * self.blocks
    }

    /// A row that is about to change.
    pub fn row(&mut self, y: usize) -> Row<'_> {
        let blocks = self.blocks(y);
        Row {
            colors: &mut self.colors[blocks.clone()],
            pixels: &mut self.pixels[blocks],
        }
    }

    /// All rows from the upper to the lower one, about to change.
    pub fn rows(&mut self) -> impl Iterator<Item = Row<'_>> {
        let blocks = self.blocks.max(1);
        let colors = self.colors.chunks_exact_mut(blocks);
        let rows = colors.zip(self.pixels.chunks_exact_mut(blocks));
        rows.map(|(colors, pixels)| Row { colors, pixels })
    }

    /// The pieces of a part of a row from the left to the right, each with its columns.
    pub fn pieces(
        &self,
        y: usize,
        columns: Range<usize>,
    ) -> impl Iterator<Item = (Range<usize>, Piece<'_>)> {
        let blocks = self.blocks(y);
        let colors = &self.colors[blocks.clone()];
        let pixels = self.pixels[blocks].as_flattened();
        let mut start = columns.start;
        std::iter::from_fn(move || {
            if start >= columns.end {
                return None;
            }
            let blocks = around(&(start..columns.end));
            let (color, others) = colors[blocks].split_first()?;
            let alike = others.iter().position(|other| other != color);
            let alike = alike.unwrap_or(others.len());
            let end = columns.end.min((start / BLOCK + 1 + alike) * BLOCK);
            let place = std::mem::replace(&mut start, end)..end;
            let piece = match *color {
                MIXED => Piece::Mixed(&pixels[place.clone()]),
                color => Piece::Flat(color),
            };
            Some((place, piece))
        })
    }
}

// The two loops of `Row::follow` are functions of their own, because inside of it the
// compiler has no registers left for them.

/// Put the same pair everywhere.
#[inline(never)]
fn put_all<P>(places: &mut [P; PAIRS], pair: [u32; 2], put: &mut impl FnMut(&mut P, [u32; 2])) {
    places.iter_mut().for_each(|place| put(place, pair));
}

/// Give a block new pixels, and put the pairs that were not the same. Returns whether there
/// were any.
#[inline(never)]
fn put_others<P>(
    pixels: &mut [u32; BLOCK],
    new: &[u32; BLOCK],
    places: &mut [P; PAIRS],
    put: &mut impl FnMut(&mut P, [u32; 2]),
) -> bool {
    let mut is_new = false;
    let pairs = pixels.as_chunks_mut().0.iter_mut().zip(new.as_chunks().0);
    for ((pair, new), place) in pairs.zip(places) {
        if pair != new {
            *pair = *new;
            put(place, *new);
            is_new = true;
        }
    }
    is_new
}

/// A row of a raster.
pub struct Row<'a> {
    colors: &'a mut [u32],
    pixels: &'a mut [[u32; BLOCK]],
}

impl<'a> Row<'a> {
    /// The color of all these columns, if they are in blocks that have no other one.
    pub fn color(&self, columns: Range<usize>) -> Option<u32> {
        common(&self.colors[around(&columns)])
    }

    /// The same row for one more change.
    pub fn again(&mut self) -> Row<'_> {
        Row {
            colors: self.colors,
            pixels: self.pixels,
        }
    }

    /// The pixels in these columns, to change them one by one.
    pub fn open(self, columns: Range<usize>) -> &'a mut [u32] {
        let Self { colors, pixels } = self;
        for block in around(&columns) {
            open(&mut colors[block], &mut pixels[block]);
        }
        &mut pixels.as_flattened_mut()[columns]
    }

    /// The same, to write every one of them. What they had before is lost.
    pub fn renew(self, columns: Range<usize>) -> &'a mut [u32] {
        let Self { colors, pixels } = self;
        let (whole, parts) = divided(columns.clone());
        colors[whole].fill(MIXED);
        for (block, columns) in parts {
            if !columns.is_empty() {
                open(&mut colors[block], &mut pixels[block]);
            }
        }
        &mut pixels.as_flattened_mut()[columns]
    }

    /// Give all of these columns one color.
    pub fn fill(&mut self, columns: Range<usize>, color: u32) {
        let (whole, parts) = divided(columns);
        self.colors[whole].fill(color);
        for (block, columns) in parts {
            if columns.is_empty() || self.colors[block] == color {
                continue;
            }
            let pixels = open(&mut self.colors[block], &mut self.pixels[block]);
            pixels[columns].fill(color);
            // With this part, all of it may have a single color again.
            let is_flat = pixels[0] == color && pixels[BLOCK - 1] == color;
            if is_flat && pixels.iter().all(|pixel| *pixel == color) {
                self.colors[block] = color;
            }
        }
    }

    /// Become like the row `y` of `other`, which is as wide, in all blocks that have a part
    /// of these columns. `places` has one for each pair of pixels in the row. `put` gets
    /// every pair that was not the same, with its place. `done` gets the columns of whole
    /// blocks that hold all of them, in one piece or in a few that are far apart.
    pub fn follow<P>(
        &mut self,
        other: &Raster,
        y: usize,
        columns: Range<usize>,
        places: &mut [P],
        mut put: impl FnMut(&mut P, [u32; 2]),
        done: impl FnMut(Range<usize>),
    ) {
        let places = &mut places.as_chunks_mut::<PAIRS>().0[around(&columns)];
        self.compare(
            other,
            y,
            columns,
            places,
            |places, old, new, pixels, others| {
                if old != MIXED && new != MIXED {
                    put_all(places, [new; 2], &mut put);
                    return true;
                }
                if old != MIXED {
                    *pixels = [old; BLOCK];
                }
                let flat = [new; BLOCK];
                let new = if new == MIXED { others } else { &flat };
                put_others(pixels, new, places, &mut put)
            },
            done,
        );
    }

    /// Driver writes span whole blocks. A single difference is enough to send one,
    /// even when most of a letter in it has changed. Update the copy in one piece.
    pub fn follow_blocks(
        &mut self,
        other: &Raster,
        y: usize,
        columns: Range<usize>,
        done: impl FnMut(Range<usize>),
    ) {
        self.compare(
            other,
            y,
            columns,
            std::iter::repeat(()),
            |(), old, new, pixels, others| {
                if new != MIXED {
                    // The old pixels no longer matter once the color is known.
                    return old != MIXED || *pixels != [new; BLOCK];
                }
                let changed = if old == MIXED {
                    pixels != others
                } else {
                    *others != [old; BLOCK]
                };
                // Keep the new representation even when all pixels are identical.
                if changed || old != MIXED {
                    *pixels = *others;
                }
                changed
            },
            done,
        );
    }

    /// Both writers must agree on which blocks changed, including transitions
    /// between the two representations of a flat block.
    fn compare<T>(
        &mut self,
        other: &Raster,
        y: usize,
        columns: Range<usize>,
        places: impl IntoIterator<Item = T>,
        mut replace: impl FnMut(T, u32, u32, &mut [u32; BLOCK], &[u32; BLOCK]) -> bool,
        mut done: impl FnMut(Range<usize>),
    ) {
        let blocks = around(&columns);
        let others = other.blocks(y);
        let others = others.start + blocks.start..others.start + blocks.end;
        let colors = self.colors[blocks.clone()].iter_mut();
        let colors = colors.zip(&other.colors[others.clone()]);
        let pixels = self.pixels[blocks.clone()].iter_mut();
        let pixels = pixels.zip(&other.pixels[others]);
        let mut changed = 0..0;
        let mut done = |blocks: Range<usize>| {
            if !blocks.is_empty() {
                done(blocks.start * BLOCK..blocks.end * BLOCK);
            }
        };
        let all = blocks.zip(colors).zip(pixels).zip(places);
        for (((block, (old, new)), (pixels, others)), places) in all {
            if old == new && *new != MIXED {
                continue;
            }
            let old = std::mem::replace(old, *new);
            if !replace(places, old, *new, pixels, others) {
                continue;
            }
            if changed.is_empty() || block >= changed.end + APART {
                done(std::mem::replace(&mut changed, block..block));
            }
            changed.end = block + 1;
        }
        done(changed);
    }

    /// Give each of these columns the color that `new` makes of the one that it has.
    pub fn change(&mut self, columns: Range<usize>, new: impl Fn(u32) -> u32) {
        // Neighbors are often alike.
        let mut last = (0, new(0));
        let mut change = |color: &mut u32| {
            if *color != last.0 {
                last = (*color, new(*color));
            }
            *color = last.1;
        };
        let (whole, parts) = divided(columns);
        let colors = &mut self.colors[whole.clone()];
        if let Some(mut color) = common(colors) {
            change(&mut color);
            colors.fill(color);
        } else {
            for (color, pixels) in colors.iter_mut().zip(&mut self.pixels[whole]) {
                if *color == MIXED {
                    pixels.iter_mut().for_each(&mut change);
                } else {
                    change(color);
                }
            }
        }
        for (block, columns) in parts {
            if !columns.is_empty() {
                let pixels = open(&mut self.colors[block], &mut self.pixels[block]);
                pixels[columns].iter_mut().for_each(&mut change);
            }
        }
    }
}

/// The color of all these blocks, if they have only one.
fn common(colors: &[u32]) -> Option<u32> {
    let first = *colors.first()?;
    // To decide after a few of them is faster than after each one.
    let is_same = |few: &[u32]| few.iter().fold(0, |all, color| all | (color ^ first)) == 0;
    let (groups, rest) = colors.as_chunks::<8>();
    let is_flat = first != MIXED && groups.iter().all(|few| is_same(few)) && is_same(rest);
    is_flat.then_some(first)
}

/// Make the pixels of a block count.
fn open<'a>(color: &mut u32, pixels: &'a mut [u32; BLOCK]) -> &'a mut [u32; BLOCK] {
    if *color != MIXED {
        *pixels = [*color; BLOCK];
        *color = MIXED;
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Random numbers that are the same in every run.
    struct Dice(u32);

    impl Dice {
        fn below(&mut self, end: usize) -> usize {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 16) as usize % end
        }

        /// Some columns of a row, often whole blocks.
        fn columns(&mut self, width: usize) -> Range<usize> {
            let mut end = || match self.below(3) {
                0 => self.below(width / BLOCK) * BLOCK,
                _ => self.below(width + 1),
            };
            let ends = [end(), end()];
            ends[0].min(ends[1])..ends[0].max(ends[1])
        }
    }

    fn pixels(raster: &Raster, y: usize, columns: Range<usize>) -> Vec<u32> {
        let pieces = raster.pieces(y, columns);
        let pixels = pieces.flat_map(|(columns, piece)| match piece {
            Piece::Flat(color) => vec![color; columns.len()],
            Piece::Mixed(pixels) => pixels.to_vec(),
        });
        pixels.collect()
    }

    const SIZE: (usize, usize) = (260, 3);

    /// Do something with a raster and the same with a plain picture.
    fn step(dice: &mut Dice, raster: &mut Raster, plain: &mut [Vec<u32>]) {
        let (y, columns) = (dice.below(SIZE.1), dice.columns(SIZE.0));
        let color = [0, 0xff00_0001, 0x8000_0002][dice.below(3)];
        let (mut row, plain) = (raster.row(y), &mut plain[y][columns.clone()]);
        if let Some(color) = row.color(columns.clone()) {
            assert!(plain.iter().all(|pixel| *pixel == color));
        }
        let new = |old: u32| old.rotate_left(1) ^ 0xff00_0000;
        match dice.below(4) {
            0 if !columns.is_empty() => {
                row.fill(columns, color);
                plain.fill(color);
            }
            3 => {
                for (i, pixel) in plain.iter_mut().enumerate() {
                    *pixel = color.wrapping_add((i as u32 / 5) << 24);
                }
                row.renew(columns).copy_from_slice(plain);
            }
            1 => {
                row.change(columns, new);
                plain.iter_mut().for_each(|pixel| *pixel = new(*pixel));
            }
            _ => {
                let opened = row.open(columns);
                assert!(opened == plain);
                for i in (0..plain.len()).step_by(7) {
                    (opened[i], plain[i]) = (color, color);
                }
            }
        }
    }

    #[test]
    fn it_has_the_same_pixels_as_a_plain_picture() {
        let mut dice = Dice(1);
        let mut raster = Raster::new(SIZE.0, SIZE.1);
        let mut plain = vec![vec![0; SIZE.0]; SIZE.1];
        for _ in 0..5000 {
            step(&mut dice, &mut raster, &mut plain);
            for (y, row) in plain.iter().enumerate() {
                let columns = dice.columns(SIZE.0);
                assert_eq!(pixels(&raster, y, columns.clone()), row[columns]);
                let blocks = dice.below(SIZE.0 / BLOCK)..SIZE.0 / BLOCK;
                let columns = blocks.start * BLOCK..blocks.end * BLOCK;
                let mut copied = vec![[7; BLOCK]; blocks.len()];
                raster.copy(y, columns.clone(), &mut copied);
                assert_eq!(copied.as_flattened(), &row[columns]);
            }
        }
    }

    #[test]
    fn exactly_the_pairs_that_differ_are_reported() {
        let mut dice = Dice(2);
        let mut blocks = Raster::new(SIZE.0, SIZE.1);
        let [mut raster, mut copy] = [(); 2].map(|()| Raster::new(SIZE.0, SIZE.1));
        let mut plain = vec![vec![0; SIZE.0]; SIZE.1];
        let mut places: Vec<_> = (0..SIZE.0.next_multiple_of(BLOCK) / 2).collect();
        for _ in 0..2000 {
            for _ in 0..dice.below(4) {
                step(&mut dice, &mut raster, &mut plain);
            }
            for y in 0..SIZE.1 {
                let [new, old] = [&raster, &copy].map(|r| pixels(r, y, 0..SIZE.0));
                let pairs = new.as_chunks::<2>().0.iter().zip(old.as_chunks().0);
                let pairs = pairs.enumerate().filter(|(_, (new, old))| new != old);
                let expected: Vec<_> = pairs.map(|(i, (new, _))| (i, *new)).collect();
                let mut reported = Vec::new();
                let put = |i: &mut usize, new| reported.push((*i, new));
                let mut row = copy.row(y);
                let mut parts = Vec::new();
                let done = |part| parts.push(part);
                row.follow(&raster, y, 0..SIZE.0, &mut places, put, done);
                assert_eq!(reported, expected);
                let mut expected: Vec<Range<usize>> = Vec::new();
                for block in reported.iter().map(|(pair, _)| pair / PAIRS * BLOCK) {
                    let near = |part: &&mut Range<usize>| block < part.end + APART * BLOCK;
                    match expected.last_mut().filter(near) {
                        Some(part) => part.end = block + BLOCK,
                        None => expected.push(block..block + BLOCK),
                    }
                }
                assert_eq!(parts, expected);
                let mut calls = Vec::new();
                blocks
                    .row(y)
                    .follow_blocks(&raster, y, 0..SIZE.0, |part| calls.push(part));
                assert_eq!(calls, expected);
                assert_eq!(pixels(&blocks, y, 0..SIZE.0), new);
                assert_eq!(pixels(&copy, y, 0..SIZE.0), new);
            }
        }
    }

    #[test]
    fn a_different_representation_alone_needs_no_call() {
        let mut next = Raster::new(3 * BLOCK, 1);
        let mut saved = Raster::new(3 * BLOCK, 1);
        // Dirty the unused backing pixels before storing a single color.
        saved.row(0).open(0..3 * BLOCK).fill(0xff00_0000);
        saved.row(0).fill(0..3 * BLOCK, 0);
        let middle = BLOCK + 1..BLOCK + 2;
        next.row(0).open(middle.clone()).fill(0);
        saved
            .row(0)
            .follow_blocks(&next, 0, middle.clone(), |_| panic!());
        assert_eq!(pixels(&saved, 0, 0..3 * BLOCK), vec![0; 3 * BLOCK]);
        next.row(0).fill(BLOCK..2 * BLOCK, 0);
        saved
            .row(0)
            .follow_blocks(&next, 0, middle.clone(), |_| panic!());
        saved.forget();
        let mut calls = Vec::new();
        saved
            .row(0)
            .follow_blocks(&next, 0, middle, |part| calls.push(part));
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0], BLOCK..2 * BLOCK);
    }

    #[test]
    fn what_nobody_knows_is_reported() {
        let mut dice = Dice(3);
        let [mut raster, mut copy] = [(); 2].map(|()| Raster::new(SIZE.0, SIZE.1));
        let mut plain = vec![vec![0; SIZE.0]; SIZE.1];
        (0..9).for_each(|_| step(&mut dice, &mut raster, &mut plain));
        copy.forget();
        for (y, expected) in plain.iter().enumerate() {
            let mut places = vec![false; SIZE.0.next_multiple_of(BLOCK) / 2];
            let put = |place: &mut bool, _| *place = true;
            copy.row(y)
                .follow(&raster, y, 0..SIZE.0, &mut places, put, drop);
            assert!(places.iter().all(|place| *place));
            assert_eq!(&pixels(&copy, y, 0..SIZE.0), expected);
        }
    }

    #[test]
    fn a_block_that_gets_one_color_in_parts_is_flat_again() {
        let mut raster = Raster::new(4 * BLOCK, 1);
        let mut row = raster.row(0);
        row.fill(3..2 * BLOCK + 5, 7 << 24);
        row.fill(3..BLOCK, 0);
        row.fill(BLOCK..BLOCK + 9, 9 << 24);
        row.fill(BLOCK + 9..2 * BLOCK + 5, 0);
        row.fill(BLOCK..BLOCK + 9, 0);
        assert_eq!(row.color(0..4 * BLOCK), Some(0));
        assert_eq!(raster.pieces(0, 0..4 * BLOCK).count(), 1);
    }
}
