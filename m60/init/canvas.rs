// SPDX-License-Identifier: GPL-2.0-or-later
//! On-demand ARGB drawing. The SVG and glyph masks are compiled on the
//! host so the guest does not need a desktop, GPU or font engine.
use crate::display::{HEIGHT, WIDTH};

const SCENE: &[u8; WIDTH * HEIGHT * 4] = include_bytes!(env!("M60_SKY"));
const GLYPHS: &[u8] = include_bytes!(env!("M60_FONT"));
const ENTRY: usize = 9;
const CHARS: usize = 95;
const ALPHAS: usize = ENTRY * CHARS * 7;

#[derive(Clone, Copy)]
pub enum Font {
    Small,
    Label,
    Body,
    Button,
    Brand,
    Title,
    Code,
}

struct Glyph {
    advance: i32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    alphas: &'static [u8],
}

impl Font {
    fn glyph(self, c: u8) -> Glyph {
        let index = if (32..=126).contains(&c) {
            c - 32
        } else {
            b'?' - 32
        };
        let pos = (self as usize * CHARS + index as usize) * ENTRY;
        let data = &GLYPHS[pos..pos + ENTRY];
        let start = ALPHAS + u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
        let width = data[4] as i32;
        let height = data[5] as i32;
        let advance = data[8] as i32
            - match self {
                Self::Title => 3,
                Self::Brand => 2,
                Self::Button => 1,
                _ => 0,
            };
        Glyph {
            advance,
            x: data[6] as i8 as i32,
            y: data[7] as i8 as i32,
            width,
            height,
            alphas: &GLYPHS[start..start + (width * height) as usize],
        }
    }
    pub fn width(self, s: &str) -> i32 {
        s.bytes().map(|c| self.glyph(c).advance).sum()
    }
}

pub struct Canvas<'a>(pub &'a mut [u32]);

fn mix(bg: u32, fg: u32, alpha: u32) -> u32 {
    let a = alpha + 1;
    let b = 256 - a;
    let rb = ((bg & 0xff00ff) * b + (fg & 0xff00ff) * a) >> 8;
    let g = ((bg & 0x00ff00) * b + (fg & 0x00ff00) * a) >> 8;
    0xff000000 | (rb & 0xff00ff) | (g & 0xff00)
}

impl Canvas<'_> {
    fn bytes(&mut self) -> &mut [u8] {
        assert_eq!(self.0.len(), WIDTH * HEIGHT);
        // SAFETY: Each ARGB word is fully initialized and has a valid
        // representation for every byte sequence on our little-endian target.
        unsafe { std::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast::<u8>(), SCENE.len()) }
    }

    pub fn background(&mut self) {
        self.bytes().copy_from_slice(SCENE);
    }

    pub fn restore(&mut self, x: i32, y: i32, w: i32, h: i32) {
        assert!(
            x >= 0 && y >= 0 && w > 0 && h > 0 && x + w <= WIDTH as i32 && y + h <= HEIGHT as i32
        );
        let bytes = self.bytes();
        for row in y..y + h {
            let start = (row as usize * WIDTH + x as usize) * 4;
            let end = start + w as usize * 4;
            bytes[start..end].copy_from_slice(&SCENE[start..end]);
        }
    }

    fn dot(&mut self, x: i32, y: i32, color: u32, alpha: u32) {
        if alpha == 0 || x as usize >= WIDTH || y as usize >= HEIGHT {
            return;
        }
        let p = &mut self.0[y as usize * WIDTH + x as usize];
        *p = mix(*p, color, alpha);
    }

    pub fn label(&mut self, x: i32, y: i32, font: Font, s: &str, color: u32) {
        let mut pen = x;
        for c in s.bytes() {
            let g = font.glyph(c);
            for row in 0..g.height {
                for col in 0..g.width {
                    let alpha = g.alphas[(row * g.width + col) as usize] as u32;
                    self.dot(pen + g.x + col, y + g.y + row, color, alpha);
                }
            }
            pen += g.advance;
        }
    }
    pub fn center(&mut self, x: i32, y: i32, font: Font, s: &str, color: u32) {
        self.label(x - font.width(s) / 2, y, font, s, color);
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32) {
        assert!(
            x >= 0
                && y >= 0
                && (x + w) <= WIDTH as i32
                && (y + h) <= HEIGHT as i32
                && 2 * r <= w.min(h)
        );
        let color = color | 0xff000000;
        for row in 0..h {
            let dy = (r - 1 - row.min(h - 1 - row)).max(0);
            let mut inset = 0;
            if dy > 0 {
                let d = dy as f32 + 0.5;
                let edge = r as f32 - ((r * r) as f32 - d * d).sqrt();
                inset = edge.ceil() as i32;
                let alpha = ((inset as f32 - edge) * 255.0) as u32;
                self.dot(x + inset - 1, y + row, color, alpha);
                self.dot(x + w - inset, y + row, color, alpha);
            }
            let pos = (y + row) as usize * WIDTH + x as usize;
            self.0[pos + inset as usize..pos + (w - inset) as usize].fill(color);
        }
    }

    pub fn disc(&mut self, x: i32, y: i32, r: i32, color: u32) {
        self.rect(x - r, y - r, r * 2, r * 2, r, color);
    }

    pub fn path(&mut self, x: i32, y: i32, points: &[(i32, i32)], stroke: i32, color: u32) {
        for line in points.windows(2) {
            let ((ax, ay), (bx, by)) = (line[0], line[1]);
            let (dx, dy) = ((bx - ax) as f32, (by - ay) as f32);
            let len = dx * dx + dy * dy;
            let radius = stroke as f32 * 0.5 + 0.5;
            for j in ay.min(by) - stroke..=ay.max(by) + stroke {
                for i in ax.min(bx) - stroke..=ax.max(bx) + stroke {
                    let (u, v) = ((i - ax) as f32, (j - ay) as f32);
                    let t = ((u * dx + v * dy) / len).clamp(0., 1.);
                    let (u, v) = (u - t * dx, v - t * dy);
                    let dist = (u * u + v * v).sqrt();
                    if dist < radius {
                        self.dot(x + i, y + j, color, ((radius - dist).min(1.) * 255.) as u32);
                    }
                }
            }
        }
    }
}
