// SPDX-License-Identifier: GPL-2.0-or-later
//! The bright shape at the focus of Watch, which glides from one place to another.
//!
//! Around a button it is full, with dark words on it. Around a picture it is only a ring. On
//! the way between them it fills or empties, so nothing jumps. The words stand still while
//! it goes over them. It fades away when the menu or the choice of the input comes, because
//! those have a bright shape of their own.
use super::super::soft::FADE;
use crate::area::Area;
use crate::canvas::Canvas;
use crate::motion::Glide;
use crate::view::style::{INK, MINT, faded, moved};
use std::time::{Duration, Instant};

const MOVE: Duration = Duration::from_millis(160);
const RING: i32 = 7;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shape {
    pub area: Area,
    pub radius: i32,
    /// How much of it is more than a ring, and how much of it is there at all, 0 to 1.
    pub filled: f32,
    pub presence: f32,
}

impl Shape {
    /// The rounded values of all glides, and back.
    fn values(self) -> [f32; 7] {
        let Area { x, y, .. } = self.area;
        let edges = [x, y, self.area.right(), self.area.bottom(), self.radius];
        let [x, y, right, bottom, radius] = edges.map(|edge| edge as f32);
        [x, y, right, bottom, radius, self.filled, self.presence]
    }

    fn new([x, y, right, bottom, radius, filled, presence]: [f32; 7]) -> Self {
        let edges = [x, y, right, bottom, radius].map(|edge| edge.round() as i32);
        let [x, y, right, bottom, radius] = edges;
        Self {
            area: Area::new(x, y, right - x, bottom - y),
            radius,
            filled,
            presence,
        }
    }

    /// What is inside of the ring, without its corners.
    fn inside(self) -> Area {
        let Self { area, radius, .. } = self;
        Area::new(
            area.x + radius,
            area.y + radius,
            area.width - 2 * radius,
            area.height - 2 * radius,
        )
    }

    /// The areas that look different after a step to another shape.
    fn changes(self, after: Self) -> Vec<Area> {
        let is = |filled, presence| {
            [self, after]
                .iter()
                .all(|shape| (shape.filled, shape.presence) == (filled, presence))
        };
        let around = self.area.around(after.area);
        if self == after {
            Vec::new()
        } else if is(1.0, 1.0) {
            moved(self.area, after.area, self.radius.max(after.radius))
        } else if is(0.0, 1.0) {
            around
                .without(self.inside().common(after.inside()))
                .collect()
        } else {
            vec![around]
        }
    }
}

pub(super) struct Bar {
    glides: [Glide; 7],
    now: Shape,
}

impl Bar {
    pub fn new(shape: Shape) -> Self {
        let values = shape.values();
        let glide = |i: usize| Glide::new(values[i], if i < 6 { MOVE } else { FADE });
        Self {
            glides: std::array::from_fn(glide),
            now: shape,
        }
    }

    /// Go on to this time on the way to a shape. Returns the areas that look different now.
    pub fn follow(&mut self, shape: Shape, now: Instant) -> Vec<Area> {
        let mut values = shape.values();
        for (value, glide) in values.iter_mut().zip(&mut self.glides) {
            *value = glide.toward(*value, now);
        }
        let before = std::mem::replace(&mut self.now, Shape::new(values));
        before.changes(self.now)
    }

    pub fn moves(&self, now: Instant) -> bool {
        self.glides.iter().any(|glide| glide.moves(now))
    }

    /// Whether a button at this place is completely behind it.
    pub fn hides(&self, area: Area, radius: i32) -> bool {
        self.now
            == Shape {
                area,
                radius,
                filled: 1.0,
                presence: 1.0,
            }
    }

    /// `words` writes what is behind the bar in the color that it gets. What is in other
    /// places is cut off.
    pub fn draw(&self, canvas: &mut Canvas, words: impl FnOnce(&mut Canvas, Area, u32)) {
        let Shape {
            area,
            radius,
            filled,
            presence,
        } = self.now;
        if presence == 0.0 || canvas.visible(area).is_empty() {
            return;
        }
        let full = filled * presence;
        canvas.rounded(area, radius, faded(MINT, full));
        if filled < 1.0 {
            canvas.rim(area, radius, RING, faded(MINT, presence));
        }
        if full > 0.0 {
            canvas.within(area, |canvas| words(canvas, area, faded(INK, full)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refresh::PICTURE;

    const BUTTON: Shape = Shape {
        area: Area::new(96, 816, 414, 110),
        radius: 28,
        filled: 1.0,
        presence: 1.0,
    };
    const CARD: Shape = Shape {
        area: Area::new(85, 569, 582, 210),
        radius: 33,
        filled: 0.0,
        presence: 1.0,
    };

    /// All shapes from one to the other, with the areas of each step.
    fn way(bar: &mut Bar, to: Shape, now: &mut Instant) -> Vec<(Shape, Vec<Area>)> {
        let mut way = Vec::new();
        loop {
            let areas = bar.follow(to, *now);
            way.push((bar.now, areas));
            let moves = bar.moves(*now);
            *now += PICTURE;
            if !moves {
                return way;
            }
        }
    }

    #[test]
    fn it_empties_on_the_way_to_a_picture_and_fills_again() {
        let (mut bar, mut now) = (Bar::new(BUTTON), Instant::now());
        let to_card = way(&mut bar, CARD, &mut now);
        assert_eq!(to_card.last().unwrap().0, CARD);
        assert_eq!(to_card.len(), 10);
        assert!(
            to_card
                .iter()
                .rev()
                .is_sorted_by_key(|(shape, _)| shape.filled)
        );
        assert!(
            to_card
                .iter()
                .rev()
                .is_sorted_by_key(|(shape, _)| shape.area.y)
        );
        let back = way(&mut bar, BUTTON, &mut now);
        assert!(back.last().unwrap().0 == BUTTON && bar.hides(BUTTON.area, 28));
        assert!(bar.follow(BUTTON, now).is_empty());
    }

    #[test]
    fn the_areas_of_a_step_have_everything_that_changes() {
        // Another button beside it, another picture beside it, and one to the other.
        let beside = |shape: Shape| Shape {
            area: shape.area.moved(438, 0),
            ..shape
        };
        let gone = Shape {
            presence: 0.0,
            ..BUTTON
        };
        let ends = [
            (BUTTON, beside(BUTTON)),
            (CARD, beside(CARD)),
            (BUTTON, CARD),
            (CARD, beside(BUTTON)),
            (BUTTON, gone),
            (gone, CARD),
        ];
        for (from, to) in ends {
            let (mut bar, mut now) = (Bar::new(from), Instant::now());
            let look = |bar: &Bar| {
                let mut canvas = Canvas::new();
                bar.draw(&mut canvas, |_, _, _| {});
                canvas.pixels()
            };
            let mut before = look(&bar);
            loop {
                let areas = bar.follow(to, now);
                let after = look(&bar);
                for (i, (old, new)) in before.iter().zip(&after).enumerate() {
                    let (x, y) = ((i % crate::WIDTH) as i32, (i / crate::WIDTH) as i32);
                    let place = Area::new(x, y, 1, 1);
                    let is_told = || areas.iter().any(|area| !area.common(place).is_empty());
                    assert!(old == new || is_told(), "{from:?} {to:?}: {x} {y}");
                }
                before = after;
                if !bar.moves(now) {
                    break;
                }
                now += PICTURE;
            }
        }
    }
}
