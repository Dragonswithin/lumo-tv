// SPDX-License-Identifier: GPL-2.0-or-later
//! Drawing into ordinary memory: shapes with smooth edges, colors that let the video
//! through, and a record of what has changed.
//!
//! The canvas of the screen comes from `Canvas::new`. A smaller one holds a part of the
//! picture. `Canvas::lay` lays one that moves or fades over another, and `Canvas::put`
//! copies one that is opaque, a large one with the help of the `crew`. The pixels are in a
//! `Raster`, so that large flat areas cost little. Nothing here knows how the picture
//! reaches the screen: `Layer::update` takes the changed part of each row from
//! `take_changes`. Letters come from `text`.
use crate::area::{Area, Rows};
use crate::color::{Inks, fade, laid, over, part, with_alpha};
use crate::crew::share;
use crate::raster::{Piece, Raster};
use crate::shape::{Quarter, cover};

/// A picture in ordinary memory. It starts clear.
pub struct Canvas {
    size: Area,
    pub(crate) raster: Raster,
    pub(crate) inks: Inks,
    changes: Rows,
    /// Where the coordinates of the drawing functions begin, and the only area of the
    /// canvas that they change.
    origin: (i32, i32),
    clip: Area,
}

impl Default for Canvas {
    fn default() -> Self {
        Self::new()
    }
}

impl Canvas {
    /// A canvas of the size of the screen.
    pub fn new() -> Self {
        Self::sized(Area::SCREEN)
    }

    /// A canvas of the size of an area, which has to fit on the screen. Tests insist on
    /// that. On the TV, the rest is cut off: a mistake in an element may cost a few pixels,
    /// but not the program that keeps the TV running.
    pub fn sized(area: Area) -> Self {
        Self::from_old(None, area)
    }

    /// The same in the memory of another canvas that nobody needs any more.
    pub fn from_old(old: Option<Self>, area: Area) -> Self {
        let most = Area::SCREEN;
        let (width, height) = (area.width.min(most.width), area.height.min(most.height));
        debug_assert_eq!((width, height), (area.width, area.height));
        let size = Area::new(0, 0, width.max(0), height.max(0));
        let (raster, inks) = old.map(|old| (old.raster, old.inks)).unwrap_or_default();
        Self {
            size,
            raster: raster.renewed(size.width as usize, size.height as usize),
            inks,
            changes: Rows::none(),
            origin: (0, 0),
            clip: size,
        }
    }

    /// All pixels, row by row, for tests and for picture files.
    pub fn pixels(&self) -> Vec<u32> {
        let [width, height] = [self.size.width, self.size.height].map(|way| way as usize);
        let mut pixels = vec![0; width * height];
        for (y, row) in pixels.chunks_mut(width.max(1)).enumerate() {
            for (columns, piece) in self.raster.pieces(y, 0..width) {
                match piece {
                    Piece::Flat(0) => {}
                    Piece::Flat(color) => row[columns].fill(color),
                    Piece::Mixed(part) => row[columns].copy_from_slice(part),
                }
            }
        }
        pixels
    }

    /// What has changed since the last call.
    pub fn take_changes(&mut self) -> Rows {
        std::mem::replace(&mut self.changes, Rows::none())
    }

    /// Everything that `draw` does is moved by this much.
    pub fn moved<R>(&mut self, x: i32, y: i32, draw: impl FnOnce(&mut Self) -> R) -> R {
        let origin = self.origin;
        self.origin = (origin.0 + x, origin.1 + y);
        let result = draw(self);
        self.origin = origin;
        result
    }

    /// Everything that `draw` does outside of `area` is lost.
    pub fn within<R>(&mut self, area: Area, draw: impl FnOnce(&mut Self) -> R) -> R {
        let clip = self.clip;
        self.clip = self.visible(area);
        let result = draw(self);
        self.clip = clip;
        result
    }

    /// An area in coordinates of the whole canvas.
    pub(crate) fn placed(&self, area: Area) -> Area {
        area.moved(self.origin.0, self.origin.1)
    }

