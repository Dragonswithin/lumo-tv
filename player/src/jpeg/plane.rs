// SPDX-License-Identifier: GPL-2.0-or-later
//! The points of one part of a photo, and how all parts become a picture.
//!
//! A block is a sum of waves. Only as many of them as the block gets points across and down are
//! needed, so `Plane::new` chooses the fewest that are not less than the screen has. What is left to
//! the exact size, less than a half in most cases, is a mix of neighbors. Every part finds its own
//! way there. The color of most files has half as many points and so keeps more of its waves.
//!
//! All numbers are whole. A wave has 13 bits after the point and a sum on its way 3.
use std::f32::consts::{FRAC_1_SQRT_2, PI};

const WAVE: u32 = 13;
const HALF_WAY: u32 = 3;
/// How exactly a place between two points is known.
const STEPS: u64 = 256;

/// For each point of a block how much it has of each wave.
type Waves = [[i32; 8]; 8];

/// The waves of a block with so many points in one direction.
fn waves(points: usize) -> Waves {
    let mut waves = [[0; 8]; 8];
    for (point, waves) in waves.iter_mut().enumerate().take(points) {
        for (number, wave) in waves.iter_mut().enumerate().take(points) {
            let turn = (2 * point + 1) as f32 * number as f32 * PI / (2 * points) as f32;
            let height = if number == 0 {
                0.5 * FRAC_1_SQRT_2
            } else {
                0.5
            };
            *wave = (height * turn.cos() * (1 << WAVE) as f32).round() as i32;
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

pub(super) struct Plane {
    ways: [Way; 2],
    waves: [Waves; 2],
    /// Blocks across and down.
    blocks: [usize; 2],
    points: Vec<u8>,
}

impl Plane {
    /// `points` are those of the part in the file, across and down, in parts of one that `most` counts.
    pub fn new(
        points: [usize; 2],
        most: [usize; 2],
        target: [usize; 2],
        blocks: [usize; 2],
    ) -> Self {
        let ways = [0, 1].map(|way| Way::new(points[way], most[way], target[way]));
        Self {
            ways,
            waves: ways.map(|way| waves(way.scale)),
            blocks,
            points: Vec::new(),
        }
    }

    fn row(&self) -> usize {
        self.blocks[0] * self.ways[0].scale
    }

    /// Only after the file has shown that it is not too large.
    pub fn make_room(&mut self) {
        self.points = vec![0; self.row() * self.blocks[1] * self.ways[1].scale];
    }

    /// Turn the numbers of a block into its points.
    pub fn draw(&mut self, [x, y]: [usize; 2], block: &[i32; 64]) {
        let [wide, high] = self.ways.map(|way| way.scale);
        let row = self.row();
        let first = y * high * row + x * wide;
        let rows = self.points[first..].chunks_mut(row).take(high);
        let limit = |number: i32| number.clamp(-32768, 32767);
        if block[1..].iter().all(|number| *number == 0) {
            // The sky has many of these. All its points are the same.
            let color = ((limit(block[0]) + 4) >> 3) + 128;
            rows.for_each(|row| row[..wide].fill(color.clamp(0, 255) as u8));
            return;
        }
        let mut across = [[0; 8]; 8];
        for (sums, numbers) in across.iter_mut().zip(block.as_chunks::<8>().0).take(high) {
            if numbers.iter().all(|number| *number == 0) {
                continue;
            }
            for (sum, waves) in sums.iter_mut().zip(&self.waves[0]).take(wide) {
                let parts = numbers.iter().zip(waves);
                let all: i32 = parts.map(|(number, wave)| limit(*number) * wave).sum();
                // A damaged file can have more than fits into the next sum.
                *sum = (all >> (WAVE - HALF_WAY)).clamp(-50_000, 50_000);
            }
        }
        for (row, waves) in rows.zip(&self.waves[1]) {
            let mut sums = [1 << (WAVE + HALF_WAY - 1); 8];
            for (across, wave) in across.iter().zip(waves).take(high) {
                for (sum, across) in sums.iter_mut().zip(across) {
                    *sum += across * wave;
                }
            }
            for (point, sum) in row[..wide].iter_mut().zip(sums) {
                *point = ((sum >> (WAVE + HALF_WAY)) + 128).clamp(0, 255) as u8;
            }
        }
    }

    /// One row of the picture. `places` are those of its points.
    fn fill(&self, y: usize, places: &[(usize, u32)], line: &mut [u8]) {
        let row = self.row();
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
pub(super) fn together(planes: &[&Plane], [wide, high]: [usize; 2], is_plain: bool) -> Vec<u8> {
    let places = |plane: &&Plane| (0..wide).map(|x| plane.ways[0].place(x)).collect();
    let places: Vec<Vec<_>> = planes.iter().map(places).collect();
    let mut lines = vec![vec![0; wide]; planes.len()];
    let mut picture = Vec::with_capacity(3 * wide * high);
    for y in 0..high {
        for ((plane, places), line) in planes.iter().zip(&places).zip(&mut lines) {
            plane.fill(y, places, line);
        }
        match &lines[..] {
            [first, second, third] => {
                let points = first.iter().zip(second).zip(third);
                let points = points.map(|((a, b), c)| [*a, *b, *c]);
                picture
                    .extend(points.flat_map(|point| if is_plain { point } else { colors(point) }));
            }
            lines => picture.extend(lines[0].iter().flat_map(|gray| [*gray; 3])),
        }
    }
    picture
}
