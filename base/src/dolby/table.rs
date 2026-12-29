// SPDX-License-Identifier: GPL-2.0-or-later
//! The table that says what this panel gets for each color of a fitted Dolby Vision picture.
//! `dolby::set_up` hands it over.
//!
//! The processor looks a color up by three values: I, the brightness, and P and T, how red or green
//! and how yellow or blue it is. The table has 17 steps for each, and the processor takes a color
//! between them from its eight neighbors. It reads these at the same time, so they are spread over
//! eight banks: one for each way in which three steps can be even or odd.
//!
//! `words` works it out at each start, which takes about a millisecond on a computer.
use super::{BLACK, GAMMA, PEAK, curve};

const STEPS: usize = 17;
const BANKS: usize = 8;
/// The places of a bank, and how many even or odd steps count for one row of it.
const BANK: usize = 1024;
const ROW: usize = 9;
/// The words before the first color.
const HEAD: usize = 9;
/// Of the 16 bits for each part of a color, the processor uses the upper ones.
pub const BITS: u16 = 10;

/// The farthest P and T of all colors of BT.2020 with the light of the panel. A step is finest
/// if no step is lost on others.
const FARTHEST: [f64; 2] = [0.39, 0.33];
/// The number 1 of the head.
const ONE: f64 = 32768.0;

type Matrix = [[f64; 3]; 3];
/// Red, green and blue of ITU-R BT.2020 as CIE XYZ.
const BT_2020: Matrix = [
    [0.636_958, 0.144_617, 0.168_881],
    [0.262_700, 0.677_998, 0.059_302],
    [0.0, 0.028_073, 1.060_985],
];
/// CIE XYZ as the light on the three kinds of cones in an eye that is used to daylight (Hunt,
/// Pointer and Estevez, for D65).
const CONES: Matrix = [
    [0.4002, 0.7076, -0.0808],
    [-0.2263, 1.1653, 0.0457],
    [0.0, 0.0, 0.9182],
];
/// The share that each kind of cone gets of the others, as `numbers` says it.
const CROSSTALK: f64 = 0.02;
/// The three values on the curve as I, P and T (Ebner and Fairchild, 1998).
const IPT: Matrix = [
    [0.4, 0.4, 0.2],
    [4.455, -4.851, 0.396],
    [0.8056, 0.3572, -1.1628],
];

fn apply(matrix: &Matrix, [x, y, z]: [f64; 3]) -> [f64; 3] {
    matrix.map(|[a, b, c]| a * x + b * y + c * z)
}

fn product(left: &Matrix, right: &Matrix) -> Matrix {
    let column = |i: usize| apply(left, right.map(|row| row[i]));
    let columns = [0, 1, 2].map(column);
    std::array::from_fn(|i| columns.map(|column| column[i]))
}

fn inverse(m: &Matrix) -> Matrix {
    // The product of two rows is a column of the inverse, apart from the size.
    let cross =
        |[a, b, c]: [f64; 3], [d, e, f]: [f64; 3]| [b * f - c * e, c * d - a * f, a * e - b * d];
    let columns = [cross(m[1], m[2]), cross(m[2], m[0]), cross(m[0], m[1])];
    let size: f64 = (0..3).map(|i| m[0][i] * columns[0][i]).sum();
    std::array::from_fn(|i| columns.map(|column| column[i] / size))
}

/// Red, green and blue as the light on the cones, with the crosstalk.
fn to_cones() -> Matrix {
    let mix = std::array::from_fn(|i| {
        std::array::from_fn(|k| {
            if i == k {
                1.0 - 2.0 * CROSSTALK
            } else {
                CROSSTALK
            }
        })
    });
    product(&mix, &product(&CONES, &BT_2020))
}

/// The value from 0 to 1 with which the panel gives this light (ITU-R BT.1886).
fn value(light: f64) -> f64 {
    let root = |light: f64| light.max(0.0).powf(1.0 / GAMMA);
    ((root(light) - root(BLACK)) / (root(PEAK) - root(BLACK))).clamp(0.0, 1.0)
}

/// The four numbers for a color: red against the brightness, blue against it, the brightness
/// itself (ITU-R BT.601), and nothing. The processor turns them back into red, green and blue.
fn entry(rgb: [f64; 3]) -> [u16; 4] {
    let [red, green, blue] = rgb;
    let bright = 0.299 * red + 0.587 * green + 0.114 * blue;
    let highest = f64::from((1u16 << BITS) - 1);
    let middle = f64::from(1u16 << (BITS - 1));
    let number = |value: f64| (value.round().clamp(0.0, highest) as u16) << (16 - BITS);
    [
        number(middle + highest * (red - bright) / 1.402),
        number(middle + highest * (blue - bright) / 1.772),
        number(highest * bright),
        0,
    ]
}

/// The lowest and the highest I, P and T.
fn ranges() -> [[f64; 2]; 3] {
    let [p, t] = FARTHEST;
    [[curve::value(BLACK), curve::value(PEAK)], [-p, p], [-t, t]]
}

/// The place of a color in the table by its steps of I, P and T.
fn place(steps: [usize; 3]) -> usize {
    let [i, p, t] = steps;
    let bank = 4 * (t % 2) + 2 * (p % 2) + i % 2;
    bank * BANK + (t / 2 * ROW + p / 2) * ROW + i / 2
}

