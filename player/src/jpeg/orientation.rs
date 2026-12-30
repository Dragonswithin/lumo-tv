// SPDX-License-Identifier: GPL-2.0-or-later
//! A camera can store a portrait in landscape rows. Read only the
//! orientation of the main photo, never a thumbnail or a subdirectory.
//! TIFF 6.0, section 8, Orientation (tag 274).
use crate::png::Image;

#[derive(Clone, Copy, Default)]
pub(super) struct Orientation {
    transpose: bool,
    mirror: bool,
    flip: bool,
}

impl Orientation {
    pub fn read(segment: &[u8]) -> Option<Self> {
        let tiff = segment.strip_prefix(b"Exif\0\0")?;
        let little = match tiff.first_chunk::<4>()? {
            b"II*\0" => true,
            b"MM\0*" => false,
            _ => return None,
        };
        let short = |data| {
            if little {
                u16::from_le_bytes(data)
            } else {
                u16::from_be_bytes(data)
            }
        };
        let long = |data| {
            if little {
                u32::from_le_bytes(data)
            } else {
                u32::from_be_bytes(data)
            }
        };
        let start = long(*tiff[4..].first_chunk::<4>()?) as usize;
        if start < 8 {
            return None;
        }
        let (count, entries) = tiff.get(start..)?.split_first_chunk::<2>()?;
        let entries = entries
            .as_chunks::<12>()
            .0
            .get(..usize::from(short(*count)))?;
        for entry in entries {
            if short([entry[0], entry[1]]) != 274 {
                continue;
            }
            // One SHORT fits in the directory entry itself.
            if short([entry[2], entry[3]]) != 3 || long(entry[4..8].try_into().ok()?) != 1 {
                return None;
            }
            let code = short([entry[8], entry[9]]);
            return (1..=8).contains(&code).then_some(Self {
                transpose: code >= 5,
                mirror: matches!(code, 2 | 3 | 6 | 7),
                flip: matches!(code, 3 | 4 | 7 | 8),
            });
        }
        None
    }

    /// Fit before decoding the blocks, in the axes of the file.
    pub fn room(self, [w, h]: [u16; 2]) -> [u16; 2] {
        if self.transpose { [h, w] } else { [w, h] }
    }

    pub fn display(self, mut image: Image) -> Image {
        if self.transpose {
            let [width, height] = image.size.map(usize::from);
            let source = image.colors.as_chunks::<3>().0;
            // Only the fitted image is transposed. Work in short strips
            // to keep a few source rows in cache while writing a column.
            const ROWS: usize = 16;
            let mut out = vec![0; image.colors.len()];
            let target = out.as_chunks_mut::<3>().0;
            for (i, strip) in source.chunks(width * ROWS).enumerate() {
                for (x, column) in target.chunks_exact_mut(height).enumerate() {
                    for (to, row) in column[i * ROWS..].iter_mut().zip(strip.chunks_exact(width)) {
                        *to = row[x];
                    }
                }
            }
            image.colors = out;
            image.size.swap(0, 1);
        }
        let pixels = image.colors.as_chunks_mut::<3>().0;
        if self.flip {
            // Walking backwards flips both axes.
            pixels.reverse();
        }
        if self.mirror != self.flip {
            for row in pixels.chunks_exact_mut(usize::from(image.size[0])) {
                row.reverse();
            }
        }
        image
    }
}
