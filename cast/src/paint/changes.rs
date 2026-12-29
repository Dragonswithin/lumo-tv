// SPDX-License-Identifier: GPL-2.0-or-later
//! Track what each of the two display frames still needs, as the menu
//! does. Compare the small packed planes in RAM, never the screen. Keep
//! one span per output row to bound the number of driver calls.
use super::{H, Shape, W};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Changes {
    pub rows: [Vec<Range<usize>>; 2],
}

impl Changes {
    fn add(&mut self, span: Range<usize>) {
        let y = span.start / W;
        for rows in &mut self.rows {
            let old = &mut rows[y];
            if Range::is_empty(old) {
                *old = span.clone();
            } else {
                old.start = old.start.min(span.start);
                old.end = old.end.max(span.end);
            }
        }
    }

    /// Controls can both appear and disappear. Repaint both footprints.
    pub fn controls(&mut self, spans: &[Range<usize>]) {
        for span in spans {
            self.add(span.clone());
        }
    }

    /// At 1080p, a 32 by 2 input block maps to itself. At 720p the
    /// same block maps to 48 by 3. Both layouts use whole chroma cells
    /// and whole groups of the scaler. Other shapes repaint in full.
    pub fn video(&mut self, shape: Shape, frame: &[u8], previous: Option<&[u8]>) {
        let (cols, height, prior) = match (shape.width, previous.filter(|_| shape.hd())) {
            (1920, Some(old)) => (32, 2, old),
            (1280, Some(old)) => (48, 3, old),
            _ => {
                for rows in &mut self.rows {
                    rows.clear();
                    rows.extend((0..H).map(|y| y * W..(y + 1) * W));
                }
                return;
            }
        };
        let old = Blocks::new(prior);
        let new = Blocks::new(frame);
        let count = W / cols;
        for y in 0..H / height {
            let differs = |&x: &usize| {
                let c = y * count + x;
                let luma = c + y * count;
                !same(&old.y[luma], &new.y[luma])
                    || !same(&old.y[luma + count], &new.y[luma + count])
                    || !same(&old.u[c], &new.u[c])
                    || !same(&old.v[c], &new.v[c])
            };
            let mut row = 0..count;
            if let Some(left) = row.find(differs) {
                let right = row.rfind(differs).unwrap_or(left);
                for line in y * height..(y + 1) * height {
                    let start = line * W;
                    self.add(start + left * cols..start + (right + 1) * cols);
                }
            }
        }
    }
}

struct Blocks<'a> {
    y: &'a [[u8; 32]],
    u: &'a [[u8; 16]],
    v: &'a [[u8; 16]],
}

impl<'a> Blocks<'a> {
    fn new(frame: &'a [u8]) -> Self {
        let (y, uv) = frame.split_at(frame.len() * 2 / 3);
        let (u, v) = uv.split_at(uv.len() / 2);
        Self {
            y: y.as_chunks().0,
            u: u.as_chunks().0,
            v: v.as_chunks().0,
        }
    }
}

// The target's memcmp checks a byte at a time. Compare whole words
// without requiring a particular alignment of the input buffer.
#[inline(always)]
fn same<const N: usize>(a: &[u8; N], b: &[u8; N]) -> bool {
    const { assert!(N.is_multiple_of(4)) };
    a.as_chunks()
        .0
        .iter()
        .zip(b.as_chunks().0)
        .all(|(&l, &r)| u32::from_ne_bytes(l) == u32::from_ne_bytes(r))
}
