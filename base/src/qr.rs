// SPDX-License-Identifier: GPL-2.0-or-later
//! Turns the 60 bytes of a pairing code into the squares of a QR code.
//!
//! This is ISO/IEC 18004 as far as one kind of code needs it, and nothing else: version 4
//! with 33 squares at each side, error level M, the mask with the number 0, and all bytes in
//! one part of the byte mode. The contract with the app fixes all of that, so there is
//! nothing to choose and nothing that can fail. `tv::setup` has the bytes and `view::setup`
//! draws the squares.
//!
//! A code is secret as long as it is good. `Symbol` has no `Debug`, and everything here
//! overwrites its memory at the end.
use lumo_line::erase::erase;

/// How many squares a side has, without the bright rim.
pub const SIZE: usize = 33;
/// How many bytes it holds. Two more would fit.
pub const BYTES: usize = 60;

/// Version 4 at level M has two blocks, each with so many bytes and as many to repair them.
const BLOCKS: usize = 2;
const DATA: usize = 32;
const REPAIR: usize = 18;
/// Level M is `00` and the mask `000`. With its ten bits of protection and the fixed pattern
/// over them, this is what stands beside the corners.
const FORMAT: u16 = 0b101_0100_0001_0010;
/// The corner of a large mark, and the middle of the small one.
const LARGE: usize = 7;
const SMALL: usize = 26;

/// The squares, row by row.
pub struct Symbol([u8; SIZE * SIZE]);

/// A square that belongs to the frame, not to the content.
const FRAME: u8 = 2;
const DARK: u8 = 1;

impl Symbol {
    pub fn new(content: &[u8; BYTES]) -> Self {
        let mut symbol = Self([0; SIZE * SIZE]);
        symbol.draw_frame();
        let mut words = words(content);
        symbol.fill(&words);
        erase(&mut words);
        symbol
    }

    pub fn is_dark(&self, column: usize, row: usize) -> bool {
        self.0[row * SIZE + column] & DARK != 0
    }

    fn put(&mut self, column: usize, row: usize, dark: bool) {
        self.0[row * SIZE + column] = FRAME | u8::from(dark);
    }

    /// Everything by which a camera finds the code and reads its kind.
    fn draw_frame(&mut self) {
        for i in 0..SIZE {
            self.put(6, i, i % 2 == 0);
            self.put(i, 6, i % 2 == 0);
        }
        // The three large marks, each with a bright line around it.
        let far = SIZE - LARGE;
        for (left, top) in [(0, 0), (far, 0), (0, far)] {
            for row in top.saturating_sub(1)..=(top + LARGE).min(SIZE - 1) {
                for column in left.saturating_sub(1)..=(left + LARGE).min(SIZE - 1) {
                    let away = column.abs_diff(left + 3).max(row.abs_diff(top + 3));
                    self.put(column, row, away != 2 && away != 4);
                }
            }
        }
        for row in SMALL - 2..=SMALL + 2 {
            for column in SMALL - 2..=SMALL + 2 {
                let away = column.abs_diff(SMALL).max(row.abs_diff(SMALL));
                self.put(column, row, away != 1);
            }
        }
        // The format stands there twice, the lowest bit first.
        for i in 0..15 {
            let dark = FORMAT >> i & 1 != 0;
            let (column, row) = match i {
                0..6 => (8, i),
                6 | 7 => (8, i + 1),
                8 => (7, 8),
                _ => (14 - i, 8),
            };
            self.put(column, row, dark);
            match i {
                0..8 => self.put(SIZE - 1 - i, 8, dark),
                _ => self.put(8, SIZE - 15 + i, dark),
            }
        }
        self.put(8, SIZE - 8, true);
    }

    /// Put the bits into the free squares, in pairs of columns from the right, up and down in
    /// turn. The mask turns every second square around.
    fn fill(&mut self, words: &[u8; BLOCKS * (DATA + REPAIR)]) {
        let mut bits = words
            .iter()
            .flat_map(|word| (0..8).rev().map(move |bit| word >> bit & 1));
        let pairs = (0..SIZE).rev().filter(|column| *column != 6);
        let pairs: Vec<usize> = pairs.step_by(2).collect();
        for (number, right) in pairs.into_iter().enumerate() {
            // The column with the fixed pattern is not in a pair.
            let left = if right == 7 { 5 } else { right - 1 };
            for step in 0..SIZE {
                let row = if number % 2 == 0 {
                    SIZE - 1 - step
                } else {
                    step
                };
                for column in [right, left] {
                    let square = &mut self.0[row * SIZE + column];
                    if *square & FRAME == 0 {
                        // The last seven squares have no bit.
                        let bit = bits.next().unwrap_or(0);
                        *square = bit ^ u8::from((row + column) % 2 == 0);
                    }
                }
            }
        }
    }
}