    /// The part of it that can be drawn on.
    pub(crate) fn on_canvas(&self, placed: Area) -> Area {
        placed.common(self.clip)
    }

    /// Both together: the part of an area that can be drawn on, in coordinates of the whole
    /// canvas.
    pub(crate) fn visible(&self, area: Area) -> Area {
        self.on_canvas(self.placed(area))
    }

    /// The same in coordinates of the drawing functions.
    fn seen(&self, area: Area) -> Area {
        let (x, y) = self.origin;
        self.visible(area).moved(-x, -y)
    }

    /// Make an area clear again. What is clear already does not count as changed.
    pub fn clear(&mut self, area: Area) {
        let area = self.visible(area);
        if area.is_empty() {
            return;
        }
        let columns = area.x as usize..area.right() as usize;
        for y in area.y as usize..area.bottom() as usize {
            let mut row = self.raster.row(y);
            if row.color(columns.clone()) != Some(0) {
                row.fill(columns.clone(), 0);
                self.changes.add(y, columns.clone());
            }
        }
    }

    /// Give every pixel of an area the color that `color` returns for its place.
    pub fn paint(&mut self, area: Area, color: impl Fn(i32, i32) -> u32) {
        let (seen, (left, top)) = (self.visible(area), self.origin);
        for y in seen.y..seen.bottom() {
            let columns = seen.x as usize..seen.right() as usize;
            let row = self.raster.row(y as usize).open(columns);
            for (pixel, x) in row.iter_mut().zip(seen.x..) {
                *pixel = color(x - left, y - top);
            }
        }
        self.has_changed(seen);
    }

    /// Paint a still illustration directly into the destination, one row at
    /// a time. Fill the whole slice, starting at the given x and y. Large
    /// areas share the same workers as the screen layer. A clipped piece,
    /// such as the edge of a focused card, does not wake them up.
    pub(crate) fn paint_rows(&mut self, area: Area, paint: impl Fn(i32, i32, &mut [u32]) + Sync) {
        let (seen, (left, top)) = (self.visible(area), self.origin);
        if seen.is_empty() {
            return;
        }
        let columns = seen.x as usize..seen.right() as usize;
        let rows = self
            .raster
            .rows()
            .skip(seen.y as usize)
            .take(seen.height as usize);
        let rows = (seen.y..).zip(rows);
        share((seen.width * seen.height) as usize, rows, |(y, row)| {
            paint(seen.x - left, y - top, row.renew(columns.clone()));
        });
        self.has_changed(seen);
    }

    /// Fill a box with round corners.
    pub fn rounded(&mut self, area: Area, radius: i32, color: u32) {
        // An edge that has no inside.
        self.rim(area, radius, area.width.max(area.height), color);
    }

    /// The edge of such a box, as a line of this width on its inside.
    pub fn rim(&mut self, area: Area, radius: i32, width: i32, color: u32) {
        let seen = self.seen(area);
        if seen.is_empty() {
            return;
        }
        let radius = radius.min(area.width / 2).min(area.height / 2);
        let inset = |by_x: i32, by_y: i32| {
            let (width, height) = (area.width - 2 * by_x, area.height - 2 * by_y);
            Area::new(area.x + by_x, area.y + by_y, width, height)
        };
        // Everything between the upper and the lower corners.
        for part in inset(0, radius).without(inset(width, width)) {
            self.fill(part, color);
        }
        // The rows of the corners count from the closer one of the upper and the lower edge.
        let first = (seen.y - area.y).min(area.bottom() - seen.bottom());
        let end = (seen.bottom() - area.y).min(area.bottom() - seen.y);
        let mut covers = Vec::new();
        for row in first..end.min(radius) {
            // The upper left quarter from the outside in. The other three mirror it.
            let mut outer = Quarter::new(radius, row);
            let mut inner = Quarter::new(radius - width, row - width);
            let start = outer.first;
            covers.clear();
            covers.extend((start..(area.width + 1) / 2).map_while(|column| {
                let cover = outer.cover(column) - inner.cover(column - width);
                // Behind the edge, the rest of the row is alike.
                let is_edge = !outer.is_full || !inner.is_full && row >= width;
                is_edge.then_some(cover)
            }));
            let inside = start + covers.len() as i32;
            // An odd box has a column in the middle that only counts once.
            let others = &covers[..covers.len().min((area.width / 2 - start) as usize)];
            for y in [area.y + row, area.bottom() - 1 - row] {
                self.edge(area.x + start, y, color, covers.iter());
                let x = area.right() - start - others.len() as i32;
                self.edge(x, y, color, others.iter().rev());
                if row < width {
                    let rest = Area::new(area.x + inside, y, area.width - 2 * inside, 1);
                    self.fill(rest, color);
                }
            }
        }
    }

