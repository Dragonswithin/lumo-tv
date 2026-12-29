// SPDX-License-Identifier: GPL-2.0-or-later
//! Put one clear YUV picture behind the receiver's page. Only the screen
//! process ever sees a device. The player supplies a checked picture size
//! and tightly packed planes, with no say in where the screen puts them.
mod changes;

use crate::frames::{COUNT, FRAME, HEIGHT, OFFSET, WIDTH};
use crate::pictures::{Channel, Shape};
use crate::screen::Page;
use changes::Changes;
use std::fs::File;
use std::io::Result;
use std::ops::Range;
use std::os::unix::fs::FileExt;

const W: usize = WIDTH as usize;
const H: usize = HEIGHT as usize;
const BLACK: u32 = 0xff00_0000;
/// 24 display rows come from 16 complete 720p rows or 24 complete
/// 1080p rows. A band needs only 180 KiB of temporary RGB memory.
const BAND: usize = 24;
/// Six output rows contain two complete 720p row pairs after scaling,
/// or three native pairs. Keep the larger bands for driver writes.
const STRIP: usize = 6;
const _: () = assert!(H.is_multiple_of(BAND) && BAND.is_multiple_of(STRIP));

// The M60-D1 has 226 MiB of display memory. Keep the first 32 MiB for
// the menu and the next two groups of three frames for Cast and Web.
// The two complete composite frames have their own 32 MiB block.
const WEB: u32 = 64 << 20;
// When graphics is enabled, the renderer can still be unwinding a
// failed first draw. Keep CPU fallback beyond all three of its slots.
#[cfg(feature = "gpu-video")]
const MOVIE: u32 = 128 << 20;
#[cfg(not(feature = "gpu-video"))]
const MOVIE: u32 = 96 << 20;
const _: () = assert!(OFFSET + COUNT * FRAME <= WEB);
const _: () = assert!(WEB + 3 * FRAME <= MOVIE);
const _: () = assert!(FRAME.is_multiple_of(4096) && MOVIE + 2 * FRAME <= 226 << 20);

#[derive(Default)]
pub struct Movie {
    shape: Option<Shape>,
    planes: Vec<u8>,
    previous: Vec<u8>,
    changes: Changes,
    page: Vec<u32>,
    coverage: Vec<Range<usize>>,
    picture: Vec<u32>,
    second: bool,
}

impl Movie {
    /// Keep the last decoded picture for the controls on a paused movie.
    /// Give the RAM back when the player clears the picture.
    pub fn receive(&mut self, channel: &mut Channel) -> Result<()> {
        std::mem::swap(&mut self.previous, &mut self.planes);
        if let Some(shape) = channel.take(&mut self.planes)? {
            let same = self.shape == Some(shape);
            self.changes.video(
                shape,
                &self.planes,
                same.then_some(self.previous.as_slice()),
            );
            self.shape = Some(shape);
        } else {
            *self = Self {
                second: self.second,
                ..Self::default()
            };
        }
        Ok(())
    }

    /// Read each completed browser page once, before acknowledging its
    /// flip. The graphics chip can reuse that memory after the reply.
    pub fn prepare(&mut self, device: &File, page: Page, changed: bool) -> Result<Option<u32>> {
        let Some(shape) = self.shape else {
            return Ok(None);
        };
        if changed || self.page.is_empty() {
            self.page.resize(W * H, 0);
            // SAFETY: exclusive access to the whole zeroed pixel array
            // for this call. Every four-byte sequence is a valid pixel.
            let bytes = unsafe {
                std::slice::from_raw_parts_mut(self.page.as_mut_ptr().cast(), FRAME as usize)
            };
            device.read_exact_at(bytes, u64::from(page.offset()))?;
            self.changes.controls(&self.coverage);
            coverage(&self.page, &mut self.coverage);
            self.changes.controls(&self.coverage);
        }
        let offset = MOVIE + u32::from(self.second) * FRAME;
        self.draw(shape, |start, pixels| {
            // SAFETY: initialized contiguous ARGB pixels, four bytes each.
            let bytes =
                unsafe { std::slice::from_raw_parts(pixels.as_ptr().cast(), size_of_val(pixels)) };
            device.write_all_at(bytes, u64::from(offset) + (start * 4) as u64)
        })?;
        Ok(Some(offset))
    }