impl Drop for Symbol {
    fn drop(&mut self) {
        erase(&mut self.0);
    }
}

/// The bytes with their kind and their number in front, then those that repair them. Both
/// blocks take turns.
fn words(content: &[u8; BYTES]) -> [u8; BLOCKS * (DATA + REPAIR)] {
    // Four bits for the byte mode and eight for the number, so all bytes are half a byte off.
    let mut data = [0; BLOCKS * DATA];
    data[0] = 0x40 | (BYTES >> 4) as u8;
    data[1] = (BYTES << 4) as u8;
    for (i, byte) in content.iter().enumerate() {
        data[i + 1] |= byte >> 4;
        data[i + 2] = byte << 4;
    }
    // The last half byte is the end, and these two are for the room that is left.
    data[BYTES + 2..].copy_from_slice(&[0xec, 0x11]);
    let mut words = [0; BLOCKS * (DATA + REPAIR)];
    for block in 0..BLOCKS {
        let own = &data[block * DATA..][..DATA];
        let mut repair = [0; REPAIR];
        protect(own, &mut repair);
        for (i, word) in own.iter().enumerate() {
            words[i * BLOCKS + block] = *word;
        }
        for (i, word) in repair.iter().enumerate() {
            words[(DATA + i) * BLOCKS + block] = *word;
        }
        erase(&mut repair);
    }
    erase(&mut data);
    words
}

/// Multiply in the field with 256 numbers that the standard uses, whose polynomial is 0x11d.
fn times(a: u8, b: u8) -> u8 {
    (0..8).rev().fold(0, |sum: u8, bit| {
        let double = (sum << 1) ^ ((sum >> 7) * 0x1d);
        double ^ ((b >> bit & 1) * a)
    })
}

/// The factors of the polynomial with the zeros 1, 2, 4 and so on, without the first one,
/// which is 1.
fn generator<const N: usize>() -> [u8; N] {
    let mut factors = [0; N];
    factors[N - 1] = 1;
    let mut zero = 1;
    for _ in 0..N {
        for i in 0..N {
            let next = factors.get(i + 1).copied().unwrap_or(0);
            factors[i] = times(factors[i], zero) ^ next;
        }
        zero = times(zero, 2);
    }
    factors
}