    /// Fill a shape with a color, see `shape`. `area` must hold all of it.
    pub fn draw(&mut self, area: Area, color: u32, shape: impl Fn(f32, f32) -> f32) {
        // Nothing is worked out that nobody can see.
        let area = self.seen(area);
        let mut covers = Vec::new();
        for y in area.y..area.bottom() {
            covers.clear();
            while covers.len() < area.width as usize {
                // The middle of the pixel counts.
                let x = area.x + covers.len() as i32;
                let distance = shape(x as f32 + 0.5, y as f32 + 0.5);
                // The edge is at least that far away, so that many pixels are alike.
                let alike = 1 + (distance.abs() - 0.5) as usize;
                let end = (covers.len() + alike).min(area.width as usize);
                covers.resize(end, cover(distance));
            }
            let is_seen = |cover: &u8| *cover > 0;
            if let Some(first) = covers.iter().position(is_seen) {
                let last = covers.iter().rposition(is_seen).unwrap_or(first);
                let covers = covers[first..=last].iter();
                self.edge(area.x + first as i32, y, color, covers);
            }
        }
    }

    /// Lay a color over the pixels of a row from `x` on. Each one has its own cover, 0 to
    /// 255.
    fn edge<'a>(
        &mut self,
        x: i32,
        y: i32,
        color: u32,
        covers: impl ExactSizeIterator<Item = &'a u8>,
    ) {
        let area = self.placed(Area::new(x, y, covers.len() as i32, 1));
        let seen = self.on_canvas(area);
        if seen.is_empty() {
            return;
        }
        let columns = seen.x as usize..seen.right() as usize;
        self.changes.add(seen.y as usize, columns.clone());
        let row = self.raster.row(seen.y as usize).open(columns);
        let covers = covers.skip((seen.x - area.x) as usize);
        for (pixel, cover) in row.iter_mut().zip(covers) {
            *pixel = laid(*pixel, color, u32::from(*cover));
        }
    }

    /// Lay a color over a whole area.
    fn fill(&mut self, area: Area, color: u32) {
        let (seen, above) = (self.visible(area), color >> 24);
        if above == 0 || seen.is_empty() {
            return;
        }
        for y in seen.y as usize..seen.bottom() as usize {
            let columns = seen.x as usize..seen.right() as usize;
            let mut row = self.raster.row(y);
            if above == 255 {
                row.fill(columns, color);
            } else {
                row.change(columns, |below| over(below, color, above));
            }
        }
        self.has_changed(seen);
    }

    /// Lay another canvas over this one, with its upper left corner at `x`, `y`. `presence`
    /// is how much of it is there: all with 1, and nothing with 0.
    pub fn lay(&mut self, x: i32, y: i32, other: &Self, presence: f32) {
        let presence = (presence * 255.0) as u32;
        let area = other.size.moved(x, y);
        let (area, seen) = (self.placed(area), self.visible(area));
        if seen.is_empty() || presence == 0 {
            return;
        }
        let first = (seen.x - area.x) as usize;
        let columns = seen.x as usize..seen.right() as usize;
        let here = |column: usize| column - first + columns.start;
        let rows = (0..).zip(self.raster.rows());
        let rows = rows.skip(seen.y as usize).take(seen.height as usize);
        let picture = &other.raster;
        share((seen.width * seen.height) as usize, rows, |(y, mut row)| {
            // Most of the time there is nothing below.
            let is_clear = row.color(columns.clone()) == Some(0);
            let theirs = first..first + columns.len();
            for (place, piece) in picture.pieces((y - area.y) as usize, theirs) {
                let place = here(place.start)..here(place.end);
                match piece {
                    Piece::Flat(color) => match part(color >> 24, presence) {
                        0 => {}
                        255 => row.fill(place, color),
                        above if is_clear => row.fill(place, with_alpha(color, above)),
                        above => row.change(place, |below| over(below, color, above)),
                    },
                    Piece::Mixed(from) if is_clear => {
                        fade(row.again().renew(place), from, presence);
                    }
                    Piece::Mixed(from) => {
                        // Neighbors are often alike. Clear over clear stays so.
                        let (mut last, mut new) = ([0; 2], 0);
                        for (to, from) in row.again().open(place).iter_mut().zip(from) {
                            if [*to, *from] != last {
                                last = [*to, *from];
                                new = laid(*to, *from, presence);
                            }
                            *to = new;
                        }
                    }
                }
            }
        });
        self.has_changed(seen);
    }

    /// Copy another canvas that has no clear or dark glass in it, with its upper left corner
    /// at `x`, `y`. What is flat in it stays flat, so that whatever is drawn over it costs
    /// little.
    pub(crate) fn put(&mut self, x: i32, y: i32, other: &Self) {
        let area = self.placed(other.size.moved(x, y));
        let seen = self.on_canvas(area);
        if seen.is_empty() {
            return;
        }
        let first = (seen.x - area.x) as usize;
        let start = seen.x as usize;
        let rows = (0..).zip(self.raster.rows());
        let rows = rows.skip(seen.y as usize).take(seen.height as usize);
        share((seen.width * seen.height) as usize, rows, |(y, mut row)| {
            let theirs = first..first + seen.width as usize;
            for (place, piece) in other.raster.pieces((y - area.y) as usize, theirs) {
                let place = place.start - first + start..place.end - first + start;
                match piece {
                    Piece::Flat(color) => row.fill(place, color),
                    Piece::Mixed(from) => row.again().renew(place).copy_from_slice(from),
                }
            }
        });
        self.has_changed(seen);
    }

    /// Remember that something is new in an area, in coordinates of the whole canvas.
    pub(crate) fn has_changed(&mut self, area: Area) {
        for y in area.y..area.bottom() {
            let columns = area.x as usize..area.right() as usize;
            self.changes.add(y as usize, columns);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HEIGHT, WIDTH};

    const RED: u32 = 0xffff_0000;

    /// The slow and plain way to the edge of a box with round corners.
    fn plain(area: Area, radius: f32, width: f32) -> impl Fn(f32, f32) -> f32 {
        let [half_width, half_height] = [area.width, area.height].map(|v| v as f32 / 2.0);
        let (x0, y0) = (area.x as f32 + half_width, area.y as f32 + half_height);
        move |x, y| {
            let distance = |inset: f32| {
                let radius = (radius - inset).max(0.0);
                let across = (x - x0).abs() - half_width + inset + radius;
                let down = (y - y0).abs() - half_height + inset + radius;
                let round = (across.max(0.0).powi(2) + down.max(0.0).powi(2)).sqrt();
                round + across.max(down).min(0.0) - radius
            };
            distance(0.0).max(-distance(width))
        }
    }

    #[test]
    fn boxes_and_rims_have_the_right_form() {
        for (width, height, radius, line) in [
            (300, 90, 24, 300),
            (300, 90, 24, 3),
            (31, 33, 15, 5),
            (32, 32, 16, 32),
            (33, 150, 16, 33),
            (20, 3, 0, 20),
            (21, 21, 4, 6),
            (1, 1, 0, 1),
        ] {
            let area = Area::new(41, 30, width, height);
            let (mut fast, mut slow) = (Canvas::new(), Canvas::new());
            fast.rim(area, radius, line, RED);
            slow.draw(area, RED, plain(area, radius as f32, line as f32));
            for (i, (a, b)) in fast.pixels().iter().zip(slow.pixels()).enumerate() {
                let [a, b] = [a >> 24, b >> 24];
                let place = (i % WIDTH, i / WIDTH);
                assert!(
                    a.abs_diff(b) <= 2,
                    "{place:?} {a} {b} {width} {height} {radius}"
                );
            }
        }
    }

    #[test]
    fn a_translucent_box_covers_no_pixel_twice() {
        for (width, height) in [(30, 30), (31, 31), (7, 40), (40, 7)] {
            let mut canvas = Canvas::new();
            canvas.rounded(Area::new(5, 5, width, height), 9, 0x8000_0000);
            let pixels = canvas.pixels();
            assert!(pixels.iter().all(|pixel| pixel >> 24 <= 0x80));
            assert_eq!(pixels[(5 + height as usize / 2) * WIDTH + 8], 0x8000_0000);
        }
    }

    #[test]
    fn what_is_clear_already_does_not_change() {
        let mut canvas = Canvas::new();
        canvas.rounded(Area::new(100, 100, 50, 50), 9, RED);
        canvas.take_changes();
        canvas.clear(Area::new(200, 100, 50, 50));
        assert!(canvas.take_changes().is_empty());
        canvas.clear(Area::new(90, 90, 70, 70));
        assert!(canvas.pixels().iter().all(|pixel| *pixel == 0));
        assert_eq!(canvas.take_changes().each().count(), 50);
        canvas.clear(Area::SCREEN);
        assert!(canvas.take_changes().is_empty());
    }

    #[test]
    fn only_what_was_drawn_counts_as_changed() {
        let mut canvas = Canvas::new();
        assert!(canvas.take_changes().is_empty());
        canvas.rounded(Area::new(10, 20, 30, 2), 0, RED);
        canvas.rounded(Area::new(50, 21, 5, 2), 0, RED);
        let changes = canvas.take_changes();
        let rows: Vec<_> = changes.each().collect();
        assert_eq!(rows, [(20, 10..40), (21, 10..55), (22, 50..55)]);
        assert!(canvas.take_changes().is_empty());
        let mut all = Rows::all();
        all.join(&changes);
        assert_eq!(all.each().count(), HEIGHT);
    }

    #[test]
    fn whole_rows_and_individual_pixels_agree_at_a_clip() {
        let draw = |rows| {
            let mut canvas = Canvas::new();
            canvas.rounded(Area::SCREEN, 0, RED);
            canvas.take_changes();
            // Both ends split raster blocks. The large clip also exercises
            // the worker path, with a second, small clip on top.
            for clip in [Area::new(15, 91, 1476, 530), Area::new(45, 301, 5, 17)] {
                canvas.within(clip, |canvas| {
                    canvas.moved(12, 50, |canvas| {
                        let color = |x: i32, y: i32| 0xff00_0000 | (x as u32) << 12 | y as u32;
                        if rows {
                            canvas.paint_rows(Area::SCREEN, |left, y, row| {
                                for (x, pixel) in (left..).zip(row) {
                                    *pixel = color(x, y);
                                }
                            });
                        } else {
                            canvas.paint(Area::SCREEN, color);
                        }
                    });
                });
            }
            (
                canvas.pixels(),
                canvas.take_changes().each().collect::<Vec<_>>(),
            )
        };
        assert!(draw(true) == draw(false));
    }

    #[test]
    fn nothing_is_drawn_outside_of_the_clip_or_the_screen() {
        let mut canvas = Canvas::new();
        let big = Area::new(-50, -50, 5000, 5000);
        canvas.within(Area::new(1900, 1070, 100, 100), |canvas| {
            canvas.moved(1910, 0, |canvas| {
                canvas.draw(big, RED, |_, _| -9000.0);
                canvas.paint(big, |x, _| x as u32);
            });
        });
        assert_eq!(
            canvas.take_changes().each().next(),
            Some((1070, 1900..1920))
        );
        let row = &canvas.pixels()[1070 * WIDTH..];
        assert_eq!((row[1912], row[1899]), (2, 0));
        assert_eq!((canvas.origin, canvas.clip), ((0, 0), Area::SCREEN));
    }

    #[test]
    fn a_copy_is_as_good_as_the_drawing_and_as_flat() {
        let area = Area::new(0, 0, 640, 400);
        let draw = |canvas: &mut Canvas| {
            canvas.rounded(area, 0, 0xff10_2030);
            canvas.rounded(Area::new(30, 20, 500, 300), 28, RED);
            canvas.paint(Area::new(200, 90, 100, 60), |x, y| {
                0xff00_0000 | (x * y) as u32
            });
        };
        let mut picture = Canvas::sized(area);
        draw(&mut picture);
        // The large one goes to the workers.
        let clips = [Area::SCREEN, Area::new(301, 117, 87, 210)];
        for (x, y) in [(0, 0), (160, 33), (247, 500), (-37, -8), (1500, 900)] {
            for clip in clips {
                let [mut drawn, mut copied] = [(); 2].map(|()| {
                    let mut canvas = Canvas::new();
                    canvas.rounded(Area::SCREEN, 0, 0xffff_ffff);
                    canvas.take_changes();
                    canvas
                });
                drawn.within(clip, |canvas| canvas.moved(x, y, draw));
                copied.within(clip, |canvas| canvas.put(x, y, &picture));
                assert!(drawn.pixels() == copied.pixels(), "{x} {y} {clip:?}");
                let [drawn, copied] = [drawn, copied].map(|mut canvas| canvas.take_changes());
                assert!(drawn.each().eq(copied.each()));
            }
        }
        let mut canvas = Canvas::new();
        canvas.put(160, 0, &picture);
        assert_eq!(canvas.raster.row(200).color(192..352), Some(RED));
        assert_eq!(canvas.raster.row(110).color(352..608), None);
        assert_eq!(canvas.raster.row(110).color(464..608), Some(RED));
    }

    #[test]
    fn a_canvas_can_be_laid_over_another() {
        let mut small = Canvas::sized(Area::new(7, 7, 40, 30));
        small.rounded(Area::new(0, 0, 40, 30), 9, 0xc012_3456);
        let mut canvas = Canvas::new();
        let at = |canvas: &Canvas, x: usize, y: usize| canvas.pixels()[y * WIDTH + x];
        // Over nothing it stays as it is, or gets fainter.
        canvas.lay(100, 50, &small, 1.0);
        canvas.lay(200, 50, &small, 0.5);
        assert_eq!(
            [at(&canvas, 100, 50), at(&canvas, 120, 60)],
            [0, 0xc012_3456]
        );
        assert_eq!(at(&canvas, 220, 60), 0x6012_3456);
        let changes = canvas.take_changes();
        assert!(changes.each().map(|(y, _)| y).eq(50..80));
        // What is below shines through, and nothing is left of what is not there.
        canvas.rounded(Area::new(300, 50, 40, 30), 0, 0xffff_ffff);
        canvas.lay(300, 50, &small, 0.0);
        assert_eq!(at(&canvas, 320, 60), 0xffff_ffff);
        canvas.lay(300, 50, &small, 1.0);
        assert_eq!(at(&canvas, 300, 50), 0xffff_ffff);
        assert_eq!(at(&canvas, 320, 60), over(0xffff_ffff, 0xff12_3456, 0xc0));
        // Over the lower right corner, the rest gets lost.
        canvas.lay(1900, 1070, &small, 1.0);
        assert_eq!(at(&canvas, 1919, 1079), 0xc012_3456);
        canvas.lay(-30, -20, &small, 1.0);
        assert_eq!([at(&canvas, 0, 0), at(&canvas, 10, 0)], [0xc012_3456, 0]);
    }
}
