// SPDX-License-Identifier: GPL-2.0-or-later
//! An illustration that is drawn once and then only copied.
//!
//! To work out the landscape of Watch takes the TV 50 ms with all processors, and each of
//! its cards 24 ms. That is more than the time between two pictures of the panel. A copy
//! takes about one. Nothing here is transparent. Where a picture has a single color, like a
//! button, the copy costs nearly nothing, see `Canvas::put`.
use crate::area::Area;
use crate::canvas::Canvas;
use crate::view::part::blocks;

pub(super) struct Picture {
    /// Its place on the screen, and the one of the canvas around it.
    area: Area,
    around: Area,
    canvas: Canvas,
}

impl Picture {
    /// Keep what `draw` puts into an area. It has to fill all of it.
    pub fn new(area: Area, draw: impl FnOnce(&mut Canvas)) -> Self {
        // The blocks of the picture have to be the ones of the screen.
        let around = blocks(area);
        let mut canvas = Canvas::sized(around);
        canvas.moved(-around.x, -around.y, |canvas| canvas.within(area, draw));
        debug_assert_eq!(
            canvas.pixels().iter().filter(|p| **p >> 24 == 255).count() as i32,
            area.width * area.height,
        );
        Self {
            area,
            around,
            canvas,
        }
    }

    pub fn area(&self) -> Area {
        self.area
    }

    pub fn draw(&self, canvas: &mut Canvas) {
        let Area { x, y, .. } = self.around;
        canvas.within(self.area, |canvas| canvas.put(x, y, &self.canvas));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_of_it_is_the_same_as_in_the_whole() {
        let area = Area::new(301, 77, 90, 41);
        let draw = |canvas: &mut Canvas| {
            canvas.paint(area, |x, y| 0xff00_0000 | (x * 7 + y * 1000) as u32);
            canvas.rounded(Area::new(310, 90, 60, 20), 8, 0xff12_3456);
        };
        let (mut direct, mut copied) = (Canvas::new(), Canvas::new());
        let picture = Picture::new(area, draw);
        let part = Area::new(320, 60, 33, 40);
        direct.within(part, draw);
        copied.within(part, |canvas| picture.draw(canvas));
        assert!(direct.pixels() == copied.pixels());
        // Nothing of what was there before is left.
        copied.rounded(Area::SCREEN, 0, 0xffff_ffff);
        direct.rounded(Area::SCREEN, 0, 0xffff_ffff);
        draw(&mut direct);
        picture.draw(&mut copied);
        assert!(direct.pixels() == copied.pixels());
    }
}