    fn draw(
        &mut self,
        shape: Shape,
        mut write: impl FnMut(usize, &[u32]) -> Result<()>,
    ) -> Result<()> {
        self.picture.resize(W * BAND, 0);
        let mut controls = self.coverage.as_slice();
        let changed = &self.changes.rows[usize::from(self.second)];
        for (block, rows) in changed.as_chunks::<BAND>().0.iter().enumerate() {
            let first = block * BAND;
            let start = first * W;
            let count = controls.partition_point(|span| span.start < start + W * BAND);
            let (here, later) = controls.split_at(count);
            controls = later;
            if rows.iter().all(Range::is_empty) {
                continue;
            }
            paint_band(shape, &self.planes, first, rows, &mut self.picture);
            for span in here {
                // Unchanged parts of the band can contain old scratch
                // pixels. Only composite controls where we will write.
                let dirty = &rows[(span.start - start) / W];
                let left = span.start.max(dirty.start);
                let right = span.end.min(dirty.end);
                if left >= right {
                    continue;
                }
                let under = &mut self.picture[left - start..right - start];
                let over = &self.page[left..right];
                for (pixel, &top) in under.iter_mut().zip(over) {
                    *pixel = blend(*pixel, top);
                }
            }
            transfer(rows, |span| {
                write(
                    span.start,
                    &self.picture[span.start - start..span.end - start],
                )
            })?;
        }
        Ok(())
    }

    /// Called only after the driver has finished the exchange.
    pub fn presented(&mut self) {
        self.changes.rows[usize::from(self.second)].fill(0..0);
        self.second = !self.second;
    }
}

/// Merge adjacent spans so full-width motion takes one call per band.
fn transfer(
    rows: &[Range<usize>],
    mut write: impl FnMut(Range<usize>) -> Result<()>,
) -> Result<()> {
    let mut changed = rows.iter().filter(|span| !span.is_empty()).cloned();
    if let Some(mut run) = changed.next() {
        for part in changed {
            if part.start == run.end {
                run.end = part.end;
            } else {
                write(run)?;
                run = part;
            }
        }
        write(run)?;
    }
    Ok(())
}

/// At most one span per row, even for a page with every other pixel lit.
/// Most controls leave most rows clear.
fn coverage(page: &[u32], spans: &mut Vec<Range<usize>>) {
    spans.clear();
    let visible = |pixel: &u32| *pixel >> 24 != 0;
    for (y, row) in page.as_chunks::<W>().0.iter().enumerate() {
        if let Some(left) = row.iter().position(visible) {
            let right = row.iter().rposition(visible).unwrap_or(left);
            let start = y * W;
            spans.push(start + left..start + right + 1);
        }
    }
}

/// Chromium's premultiplied page over an opaque movie. Never let a bad
/// component spill into the neighboring channel.
fn blend(movie: u32, page: u32) -> u32 {
    match page >> 24 {
        0 => movie,
        255 => page,
        alpha => {
            let component = |shift: u32| {
                let over = (page >> shift) & 255;
                let under = (movie >> shift) & 255;
                (over + (under * (255 - alpha) + 127) / 255).min(255) << shift
            };
            BLACK | component(16) | component(8) | component(0)
        }
    }
}

#[cfg(target_arch = "arm")]
#[link(name = "castcodec", kind = "static")]
unsafe extern "C" {
    fn lumo_sdr(width: u32, yuv: *const u8, picture: *mut u32, first: u32, rows: u32);
    fn lumo_sdr_region(
        width: u32,
        yuv: *const u8,
        picture: *mut u32,
        first: u32,
        rows: u32,
        left: u32,
        right: u32,
    );
}