pub fn words() -> Vec<u32> {
    let ranges = ranges();
    let mut words = vec![0; HEAD + BANKS * BANK * 2];
    // The six ends are pairs of 16 bits that begin in the middle of a word.
    let ends = ranges.map(|ends| ends.map(|end| (end * ONE).round() as i16 as u16));
    for (i, end) in ends.as_flattened().iter().enumerate() {
        words[(11 + i) / 2] |= u32::from(*end) << ((11 + i) % 2 * 16);
    }
    let (to_values, to_colors) = (inverse(&IPT), inverse(&to_cones()));
    for step in 0..STEPS.pow(3) {
        let steps = [step % STEPS, step / STEPS % STEPS, step / STEPS / STEPS];
        let ipt = std::array::from_fn(|i| {
            let [low, high] = ranges[i];
            low + (high - low) * steps[i] as f64 / (STEPS - 1) as f64
        });
        let cones = apply(&to_values, ipt).map(curve::light);
        let [a, b, c, d] = entry(apply(&to_colors, cones).map(value));
        let word = HEAD + place(steps) * 2;
        words[word] = u32::from(a) | u32::from(b) << 16;
        words[word + 1] = u32::from(c) | u32::from(d) << 16;
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the processor makes of a light in red, green and blue of BT.2020: it turns it into
    /// I, P and T, takes the eight neighbors from the table and turns them back.
    fn shown(words: &[u32], light: [f64; 3]) -> [f64; 3] {
        let ipt = apply(&IPT, apply(&to_cones(), light).map(curve::value));
        let half = |i: usize| (words[i / 2] >> (i % 2 * 16)) as u16;
        let steps: [f64; 3] = std::array::from_fn(|i| {
            let [low, high] = [0, 1].map(|end| f64::from(half(11 + 2 * i + end) as i16) / ONE);
            ((ipt[i] - low) / (high - low) * 16.0).clamp(0.0, 16.0)
        });
        let mut sum = [0.0; 3];
        for corner in 0..8 {
            let mut share = 1.0;
            let at = std::array::from_fn(|i| {
                let (first, part) = (steps[i].floor(), steps[i].fract());
                let next = corner >> i & 1;
                share *= if next == 1 { part } else { 1.0 - part };
                (first as usize + next).min(16)
            });
            let entry = 2 * (HEAD + place(at) * 2);
            for (part, sum) in sum.iter_mut().enumerate() {
                *sum += share * f64::from(half(entry + part));
            }
        }
        let [red, blue, bright] = sum;
        let [red, blue] = [red, blue].map(|color| (color - 32768.0) / 65472.0);
        let bright = bright / 65472.0;
        let green = bright - (0.299 * 1.402 * red + 0.114 * 1.772 * blue) / 0.587;
        [bright + 1.402 * red, green, bright + 1.772 * blue]
    }

    #[test]
    fn a_color_comes_out_as_it_went_in() {
        let words = words();
        let shares = [0.0, 0.1, 0.35, 0.7, 1.0];
        let (mut count, mut sum) = (0.0, 0.0);
        for light in [2.0, 20.0, 100.0, PEAK] {
            for i in 1..125 {
                let color = [i % 5, i / 5 % 5, i / 25].map(|i| light * shares[i]);
                let shown = shown(&words, color);
                for (shown, light) in shown.into_iter().zip(color) {
                    sum += (shown - value(light)).abs();
                    count += 1.0;
                }
            }
        }
        // On average within one percent of the whole range, with the strongest colors too.
        assert!(sum / count < 0.01, "{}", sum / count);
    }

    #[test]
    fn a_gray_stays_gray_and_gets_brighter_from_black_to_white() {
        let words = words();
        let mut before = -1.0;
        for step in 0..=200 {
            let light = curve::light(curve::value(PEAK) * f64::from(step) / 200.0);
            let [red, green, blue] = shown(&words, [light; 3]);
            assert!((red - green).abs() < 0.002 && (blue - green).abs() < 0.002);
            assert!((green - value(light)).abs() < 0.006, "{light} {green}");
            assert!(green >= before);
            before = green;
        }
        assert!(before > 0.999);
        assert!(shown(&words, [0.0; 3])[1] < 0.001);
    }

    #[test]
    fn the_table_has_the_form_that_the_processor_reads() {
        let words = words();
        assert_eq!(words.len() * 4, 36 + 0x10000);
        // Nothing before the six ends, which are never the same: the processor divides by
        // their distance.
        assert_eq!(words[..5], [0; 5]);
        let ends = |i: usize| (words[(11 + i) / 2] >> ((11 + i) % 2 * 16)) as i16;
        let ends: [i16; 6] = std::array::from_fn(ends);
        assert_eq!(ends, [207, 20710, -12780, 12780, -10813, 10813]);
        // Each bank ends with places that no step uses, and the last number of a color is 0.
        for bank in 0..BANKS {
            let colors = &words[HEAD + bank * BANK * 2..][..BANK * 2];
            let used = ROW * ROW * ROW;
            assert!(colors[used * 2..].iter().all(|word| *word == 0));
            assert!(colors.chunks(2).all(|color| color[1] >> 16 == 0));
        }
        // Every step has a place of its own.
        let mut places: Vec<_> = (0..STEPS.pow(3))
            .map(|step| place([step % 17, step / 17 % 17, step / 289]))
            .collect();
        places.sort();
        places.dedup();
        assert_eq!(places.len(), STEPS.pow(3));
    }

    #[test]
    fn a_matrix_and_its_inverse_change_nothing() {
        for matrix in [BT_2020, CONES, IPT, to_cones()] {
            let same = product(&inverse(&matrix), &matrix);
            for (i, row) in same.iter().enumerate() {
                for (k, number) in row.iter().enumerate() {
                    let expected = if i == k { 1.0 } else { 0.0 };
                    assert!((number - expected).abs() < 1e-9);
                }
            }
        }
    }
}
