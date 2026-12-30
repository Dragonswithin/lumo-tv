// SPDX-License-Identifier: GPL-2.0-or-later
//! Small covers for the paired library view. Only pixels from the current
//! row's picture can cross the link. No source files, tags or picture IDs.
use crate::library::{Item, Library};
use lumo_line::player::art::{Art, MOST};
use std::array::from_fn;

const LIMIT: usize = 24 * 1024;

fn picture_name(item: &Item) -> Option<&str> {
    item.art
        .as_deref()
        .filter(|name| lumo_line::hub::valid(name))
}

pub(super) fn offered(item: &Item) -> bool {
    picture_name(item).is_some()
}

/// The caller has just rechecked the row and permission to see it.
pub(super) fn jpeg(reader: &mut dyn Library, item: &Item) -> Option<String> {
    let name = picture_name(item)?;
    let art = reader.pictures()?.picture(name)?;
    if art.name != name {
        return None;
    }
    encode(&art).map(|bytes| base64(&bytes))
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let mut group = [0; 4];
        group[1..=part.len()].copy_from_slice(part);
        let bits = u32::from_be_bytes(group);
        for i in 0..4 {
            text.push(if i > part.len() {
                '='
            } else {
                LETTERS[((bits >> (18 - i * 6)) & 63) as usize] as char
            });
        }
    }
    text
}

fn encode(art: &Art) -> Option<Vec<u8>> {
    if !art.fits(MOST) || art.size.contains(&0) {
        return None;
    }
    let [w, h] = art.size.map(usize::from);
    if art.colors.len() != w * h * 3 {
        return None;
    }
    // Very detailed covers can exceed the byte limit. Fit again from the
    // same pixels. At 40, even 75 blocks of 64 two-byte codes with a
    // stuffed zero after every byte fit under the limit.
    [160, 112, 80, 40].into_iter().find_map(|side| {
        let size = crate::jpeg::fit([w, h], [side; 2]);
        compress(art, size)
    })
}

/// Average the source rectangle, extending the edges to complete a block.
/// Convert RGB to full-range JPEG YCbCr with the level shift already applied.
fn point(art: &Art, [w, h]: [usize; 2], x: usize, y: usize) -> [f32; 3] {
    let [width, height] = art.size.map(usize::from);
    let x = x.min(w - 1);
    let y = y.min(h - 1);
    let cols = x * width / w..(x + 1) * width / w;
    let rows = y * height / h..(y + 1) * height / h;
    let count = (cols.len() * rows.len()) as f32;
    let mut total = [0u32; 3];
    let pixels = art.colors.as_chunks::<3>().0;
    for row in rows {
        let start = row * width;
        for pixel in &pixels[start + cols.start..start + cols.end] {
            for (sum, &part) in total.iter_mut().zip(pixel) {
                *sum += u32::from(part);
            }
        }
    }
    let [r, g, b] = total.map(|sum| sum as f32 / count);
    let light = 0.299 * r + 0.587 * g + 0.114 * b;
    [light - 128., (b - light) / 1.772, (r - light) / 1.402]
}

type Block = [[f32; 8]; 8];

/// Transform rows and transpose. A second pass gives the two-dimensional DCT.
fn turn(block: &Block, waves: &Block) -> Block {
    from_fn(|k| from_fn(|y| block[y].iter().zip(waves[k]).map(|(a, b)| a * b).sum()))
}

fn compress(art: &Art, [w, h]: [usize; 2]) -> Option<Vec<u8>> {
    let waves: Block = from_fn(|k| {
        from_fn(|x| {
            if k == 0 {
                std::f32::consts::FRAC_1_SQRT_2 / 2.
            } else {
                (((2 * x + 1) * k) as f32 * std::f32::consts::PI / 16.).cos() / 2.
            }
        })
    });
    // Zigzag from low to high frequencies, reversing on each diagonal.
    let mut order: [usize; 64] = from_fn(|i| i);
    order.sort_unstable_by_key(|&i| {
        let d = i / 8 + i % 8;
        (d, if d % 2 == 0 { i % 8 } else { i / 8 })
    });
    // Keep broad shapes sharp. Coarser steps at high frequency save space
    // for full color resolution, particularly on small lettering.
    let steps = order.map(|i| (5 + (i / 8).pow(2) + (i % 8).pow(2)) as u8);
    let mut output = Writer::start(w as u8, h as u8, steps);
    let mut previous = [0; 3];
    for top in (0..h).step_by(8) {
        for left in (0..w).step_by(8) {
            let mut planes = [[[0.; 8]; 8]; 3];
            for y in 0..8 {
                for x in 0..8 {
                    let color = point(art, [w, h], left + x, top + y);
                    for (plane, value) in planes.iter_mut().zip(color) {
                        plane[y][x] = value;
                    }
                }
            }
            for (plane, last) in planes.iter().zip(&mut previous) {
                let dct = turn(&turn(plane, &waves), &waves);
                let values = from_fn(|k| {
                    let i = order[k];
                    (dct[i / 8][i % 8] / f32::from(steps[k])).round() as i32
                });
                output.block(values, last)?;
            }
        }
    }
    output.bits(0x7f, 7)?; // Finish a partial byte with ones.
    output.bytes.extend([0xff, 0xd9]);
    Some(output.bytes)
}

struct Writer {
    bytes: Vec<u8>,
    pending: u32,
    used: u32,
}

