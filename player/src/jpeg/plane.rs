// SPDX-License-Identifier: GPL-2.0-or-later
//! The points of one part of a photo, and how all parts become a picture.
//!
//! A block is a sum of waves. Only as many of them as the block gets points across and down are
//! needed, so `Plane::new` chooses the fewest that are not less than the screen has. What is left to
//! the exact size, less than a half in most cases, is a mix of neighbors. Every part finds its own
//! way there. The color of most files has half as many points and so keeps more of its waves.
//!
//! The points of a row do not depend on other rows. So `crew` shares both steps: `Rows` are blocks on
//! their way into a plane, and `together` divides the picture by itself.
//!
//! All numbers are whole. A wave has 13 bits after the point and a sum on its way 3.
use super::gamut::Change;
use super::{Block, crew};
use std::borrow::Cow;
use std::f32::consts::{FRAC_1_SQRT_2, PI};
use std::slice::ChunksMut;

const WAVE: u32 = 13;
const HALF_WAY: u32 = 3;
/// How exactly a place between two points is known.
const STEPS: u64 = 256;
/// Rows of the picture that a thread takes at once.
const SHARE: usize = 32;

/// For each point of a block how much it has of each wave.
type Waves = [[i32; 8]; 8];

/// The waves of a block with so many points in one direction.
fn waves(points: usize) -> Waves {
    let mut waves = [[0; 8]; 8];
    for (point, waves) in waves.iter_mut().enumerate().take(points) {
        // The other half is exactly the mirror of the first one, which `Turn::draw` needs.
        let mirror = points - 1 - point;
        for (number, wave) in waves.iter_mut().enumerate().take(points) {
            let turn =
                (2 * point.min(mirror) + 1) as f32 * number as f32 * PI / (2 * points) as f32;
            let height = if number == 0 {
                0.5 * FRAC_1_SQRT_2
            } else {
                0.5
            };
            *wave = (height * turn.cos() * (1 << WAVE) as f32).round() as i32;
            if number % 2 == 1 && point >= mirror {
                *wave = if point == mirror { 0 } else { -*wave };
            }
        }
    }
    waves
}

/// One direction of a plane.
#[derive(Clone, Copy)]
struct Way {
    /// How many points a block has here, 1 to 8.
    scale: usize,
    /// Those of the whole part in the file, in parts of one that `most` counts.
    points: usize,
    most: usize,
    /// Points of the picture.
    target: usize,
}

impl Way {
    fn new(points: usize, most: usize, target: usize) -> Self {
        let is_enough = |scale: &usize| points * scale >= target * 8 * most;
        Self {
            scale: (1..8).find(is_enough).unwrap_or(8),
            points,
            most,
            target,
        }
    }

    /// Without what only fills the last block.
    fn length(self) -> usize {
        (self.points * self.scale).div_ceil(8 * self.most)
    }

    fn is_exact(self) -> bool {
        self.points * self.scale == self.target * 8 * self.most
    }

    /// The point of the part before this one of the picture, and how much there is of the next one.
    fn place(self, at: usize) -> (usize, u32) {
        let whole = (self.points * self.scale) as u64 * STEPS;
        let place = (2 * at as u64 + 1) * whole / (16 * self.most * self.target) as u64;
        let last = (self.length() as u64 - 1) * STEPS;
        let place = place.saturating_sub(STEPS / 2).min(last);
        ((place / STEPS) as usize, (place % STEPS) as u32)
    }
}

/// How the blocks of a part become points.
pub(super) struct Turn {
    /// Points of a block, across and down.
    scale: [usize; 2],
    waves: [Waves; 2],
    /// Blocks beside each other.
    blocks: usize,
}

/// Some rows of blocks of one part, with everything that they need to become points.
pub(super) struct Rows<'a> {
    pub turn: &'a Turn,
    pub steps: &'a [u16; 64],
    pub blocks: Cow<'a, [Block]>,
    pub points: &'a mut [u8],
}

pub(super) struct Plane {
    ways: [Way; 2],
    turn: Turn,
    /// Rows of blocks.
    rows: usize,
    points: Vec<u8>,
}

