// SPDX-License-Identifier: GPL-2.0-or-later
//! Shapes for `Canvas::draw`: small drawings with smooth edges.
//!
//! A shape is a function from a point to its distance from the edge of the shape, in
//! pixels: negative inside, positive outside. `f32::max` of two shapes is what both have
//! in common, and `f32::min` is both together. A distance may be too short, which only
//! costs time, but never too long. For boxes, `Canvas::rounded` is much faster. It takes
//! their corners from `Quarter`, row by row.

pub fn circle(x0: f32, y0: f32, radius: f32) -> impl Fn(f32, f32) -> f32 + Copy {
    move |x, y| length(x - x0, y - y0) - radius
}

/// The area inside of these corners, clockwise. No corner may point inwards.
pub fn convex<const N: usize>(corners: [(f32, f32); N]) -> impl Fn(f32, f32) -> f32 + Copy {
    let sides: [_; N] = std::array::from_fn(|i| {
        let ((x0, y0), (x1, y1)) = (corners[i], corners[(i + 1) % N]);
        let long = length(x1 - x0, y1 - y0);
        let (across, down) = ((y1 - y0) / long, (x0 - x1) / long);
        (across, down, x0 * across + y0 * down)
    });
    move |x, y| {
        let sides = sides.iter();
        let distances = sides.map(|(across, down, edge)| x * across + y * down - edge);
        distances.fold(f32::MIN, f32::max)
    }
}

/// A line with round ends.
pub fn line(
    (x0, y0): (f32, f32),
    (x1, y1): (f32, f32),
    width: f32,
) -> impl Fn(f32, f32) -> f32 + Copy {
    let (across, down) = (x1 - x0, y1 - y0);
    let square = (across * across + down * down).max(f32::MIN_POSITIVE);
    move |x, y| {
        let along = ((x - x0) * across + (y - y0) * down) / square;
        let along = along.clamp(0.0, 1.0);
        length(x - x0 - along * across, y - y0 - along * down) - width / 2.0
    }
}

/// The edge of a shape, as a line of this width on its inside.
pub fn outline(
    shape: impl Fn(f32, f32) -> f32 + Copy,
    width: f32,
) -> impl Fn(f32, f32) -> f32 + Copy {
    move |x, y| (shape(x, y) + width / 2.0).abs() - width / 2.0
}

fn length(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

/// A row of the upper left quarter of a circle in the square around it. The columns count
/// from the left side of the square and are asked for in their order.
pub(crate) struct Quarter {
    radius: f32,
    /// From the middle of the circle up to the middle of the row.
    up: f32,
    /// Before this one, no column has a part of the circle.
    pub first: i32,
    /// From here on, all columns are full.
    pub is_full: bool,
}

impl Quarter {
    pub fn new(radius: i32, row: i32) -> Self {
        let up = (radius - row) as f32 - 0.5;
        let radius = radius as f32;
        // A pixel counts if its middle is less than half a pixel outside.
        let reach = ((radius + 0.5) * (radius + 0.5) - up * up).max(0.0).sqrt();
        Self {
            radius,
            up,
            first: match row {
                ..0 => i32::MAX,
                _ if up < 0.0 => 0,
                _ => ((radius - 0.5 - reach) as i32).max(0),
            },
            is_full: false,
        }
    }

    /// How much of a pixel it covers, 0 to 255.
    pub fn cover(&mut self, column: i32) -> u8 {
        if self.is_full || column < self.first {
            return if self.is_full { 255 } else { 0 };
        }
        let across = self.radius - column as f32 - 0.5;
        let cover = if across < 0.0 || self.up < 0.0 {
            255
        } else {
            cover((across * across + self.up * self.up).sqrt() - self.radius)
        };
        self.is_full = cover == 255;
        cover
    }
}

/// How much of a pixel is inside, 0 to 255, if its middle is this far outside.
pub(crate) fn cover(distance: f32) -> u8 {
    ((0.5 - distance) * 255.0 + 0.5) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::area::Area;
    use crate::canvas::Canvas;

    const RED: u32 = 0xffff_0000;

    /// The sum of the alphas in whole pixels: the size of what was drawn.
    fn size(shape: impl Fn(f32, f32) -> f32) -> f32 {
        let mut canvas = Canvas::new();
        canvas.draw(Area::SCREEN, RED, shape);
        canvas
            .pixels()
            .iter()
            .map(|p| (p >> 24) as f32)
            .sum::<f32>()
            / 255.0
    }

    #[test]
    fn every_shape_has_the_right_size() {
        let pi = std::f32::consts::PI;
        for (radius, x) in [(10.0, 100.0), (47.5, 200.25), (120.0, 300.0)] {
            let expected = pi * radius * radius;
            assert!((size(circle(x, 200.0, radius)) - expected).abs() < expected * 0.004);
        }
        let ring = size(outline(circle(200.0, 200.0, 50.0), 10.0));
        assert!((ring - pi * (2500.0 - 1600.0)).abs() < 12.0, "{ring}");
        let thick = size(line((100.0, 100.0), (160.0, 180.0), 9.0));
        assert!((thick - (900.0 + pi * 4.5 * 4.5)).abs() < 5.0, "{thick}");
        // The mean of its two sides, times its width.
        let corners = [(10.0, 10.0), (50.0, 10.0), (50.0, 30.0), (10.0, 90.0)];
        assert!((size(convex(corners)) - 40.0 * (20.0 + 80.0) / 2.0).abs() < 4.0);
    }

    #[test]
    fn a_shape_is_the_same_with_and_without_long_runs() {
        let area = Area::new(40, 30, 300, 90);
        let shapes: [&dyn Fn(f32, f32) -> f32; 3] = [
            &outline(circle(180.0, 75.0, 40.0), 3.0),
            &line((50.0, 40.0), (320.5, 101.0), 9.0),
            &|x, y| circle(90.0, 70.0, 30.0)(x, y).max(-circle(104.0, 62.0, 25.0)(x, y)),
        ];
        for shape in shapes {
            let (mut fast, mut slow) = (Canvas::new(), Canvas::new());
            fast.draw(area, RED, shape);
            // A distance that is never longer than a pixel allows no run.
            slow.draw(area, RED, |x, y| shape(x, y).clamp(-1.0, 1.0));
            assert!(fast.pixels() == slow.pixels());
            assert!(fast.pixels().iter().filter(|pixel| **pixel == RED).count() > 100);
        }
    }
}