/// What is left after a division by `generator`, by which a reader can repair the data.
fn protect<const N: usize>(data: &[u8], rest: &mut [u8; N]) {
    let factors = generator::<N>();
    for word in data {
        let lead = word ^ rest[0];
        rest.rotate_left(1);
        rest[N - 1] = 0;
        for (rest, factor) in rest.iter_mut().zip(factors) {
            *rest ^= times(factor, lead);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Read a code as a camera program does, from its squares alone. It uses nothing of the
    /// code above but the size.
    pub(crate) fn read(is_dark: impl Fn(usize, usize) -> bool) -> Vec<u8> {
        let is_frame = |column: usize, row: usize| {
            let corner = |c: usize, r: usize| c < 9 && r < 9;
            corner(column, row)
                || (column >= 25 && row < 9)
                || (column < 9 && row >= 25)
                || column == 6
                || row == 6
                || (24..=28).contains(&column) && (24..=28).contains(&row)
        };
        let mut bits = Vec::new();
        let (mut right, mut up) = (32isize, true);
        while right > 0 {
            if right == 6 {
                right -= 1;
            }
            for step in 0..33 {
                let row = if up { 32 - step } else { step };
                for column in [right as usize, right as usize - 1] {
                    if !is_frame(column, row) {
                        bits.push(is_dark(column, row) != ((row + column) % 2 == 0));
                    }
                }
            }
            up = !up;
            right -= 2;
        }
        assert_eq!(bits.len(), 807, "100 bytes and 7 squares that are left");
        let byte = |bits: &[bool]| bits.iter().fold(0, |sum, bit| sum << 1 | u8::from(*bit));
        let words: Vec<u8> = bits.as_chunks::<8>().0.iter().map(|b| byte(b)).collect();
        // Without an error, each block is zero at all zeros of the generator.
        let mut data: Vec<u8> = Vec::new();
        for block in 0..2 {
            let own: Vec<u8> = words.iter().skip(block).step_by(2).copied().collect();
            let mut zero = 1;
            for _ in 0..18 {
                assert_eq!(own.iter().fold(0, |sum, word| times(sum, zero) ^ word), 0);
                zero = times(zero, 2);
            }
            data.extend(&own[..32]);
        }
        assert_eq!(data[0] >> 4, 4);
        assert_eq!(data[62..], [0xec, 0x11]);
        let length = usize::from(data[0] << 4 | data[1] >> 4);
        let content = data[1..].windows(2).map(|two| two[0] << 4 | two[1] >> 4);
        content.take(length).collect()
    }

    /// The example in annex I of the standard: 01234567 in version 1 at level M.
    #[test]
    fn the_repair_bytes_are_those_of_the_standard() {
        let data = [
            0x10, 0x20, 0x0c, 0x56, 0x61, 0x80, 0xec, 0x11, 0xec, 0x11, 0xec, 0x11, 0xec, 0x11,
            0xec, 0x11,
        ];
        let mut rest = [0; 10];
        protect(&data, &mut rest);
        let expected = [0xa5, 0x24, 0xd4, 0xc1, 0xed, 0x36, 0xc7, 0x87, 0x2c, 0x55];
        assert_eq!(rest, expected);
    }

    /// Annex A of the standard gives the factors as powers of 2.
    #[test]
    fn the_generator_for_18_bytes_is_that_of_the_standard() {
        let powers = [
            215, 234, 158, 94, 184, 97, 118, 170, 79, 187, 152, 148, 252, 179, 5, 98, 96, 153,
        ];
        let power = |n| (0..n).fold(1, |number, _| times(number, 2));
        assert_eq!(generator::<18>(), powers.map(power));
    }

    /// Annex C of the standard: the five bits, then what is left of them.
    #[test]
    fn the_format_is_level_m_with_the_first_mask() {
        assert_eq!(FORMAT ^ 0x5412, 0);
        let symbol = Symbol::new(&[0; BYTES]);
        let read = |places: [(usize, usize); 15]| {
            let bits = places.map(|(column, row)| symbol.is_dark(column, row));
            bits.iter().fold(0, |sum, bit| sum << 1 | u16::from(*bit))
        };
        let beside = |i: usize| (if i < 6 { i } else { i + 1 }, 8);
        let above = |i: usize| (8, if i > 8 { 14 - i } else { 15 - i });
        let first = std::array::from_fn(|i| if i < 8 { beside(i) } else { above(i) });
        let second = std::array::from_fn(|i| if i < 7 { (8, 32 - i) } else { (18 + i, 8) });
        assert_eq!((read(first), read(second)), (FORMAT, FORMAT));
        assert!(symbol.is_dark(8, 25), "this one is always dark");
    }

    #[test]
    fn a_reader_gets_the_same_bytes() {
        let counting = std::array::from_fn(|i| (i * 37 + 11) as u8);
        for content in [[0; BYTES], [0xff; BYTES], counting] {
            let symbol = Symbol::new(&content);
            let read = read(|column, row| symbol.is_dark(column, row));
            assert_eq!(read, content);
        }
    }

    #[test]
    fn the_three_large_marks_and_the_small_one_are_complete() {
        let symbol = Symbol::new(&[0x5a; BYTES]);
        let row = |left: usize, row: usize, width: usize| {
            let dark = (left..left + width).map(|column| symbol.is_dark(column, row));
            dark.fold(0, |sum, bit| sum << 1 | u8::from(bit))
        };
        for (left, top) in [(0, 0), (26, 0), (0, 26)] {
            let mark = [0x7f, 0x41, 0x5d, 0x5d, 0x5d, 0x41, 0x7f];
            assert_eq!([0, 1, 2, 3, 4, 5, 6].map(|r| row(left, top + r, 7)), mark);
        }
        let small = [0x1f, 0x11, 0x15, 0x11, 0x1f];
        assert_eq!([24, 25, 26, 27, 28].map(|r| row(24, r, 5)), small);
        // The bright line around the large marks, and the row of dots between them.
        assert!((0..8).all(|i| !symbol.is_dark(7, i) && !symbol.is_dark(i, 7)));
        assert!((8..25).all(|i| symbol.is_dark(i, 6) == (i % 2 == 0)));
    }
}