/// Expand the union of the dirty output spans to whole 16-pixel source
/// groups. Controls can begin or end at any pixel, even at the last one.
#[cfg(any(target_arch = "arm", test))]
fn columns(width: usize, first: usize, rows: &[Range<usize>; STRIP]) -> Range<usize> {
    let mut left = W;
    let mut right = 0;
    for (i, row) in rows.iter().enumerate() {
        if !row.is_empty() {
            let start = (first + i) * W;
            left = left.min(row.start - start);
            right = right.max(row.end - start);
        }
    }
    if right == 0 {
        return 0..0;
    }
    let group = if width == 1280 { 24 } else { 16 };
    left / group * 16..right.div_ceil(group) * 16
}

fn paint_band(
    shape: Shape,
    planes: &[u8],
    first: usize,
    rows: &[Range<usize>; BAND],
    picture: &mut [u32],
) {
    #[cfg(target_arch = "arm")]
    if !shape.full && !shape.sd && shape.hd() && rows.iter().any(|span| span.len() != W) {
        assert_eq!(planes.len(), shape.bytes());
        assert_eq!(picture.len(), W * BAND);
        assert!(first.is_multiple_of(BAND) && first + BAND <= H);
        for (index, strip) in rows.as_chunks::<STRIP>().0.iter().enumerate() {
            let line = first + index * STRIP;
            let source = columns(shape.width, line, strip);
            if source.is_empty() {
                continue;
            }
            let out = &mut picture[index * STRIP * W..][..STRIP * W];
            // SAFETY: each strip has a full 1920-pixel stride and maps to
            // four or six complete source rows. The converter checks both
            // axes against the same two known plane layouts.
            unsafe {
                lumo_sdr_region(
                    shape.width as u32,
                    planes.as_ptr(),
                    out.as_mut_ptr(),
                    (line * shape.height / H) as u32,
                    (STRIP * shape.height / H) as u32,
                    source.start as u32,
                    source.end as u32,
                );
            }
        }
        return;
    }
    #[cfg(not(target_arch = "arm"))]
    let _ = rows;
    paint(shape, planes, first, picture);
}

fn paint(shape: Shape, planes: &[u8], first: usize, picture: &mut [u32]) {
    assert_eq!(planes.len(), shape.bytes());
    assert!(first.is_multiple_of(BAND) && picture.len().is_multiple_of(W * BAND));
    let rows = picture.len() / W;
    assert!(first + rows <= H);
    #[cfg(target_arch = "arm")]
    if !shape.full && !shape.sd && shape.hd() {
        // SAFETY: whole bands map to even source row boundaries in both
        // formats. The converter writes W pixels per output row starting
        // at the beginning of this buffer, reading the checked full planes.
        unsafe {
            lumo_sdr(
                shape.width as u32,
                planes.as_ptr(),
                picture.as_mut_ptr(),
                (first * shape.height / H) as u32,
                (rows * shape.height / H) as u32,
            );
        }
        return;
    }
    scaled(shape, planes, first, picture);
}