impl Writer {
    fn start(w: u8, h: u8, steps: [u8; 64]) -> Self {
        let mut bytes = Vec::with_capacity(LIMIT);
        bytes.extend([0xff, 0xd8]);
        let mut segment = |tag, data: &[u8]| {
            bytes.extend([0xff, tag]);
            bytes.extend((data.len() as u16 + 2).to_be_bytes());
            bytes.extend(data);
        };
        segment(0xe0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        let mut table = vec![0];
        table.extend(steps);
        segment(0xdb, &table);
        segment(
            0xc0,
            &[8, 0, h, 0, w, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0],
        );
        // Shared canonical Huffman tables. DC sizes use four bits each.
        // AC uses 00 for end, 0100..0111 for the four common sizes and
        // 128..252 for a run of 16 zeros or any remaining run and size.
        // |DCT| <= 8 * 128; steps >= 5 keep all AC sizes within eight bits.
        let mut codes = vec![0; 17];
        codes[4] = 12;
        codes.extend(0..12);
        codes.extend([0x10, 0, 1, 0, 4, 0, 0, 0, 125]);
        codes.extend([0; 8]);
        codes.extend([0, 1, 2, 3, 4, 0xf0]);
        codes.extend((4..128).map(|i| ((i / 8) << 4) | (i % 8 + 1)));
        segment(0xc4, &codes);
        segment(0xda, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]);
        Self {
            bytes,
            pending: 0,
            used: 0,
        }
    }

    fn bits(&mut self, value: u32, size: u32) -> Option<()> {
        self.pending = (self.pending << size) | (value & ((1 << size) - 1));
        self.used += size;
        while self.used >= 8 {
            self.used -= 8;
            let byte = (self.pending >> self.used) as u8;
            if self.bytes.len() > LIMIT - 4 {
                return None; // Leave room for stuffing and the end marker.
            }
            self.bytes.push(byte);
            if byte == 0xff {
                self.bytes.push(0);
            }
        }
        Some(())
    }

    fn block(&mut self, values: [i32; 64], last: &mut i32) -> Option<()> {
        let mut run = 0;
        for (i, mut value) in values.into_iter().enumerate() {
            if i == 0 {
                value -= std::mem::replace(last, value);
            } else if value == 0 {
                run += 1;
                continue;
            }
            let size = 32 - value.unsigned_abs().leading_zeros();
            if i == 0 {
                self.bits(size, 4)?;
            } else {
                while run >= 16 {
                    self.bits(128, 8)?;
                    run -= 16;
                }
                if run == 0 && size <= 4 {
                    self.bits(3 + size, 4)?;
                } else {
                    self.bits(124 + 8 * run + size, 8)?;
                }
                run = 0;
            }
            self.bits((value - i32::from(value < 0)) as u32, size)?;
        }
        if run > 0 {
            self.bits(0, 2)?;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_rows_picture_while_signed_in() {
        let mut sample = crate::sample::Sample::default();
        let row = sample.search("Street Recording").unwrap().remove(0);
        assert!(!offered(&row));
        assert!(jpeg(&mut sample, &row).is_none());
        let row = sample.search("Low Tide Radio").unwrap().remove(0);
        assert!(offered(&row));
        let name = row.art.as_deref().unwrap();
        let art = sample.pictures().unwrap().picture(name).unwrap();
        let bytes = encode(&art).unwrap();
        assert_eq!(jpeg(&mut sample, &row).unwrap(), base64(&bytes));
        let poster = crate::jpeg::read(&bytes, MOST).unwrap();
        assert_eq!(poster.size, [107, 160]);
        sample.sign_out().unwrap();
        assert!(jpeg(&mut sample, &row).is_none());
    }

    #[test]
    fn colors_and_orientation_survive_odd_sized_blocks() {
        let mut art = Art {
            size: [31, 29],
            ..Art::none("a")
        };
        for y in 0..29 {
            for x in 0..31 {
                art.colors.extend([x * 8, y * 8, 255 - x * 4 - y * 3]);
            }
        }
        let bytes = encode(&art).unwrap();
        let copy = crate::jpeg::read(&bytes, MOST).unwrap();
        assert_eq!(copy.size, art.size);
        assert!(
            copy.colors
                .iter()
                .zip(&art.colors)
                .all(|(a, b)| a.abs_diff(*b) <= 8)
        );
        art.colors.pop();
        assert!(encode(&art).is_none());
        assert!(encode(&Art::none("a")).is_none());
        art.size = [u16::MAX; 2];
        assert!(encode(&art).is_none());
    }

    #[test]
    fn noise_shrinks_before_crossing_the_limit() {
        let mut art = Art {
            size: [160; 2],
            ..Art::none("a")
        };
        let mut seed = 17u32;
        for _ in 0..160 * 160 * 3 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            art.colors.push((seed >> 24) as u8);
        }
        let bytes = encode(&art).unwrap();
        assert!(bytes.len() <= LIMIT);
        assert!(base64(&bytes).len() <= 32 * 1024);
        let copy = crate::jpeg::read(&bytes, MOST).unwrap();
        assert!(matches!(copy.size, [112, 112] | [80, 80] | [40, 40]));
    }

    #[test]
    fn base64_uses_standard_alphabet_and_padding() {
        assert_eq!(base64(&[255]), "/w==");
        assert_eq!(base64(&[255, 239]), "/+8=");
        assert_eq!(base64(&[255, 239, 255]), "/+//");
    }
}