impl Turn {
    /// Points from one line to the next.
    fn line(&self) -> usize {
        self.blocks * self.scale[0]
    }

    /// Turn the numbers of a block into its points, which begin at the first of `points`.
    ///
    /// The slow half of a wave is the mirror of the other one, with the same sign in the even waves and
    /// the opposite in the odd ones. So one sum of each kind is enough for two points.
    fn draw(&self, block: &Block, steps: &[u16; 64], points: &mut [u8]) {
        let [wide, high] = self.scale;
        let line = self.line();
        let number = |at: usize| {
            let number = i32::from(block[at]) * i32::from(steps[at]);
            number.clamp(-32768, 32767)
        };
        // Most blocks have only a few of the slow waves, and nothing else is worth a multiplication.
        let mut columns = [0; 8];
        let mut lines = 0;
        for (y, numbers) in block.as_chunks::<8>().0[..high].iter().enumerate() {
            let mut all = 0;
            for (column, number) in columns.iter_mut().zip(numbers).take(wide) {
                *column |= number;
                all |= number;
            }
            if all != 0 {
                lines = y + 1;
            }
        }
        let used = columns.iter().rposition(|column| *column != 0);
        let used = used.map_or(0, |last| last + 1);
        if used <= 1 && lines <= 1 {
            // The sky has many of these. All its points are the same.
            let color = ((number(0) + 4) >> 3) + 128;
            let rows = points.chunks_mut(line).take(high);
            rows.for_each(|row| row[..wide].fill(color.clamp(0, 255) as u8));
            return;
        }
        let mut across = [[0; 8]; 8];
        for (y, sums) in across.iter_mut().enumerate().take(lines) {
            let mut numbers = [0; 8];
            for (x, to) in numbers.iter_mut().enumerate().take(used) {
                *to = number(8 * y + x);
            }
            // A damaged file can have more than fits into the next sum.
            let limit = |sum: i32| (sum >> (WAVE - HALF_WAY)).clamp(-50_000, 50_000);
            for (x, waves) in self.waves[0].iter().enumerate().take(wide.div_ceil(2)) {
                let mut sums_of = [0; 2];
                for (at, (number, wave)) in numbers[..used].iter().zip(waves).enumerate() {
                    sums_of[at % 2] += number * wave;
                }
                let [even, odd] = sums_of;
                sums[wide - 1 - x] = limit(even - odd);
                sums[x] = limit(even + odd);
            }
        }
        for (y, waves) in self.waves[1].iter().enumerate().take(high.div_ceil(2)) {
            let mut even = [1 << (WAVE + HALF_WAY - 1); 8];
            let mut odd = [0; 8];
            for (at, (across, wave)) in across[..lines].iter().zip(waves).enumerate() {
                let sums = if at % 2 == 0 { &mut even } else { &mut odd };
                for (sum, across) in sums.iter_mut().zip(across).take(wide) {
                    *sum += across * wave;
                }
            }
            let point = |sum: i32| ((sum >> (WAVE + HALF_WAY)) + 128).clamp(0, 255) as u8;
            let below = &mut points[(high - 1 - y) * line..][..wide];
            for (to, (even, odd)) in below.iter_mut().zip(even.iter().zip(&odd)) {
                *to = point(even - odd);
            }
            let above = &mut points[y * line..][..wide];
            for (to, (even, odd)) in above.iter_mut().zip(even.iter().zip(&odd)) {
                *to = point(even + odd);
            }
        }
    }
}

impl Rows<'_> {
    pub fn draw(self) {
        let [wide, high] = self.turn.scale;
        let rows = self.points.chunks_mut(self.turn.line() * high);
        for (blocks, points) in self.blocks.chunks(self.turn.blocks).zip(rows) {
            for (x, block) in blocks.iter().enumerate() {
                self.turn.draw(block, self.steps, &mut points[x * wide..]);
            }
        }
    }
}