fn scaled(shape: Shape, planes: &[u8], start: usize, picture: &mut [u32]) {
    let Shape {
        width: w,
        height: h,
        full,
        sd,
        aspect,
    } = shape;
    let (y, chroma) = planes.split_at(w * h);
    let (u, v) = chroma.split_at(w * h / 4);
    let (width, height) = aspect.fit(w, h);
    let left = (W - width) / 2;
    let top = (H - height) / 2;
    if (width, height) != (W, H) {
        picture.fill(BLACK);
    }
    // BT.601 for SD, BT.709 for HD. Coefficients are rounded to
    // multiples of 1/256, with studio or full luma and chroma ranges.
    let (black, ky, rv, gu, gv, bu) = match (full, sd) {
        (false, false) => (16, 298, 459, 55, 136, 541),
        (false, true) => (16, 298, 409, 100, 208, 516),
        (true, false) => (0, 256, 403, 48, 120, 475),
        (true, true) => (0, 256, 359, 88, 183, 454),
    };
    let clip = |c: i32| ((c + 128) >> 8).clamp(0, 255) as u32;
    // Nearest pixel center. Do the division once per column or row.
    let mut columns = [0; W];
    for (x, source) in columns[..width].iter_mut().enumerate() {
        *source = (2 * x + 1) * w / (2 * width);
    }
    let mut last = None;
    for line in start.max(top)..(start + picture.len() / W).min(top + height) {
        let first = (line - start) * W + left;
        let row = line - top;
        let source = (2 * row + 1) * h / (2 * height);
        if last == Some(source) {
            picture.copy_within(first - W..first - W + width, first);
            continue;
        }
        last = Some(source);
        let luma = &y[source * w..];
        let chroma = (source / 2) * (w / 2);
        for (dest, &x) in picture[first..first + width].iter_mut().zip(&columns) {
            let y = ky * (i32::from(luma[x]) - black);
            let cb = i32::from(u[chroma + x / 2]) - 128;
            let cr = i32::from(v[chroma + x / 2]) - 128;
            *dest = BLACK
                | clip(y + rv * cr) << 16
                | clip(y - gu * cb - gv * cr) << 8
                | clip(y + bu * cb);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn solid(shape: Shape, y: u8, u: u8, v: u8) -> Vec<u8> {
        let size = shape.width * shape.height;
        let mut planes = vec![y; shape.bytes()];
        planes[size..size + size / 4].fill(u);
        planes[size + size / 4..].fill(v);
        planes
    }

    #[test]
    fn receiver_pages_can_never_select_a_movie_frame() {
        for index in 0..=u8::MAX {
            match Page::new(index) {
                Ok(page) => {
                    assert!(u32::from(index) < COUNT);
                    assert_eq!(page.offset(), OFFSET + u32::from(index) * FRAME);
                    assert!(page.offset() + FRAME <= WEB);
                }
                Err(_) => assert!(u32::from(index) >= COUNT),
            }
        }
    }

    #[test]
    fn controls_have_transparent_holes_and_soft_edges() {
        let mut page = vec![0; W * 3];
        page[W + 5] = 0xff12_3456;
        page[W + 7] = 0x8040_2010;
        page[2 * W - 1] = 0x00ff_ffff;
        let mut spans = vec![];
        coverage(&page, &mut spans);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0], W + 5..W + 8);
        let under = 0xff40_80ff;
        assert_eq!(blend(under, page[W + 5]), page[W + 5]);
        assert_eq!(blend(under, page[W + 6]), under);
        assert_eq!(blend(under, page[W + 7]), 0xff60_608f);
        assert_eq!(blend(under, 0x00ff_ffff), under);
        assert_eq!(blend(under, 0x80ff_ffff), 0xffff_ffff);
    }

    #[test]
    fn range_matrix_and_chroma_order_match_the_clip() {
        let mut pixels = vec![0; W * H];
        for (args, [y, u, v]) in [
            ([1280, 720, 0, 0], [63, 102, 240]),
            ([1920, 1080, 0, 0], [63, 102, 240]),
            ([32, 18, 0, 1], [81, 90, 240]),
            ([32, 18, 1, 0], [54, 99, 255]),
            ([32, 18, 1, 1], [76, 85, 255]),
        ] {
            let shape = Shape::new(args).unwrap();
            let mut planes = solid(shape, y, u, v);
            // The first two cells exercise black and white levels.
            let width = shape.width;
            let size = width * shape.height;
            for start in [0, width] {
                planes[start..start + 2].fill(if shape.full { 0 } else { 16 });
                planes[start + 2..start + 4].fill(if shape.full { 255 } else { 235 });
            }
            for start in [size, size + size / 4] {
                planes[start..start + 2].fill(128);
            }
            paint(shape, &planes, 0, &mut pixels);
            assert_eq!(pixels[0], BLACK);
            assert_eq!(pixels[3 * W / width], 0xffff_ffff);
            let [b, g, r, a] = pixels[W * H - 1].to_le_bytes();
            assert!(b <= 2 && g <= 2 && r >= 253 && a == 255, "{args:?}");
        }
    }

    #[test]
    fn a_change_of_aspect_clears_both_bars() {
        let mut pixels = vec![u32::MAX; W * H];
        for (size, expected) in [
            ([640, 480], (1440, 1080)),
            ([1920, 800], (1920, 800)),
            ([2, 1080], (2, 1080)),
            ([1920, 2], (1920, 2)),
        ] {
            let shape = Shape::new([size[0], size[1], 0, 0]).unwrap();
            assert_eq!(shape.aspect.fit(shape.width, shape.height), expected);
            let planes = solid(shape, 235, 128, 128);
            paint(shape, &planes, 0, &mut pixels);
            assert_eq!(pixels[0], BLACK);
            assert_eq!(pixels[H / 2 * W + W / 2], 0xffff_ffff);
            assert_eq!(pixels[W * H - 1], BLACK);
            let lit = pixels.iter().filter(|&&p| p == 0xffff_ffff).count();
            assert_eq!(lit, expected.0 * expected.1);
        }
    }

    #[test]
    fn non_square_hd_uses_the_correct_bars_and_repaints_both_buffers() {
        let mut pixels = vec![u32::MAX; W * H];
        let shape = Shape::new([1280, 720, 0, 0]).unwrap().with_aspect(3, 4);
        let planes = solid(shape, 235, 128, 128);
        paint(shape, &planes, 0, &mut pixels);
        for line in pixels.as_chunks::<W>().0 {
            assert!(line[..240].iter().all(|&pixel| pixel == BLACK));
            assert!(line[240..1680].iter().all(|&pixel| pixel == u32::MAX));
            assert!(line[1680..].iter().all(|&pixel| pixel == BLACK));
        }
        let mut changes = Changes::default();
        changes.video(shape, &planes, Some(&planes));
        for rows in changes.rows {
            assert_eq!(rows.len(), H);
            assert!(rows.iter().all(|span| span.len() == W));
        }
    }

    #[test]
    fn no_rows_are_repeated_or_skipped_at_a_band_boundary() {
        let mut whole = vec![0; W * H];
        let mut bands = vec![0; W * H];
        for size in [[1280, 720], [1920, 1080], [854, 480], [480, 640]] {
            let shape = Shape::new([size[0], size[1], 0, 0]).unwrap();
            let planes: Vec<_> = (0..shape.bytes())
                .map(|i| ((i ^ (i >> 11)) & 255) as u8)
                .collect();
            paint(shape, &planes, 0, &mut whole);
            for (i, rows) in bands
                .as_chunks_mut::<{ W * BAND }>()
                .0
                .iter_mut()
                .enumerate()
            {
                paint(shape, &planes, i * BAND, rows);
            }
            assert!(whole == bands, "{size:?}");
        }
    }

    #[test]
    fn a_one_pixel_change_needs_one_whole_scaler_group() {
        let first = H - STRIP;
        let mut rows = [const { 0..0 }; STRIP];
        for (width, group) in [(1280, 24), (1920, 16)] {
            assert_eq!(columns(width, first, &rows), 0..0);
            for x in 0..W {
                let start = (H - 1) * W + x;
                rows[STRIP - 1] = start..start + 1;
                let left = x / group * 16;
                assert_eq!(columns(width, first, &rows), left..left + 16);
            }
            rows[0] = first * W..first * W + 1;
            assert_eq!(columns(width, first, &rows), 0..width);
            rows.fill(0..0);
        }
    }

    #[test]
    fn a_stationary_control_only_blends_over_changed_pixels() -> Result<()> {
        let shape = Shape::new([1280, 720, 0, 0]).unwrap();
        let mut movie = Movie {
            shape: Some(shape),
            planes: solid(shape, 16, 128, 128),
            page: vec![0; W * H],
            ..Movie::default()
        };
        // The control extends past both ends, into the clean row above
        // and over a transparent hole on the last dirty row.
        let start = (H - 1) * W;
        let marker = 0xffe0_2060;
        movie.page[start - W..start + W].fill(marker);
        movie.page[start + 47] = 0;
        movie.page[start + 48] = 0x8040_2010;
        coverage(&movie.page, &mut movie.coverage);
        movie.changes.rows[0].resize(H, 0..0);
        movie.changes.rows[0][H - 1] = start + 46..start + 50;
        let mut calls = 0;
        movie.draw(shape, |at, pixels| {
            calls += 1;
            assert_eq!(at, start + 46);
            assert_eq!(pixels, [marker, BLACK, 0xff40_2010, marker]);
            Ok(())
        })?;
        assert_eq!(calls, 1);
        assert_eq!(movie.picture.iter().filter(|&&p| p == marker).count(), 2);
        Ok(())
    }

    #[cfg(target_arch = "arm")]
    #[test]
    fn bounded_neon_matches_whole_bands_and_leaves_the_rest_alone() {
        let mut whole = vec![0; W * BAND];
        let mut bounded = vec![0; W * BAND];
        for (width, height, group) in [(1280, 720, 24), (1920, 1080, 16)] {
            let shape = Shape::new([width, height, 0, 0]).unwrap();
            let planes: Vec<_> = (0..shape.bytes())
                .map(|i| (i ^ (i >> 7) ^ (i >> 12)) as u8)
                .collect();
            for first in [0, BAND * 9, H - BAND] {
                paint(shape, &planes, first, &mut whole);
                let mut rows = [const { 0..0 }; BAND];
                for (line, x) in [
                    (0, 0),
                    (STRIP, group * 5 + 1),
                    (2 * STRIP - 1, group * 7),
                    (BAND - 1, W - 1),
                ] {
                    let start = (first + line) * W + x;
                    rows[line] = start..start + 1;
                }
                bounded.fill(0);
                paint_band(shape, &planes, first, &rows, &mut bounded);
                for (y, row) in bounded.as_chunks::<W>().0.iter().enumerate() {
                    let expected = match y / STRIP {
                        0 => 0..group,
                        1 => group * 5..group * 8,
                        2 => 0..0,
                        _ => W - group..W,
                    };
                    for (x, &value) in row.iter().enumerate() {
                        let pixel = if expected.contains(&x) {
                            whole[y * W + x]
                        } else {
                            0
                        };
                        assert_eq!(value, pixel, "{width} first {first} x {x} y {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn both_frames_catch_up_on_each_luma_chroma_and_control_change() -> Result<()> {
        let (mut player, mut screen) = Channel::test_pair()?;
        let mut movie = Movie::default();
        movie.page.resize(W * H, 0);
        let mut buffers = [vec![0; W * H], vec![0; W * H]];
        let mut reference = vec![0; W * H];
        for (size, block) in [([1280, 720], 48 * 3), ([1920, 1080], 32 * 2)] {
            let shape = Shape::new([size[0], size[1], 0, 0]).unwrap();
            let mut frame = solid(shape, 128, 128, 128);
            let luma = shape.width * shape.height;
            let mut control = None;
            for step in 0..11 {
                // Start and finish each plane, and touch the two luma
                // rows sharing one pair of chroma samples separately.
                match step {
                    2 => frame[0] = 16,
                    3 => frame[luma - 1] = 235,
                    4 => frame[luma] = 29,
                    5 => frame[luma + luma / 4 - 1] = 172,
                    6 => frame[luma + luma / 4] = 200,
                    7 => frame[shape.bytes() - 1] = 55,
                    8 | 9 => {
                        let marker = W * BAND + W - 1;
                        movie
                            .changes
                            .controls(std::slice::from_ref(&(marker..marker + 1)));
                        control = (step == 8).then_some(marker);
                        movie.page[marker] = if step == 8 { 0xffe0_2060 } else { 0 };
                        coverage(&movie.page, &mut movie.coverage);
                    }
                    _ => (),
                }
                player.send(Some((shape, &frame)))?;
                movie.receive(&mut screen)?;
                assert!(player.ready()?);
                paint(shape, &frame, 0, &mut reference);
                if let Some(at) = control {
                    reference[at] = 0xffe0_2060;
                }
                let slot = usize::from(movie.second);
                let mut pixels = 0;
                movie.draw(shape, |start, source| {
                    pixels += source.len();
                    buffers[slot][start..start + source.len()].copy_from_slice(source);
                    Ok(())
                })?;
                assert!(buffers[slot] == reference, "{size:?} step {step}");
                let expected = match step {
                    0 | 1 => W * H,
                    2 => block,
                    3..=7 => 2 * block,
                    8 => block + 1,
                    _ => 1,
                };
                assert_eq!(pixels, expected, "{size:?} step {step}");
                movie.presented();
            }
        }
        Ok(())
    }

    #[test]
    fn the_hidden_frame_takes_the_movie_and_the_last_finished_page() -> Result<()> {
        // An unlinked sparse file supplies only the display slots.
        let path = std::env::temp_dir().join(format!("lumo-paint-{}", std::process::id()));
        let file = File::options()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)?;
        fs::remove_file(path)?;
        file.set_len(u64::from(MOVIE + 2 * FRAME))?;
        let page = Page::new(2)?;
        let sample = |offset: u32| -> Result<u32> {
            let mut bytes = [0; 4];
            file.read_exact_at(&mut bytes, u64::from(offset))?;
            Ok(u32::from_ne_bytes(bytes))
        };
        let marker = 0xffe0_2060u32;
        file.write_all_at(&marker.to_ne_bytes(), u64::from(page.offset()))?;
        let mut movie = Movie::default();
        assert_eq!(movie.prepare(&file, page, true)?, None);
        let (mut player, mut screen) = Channel::test_pair()?;
        let shape = Shape::new([32, 18, 0, 0]).unwrap();
        player.send(Some((shape, &solid(shape, 235, 128, 128))))?;
        movie.receive(&mut screen)?;
        assert!(player.ready()?);
        assert_eq!(movie.prepare(&file, page, false)?, Some(MOVIE));
        assert_eq!(sample(MOVIE)?, marker);
        assert_eq!(sample(MOVIE + 4)?, 0xffff_ffff);
        movie.presented();
        // The chip can have started drawing without completing a flip.
        file.write_all_at(&[0; 4], u64::from(page.offset()))?;
        player.send(Some((shape, &solid(shape, 16, 128, 128))))?;
        movie.receive(&mut screen)?;
        assert!(player.ready()?);
        assert_eq!(movie.prepare(&file, page, false)?, Some(MOVIE + FRAME));
        assert_eq!(sample(MOVIE + FRAME)?, marker);
        assert_eq!(sample(MOVIE + FRAME + 4)?, BLACK);
        assert_eq!(sample(MOVIE + 4)?, 0xffff_ffff);
        movie.presented();
        // A new flip while paused still repaints the controls.
        assert_eq!(movie.prepare(&file, page, true)?, Some(MOVIE));
        assert_eq!(sample(MOVIE)?, BLACK);
        assert_eq!(sample(page.offset())?, 0);
        player.send(None)?;
        movie.receive(&mut screen)?;
        assert_eq!(movie.prepare(&file, page, false)?, None);
        assert_eq!(
            (
                movie.planes.capacity(),
                movie.picture.capacity(),
                movie.page.capacity()
            ),
            (0, 0, 0)
        );
        Ok(())
    }
}
