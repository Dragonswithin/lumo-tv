// SPDX-License-Identifier: GPL-2.0-or-later
//! Parts of the screen, in whole pixels: a rectangle, and the changed part of each row.
use crate::{HEIGHT, WIDTH};
use std::ops::Range;

/// A rectangle in whole pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    pub const SCREEN: Self = Self::new(0, 0, WIDTH as i32, HEIGHT as i32);

    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The first column to the right of the area.
    pub const fn right(self) -> i32 {
        self.x + self.width
    }

    /// The first row below the area.
    pub const fn bottom(self) -> i32 {
        self.y + self.height
    }

    pub fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    pub fn moved(self, x: i32, y: i32) -> Self {
        Self::new(self.x + x, self.y + y, self.width, self.height)
    }

    /// The part that both areas have. It is empty if there is none.
    pub fn common(self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let width = self.right().min(other.right()) - x;
        let height = self.bottom().min(other.bottom()) - y;
        Self::new(x, y, width.max(0), height.max(0))
    }

    /// What is left of the area without `hole`: the parts above and below it, on its left
    /// and on its right, as far as there are any.
    pub fn without(self, hole: Self) -> impl Iterator<Item = Self> {
        let hole = self.common(hole);
        let part = |x: i32, y: i32, right: i32, bottom: i32| Self::new(x, y, right - x, bottom - y);
        let (right, bottom) = (self.right(), self.bottom());
        let parts = if hole.is_empty() {
            [self, Self::default(), Self::default(), Self::default()]
        } else {
            [
                part(self.x, self.y, right, hole.y),
                part(self.x, hole.bottom(), right, bottom),
                part(self.x, hole.y, hole.x, hole.bottom()),
                part(hole.right(), hole.y, right, hole.bottom()),
            ]
        };
        parts.into_iter().filter(|area| !area.is_empty())
    }

    /// The smallest area around both.
    pub fn around(self, other: Self) -> Self {
        if self.is_empty() || other.is_empty() {
            return if self.is_empty() { other } else { self };
        }
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let width = self.right().max(other.right()) - x;
        Self::new(x, y, width, self.bottom().max(other.bottom()) - y)
    }
}

/// A part of the screen: in every row the columns from the first to the last pixel that
/// belongs to it.
#[derive(Clone)]
pub struct Rows(Box<[Range<u16>]>);

impl Rows {
    pub fn none() -> Self {
        Self(vec![0..0; HEIGHT].into())
    }

    pub fn all() -> Self {
        Self(vec![0..WIDTH as u16; HEIGHT].into())
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Range::is_empty)
    }

    /// How many pixels it has.
    pub fn size(&self) -> usize {
        self.0.iter().map(Range::len).sum()
    }

    /// The columns of a row.
    pub fn columns(&self, y: usize) -> Range<usize> {
        let Range { start, end } = self.0[y];
        start.into()..end.into()
    }

    /// The rows that are not empty, each with its columns.
    pub fn each(&self) -> impl Iterator<Item = (usize, Range<usize>)> {
        let rows = self.0.iter().enumerate().filter(|(_, r)| !r.is_empty());
        rows.map(|(y, _)| (y, self.columns(y)))
    }

    /// Add what `other` has.
    pub fn join(&mut self, other: &Self) {
        for (y, columns) in other.each() {
            self.add(y, columns);
        }
    }

    /// Add columns of a row.
    pub(crate) fn add(&mut self, row: usize, columns: Range<usize>) {
        let columns = columns.start as u16..columns.end as u16;
        let known = &mut self.0[row];
        *known = if Range::is_empty(known) {
            columns
        } else {
            known.start.min(columns.start)..known.end.max(columns.end)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_know_what_they_share() {
        let (a, b) = (Area::new(0, 0, 10, 10), Area::new(6, 8, 10, 10));
        assert_eq!(a.common(b), Area::new(6, 8, 4, 2));
        assert_eq!(a.around(b), Area::new(0, 0, 16, 18));
        assert!(a.common(b.moved(20, 0)).is_empty());
        assert_eq!(a.around(Area::default()), a);
    }

    #[test]
    fn a_hole_leaves_every_other_pixel_exactly_once() {
        let area = Area::new(3, 4, 9, 7);
        for hole in [
            Area::new(5, 6, 2, 3),
            Area::new(0, 6, 6, 9),
            Area::new(-9, -9, 90, 90),
            Area::new(3, 5, 9, 1),
            Area::new(40, 5, 9, 1),
            Area::default(),
        ] {
            for (x, y) in (0..400).map(|i| (i % 20, i / 20)) {
                let has = |area: Area| !area.common(Area::new(x, y, 1, 1)).is_empty();
                let parts = area.without(hole).filter(|part| has(*part));
                assert_eq!(parts.count(), usize::from(has(area) && !has(hole)));
            }
        }
    }

    #[test]
    fn rows_grow_around_what_is_added() {
        let mut rows = Rows::none();
        assert!(rows.is_empty() && !Rows::all().is_empty());
        rows.add(7, 30..40);
        rows.add(7, 10..12);
        rows.add(9, 0..1920);
        let mut others = Rows::none();
        others.add(7, 35..50);
        rows.join(&others);
        let expected = [(7, 10..50), (9, 0..1920)];
        assert!(rows.each().eq(expected));
        assert_eq!((rows.columns(7), rows.size()), (10..50, 1960));
    }
}