impl Plane {
    /// `points` are those of the part in the file, across and down, in parts of one that `most` counts.
    pub fn new(
        points: [usize; 2],
        most: [usize; 2],
        target: [usize; 2],
        [blocks, rows]: [usize; 2],
    ) -> Self {
        let ways = [0, 1].map(|way| Way::new(points[way], most[way], target[way]));
        Self {
            ways,
            turn: Turn {
                scale: ways.map(|way| way.scale),
                waves: ways.map(|way| waves(way.scale)),
                blocks,
            },
            rows,
            points: Vec::new(),
        }
    }

    /// Only after the file has shown that it is not too large.
    pub fn make_room(&mut self) {
        self.points = vec![0; self.turn.line() * self.rows * self.ways[1].scale];
    }

    /// The points, divided after each `count` rows of blocks, and how to make them.
    pub fn divide(&mut self, count: usize) -> (&Turn, ChunksMut<'_, u8>) {
        let size = self.turn.line() * count * self.ways[1].scale;
        (&self.turn, self.points.chunks_mut(size))
    }

    /// One row of the picture. `places` are those of its points.
    fn fill(&self, y: usize, places: &[(usize, u32)], line: &mut [u8]) {
        let row = self.turn.line();
        let (above, part) = self.ways[1].place(y);
        let below = (above + 1).min(self.ways[1].length() - 1);
        let [above, below] = [above, below].map(|y| &self.points[y * row..][..row]);
        if part == 0 && self.ways[0].is_exact() {
            line.copy_from_slice(&above[..line.len()]);
            return;
        }
        let last = self.ways[0].length() - 1;
        for (point, (x, right)) in line.iter_mut().zip(places) {
            let next = (x + 1).min(last);
            let mix =
                |row: &[u8]| u32::from(row[*x]) * (256 - right) + u32::from(row[next]) * right;
            *point = ((mix(above) * (256 - part) + mix(below) * part + (1 << 15)) >> 16) as u8;
        }
    }
}

/// Red, green and blue from brightness and the two differences of JFIF.
fn colors([light, blue, red]: [u8; 3]) -> [u8; 3] {
    let [light, blue, red] = [light, blue, red].map(i32::from);
    let (light, blue, red) = ((light << 16) + (1 << 15), blue - 128, red - 128);
    [
        light + 91_881 * red,
        light - 22_554 * blue - 46_802 * red,
        light + 116_130 * blue,
    ]
    .map(|color| (color >> 16).clamp(0, 255) as u8)
}

/// The picture from one gray part or from three. `is_plain` is whether those are red, green and blue.
/// `change` makes them the ones of the screen, if they are not.
pub(super) fn together(
    planes: &[&Plane],
    [wide, high]: [usize; 2],
    is_plain: bool,
    change: Option<&Change>,
) -> Vec<u8> {
    let places = |plane: &&Plane| (0..wide).map(|x| plane.ways[0].place(x)).collect();
    let places: Vec<Vec<_>> = planes.iter().map(places).collect();
    let paint = |(share, rows): (usize, &mut [u8])| {
        let mut lines = vec![vec![0; wide]; planes.len()];
        for (y, row) in (share * SHARE..).zip(rows.chunks_exact_mut(3 * wide)) {
            for ((plane, places), line) in planes.iter().zip(&places).zip(&mut lines) {
                plane.fill(y, places, line);
            }
            let row = row.as_chunks_mut::<3>().0;
            match &lines[..] {
                [first, second, third] => {
                    let points = first.iter().zip(second).zip(third);
                    for (to, ((a, b), c)) in row.iter_mut().zip(points) {
                        let point = [*a, *b, *c];
                        *to = if is_plain { point } else { colors(point) };
                    }
                }
                lines => {
                    let points = row.iter_mut().zip(&lines[0]);
                    points.for_each(|(to, gray)| *to = [*gray; 3]);
                }
            }
            if let Some(change) = change {
                row.iter_mut().for_each(|point| *point = change.of(*point));
            }
        }
    };
    let mut picture = vec![0; 3 * wide * high];
    let shares = picture.chunks_mut(3 * wide * SHARE).enumerate();
    crew::share(paint, |give| shares.for_each(give));
    picture
}
