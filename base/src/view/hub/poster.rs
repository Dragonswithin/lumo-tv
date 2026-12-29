// SPDX-License-Identifier: GPL-2.0-or-later
//! The poster of the row with the focus beside a list of Lumo Player, and how a picture of Player gets
//! to the screen at all. `song` shows the cover of an album with the same `paint`, and `photo` one on the
//! whole screen.
//!
//! Only a page with at least one row that names a picture has the room for posters. There the title
//! stands below them, at the same place for every row. A row without a picture shows the usual sign.
//!
//! Player has made the size, so nothing has to be scaled here. It takes no longer to mix a point with
//! the ground than to copy it from a second canvas, so no such canvas is kept.
use super::soft::Soft;
use super::{Hub, grid};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::color::{mix, with_alpha};
use crate::view::style::{INK, MINT, faded};
use lumo_line::player::art::{Art, MOST};
use std::sync::Arc;
use std::time::Instant;

/// The room for the largest picture. Smaller ones stand on its lower edge, at the left.
pub(super) const ROOM: Area = Area::new(848, 176, MOST[0] as i32, MOST[1] as i32);
const CORNER: f32 = 18.0;

#[derive(Clone, Debug, Default, PartialEq)]
enum Shown {
    /// The picture is still on its way.
    #[default]
    Nothing,
    /// There is no picture.
    Sign,
    Picture(Arc<Art>),
}

impl Shown {
    fn read(hub: &Hub) -> Self {
        match &hub.art {
            Some(art) if !art.is_none() => Self::Picture(art.clone()),
            None if hub.item().is_some_and(|row| !row.art.is_empty()) => Self::Nothing,
            _ => Self::Sign,
        }
    }
}

/// Whether the page has room for posters.
pub(super) fn has_room(hub: &Hub) -> bool {
    hub.name.starts_with("player.") && hub.page.rows.iter().any(|row| !row.art.is_empty())
}

pub(super) struct Poster {
    due: Shown,
    shown: Soft<Shown>,
}

impl Poster {
    pub fn new(hub: &Hub) -> Self {
        let due = Shown::read(hub);
        Self {
            shown: Soft::new(due.clone()),
            due,
        }
    }

    pub fn turn_to(&mut self, hub: &Hub) {
        self.due = Shown::read(hub);
    }

    /// Returns whether it looks different now.
    pub fn follow(&mut self, rests: bool, now: Instant) -> bool {
        if self.shown.value == Shown::Nothing && self.due != Shown::Nothing {
            self.shown.vanish();
        }
        self.shown.follow(&self.due, rests, now)
    }

    pub fn moves(&self, now: Instant) -> bool {
        self.shown.moves(now)
    }

    pub fn draw(&self, canvas: &mut Canvas) {
        if canvas.visible(ROOM).is_empty() {
            return;
        }
        match &self.shown.value {
            Shown::Nothing => {}
            Shown::Sign => canvas.moved(ROOM.x + 46, ROOM.bottom() - 46, |canvas| {
                grid(canvas, faded(MINT, self.shown.presence), 18);
            }),
            Shown::Picture(art) => paint(canvas, ROOM.x, ROOM.bottom(), art, self.shown.presence),
        }
    }
}

/// Where a picture is that stands on `bottom`.
pub(super) fn place(x: i32, bottom: i32, art: &Art) -> Area {
    let [width, height] = art.size.map(i32::from);
    Area::new(x, bottom - height, width, height)
}

/// The colors of a row from this point on.
fn colors(art: &Art, x: i32, y: i32) -> &[[u8; 3]] {
    let first = 3 * (y as usize * usize::from(art.size[0]) + x as usize);
    art.colors[first..].as_chunks().0
}

/// A picture as it is, at its place on the screen.
pub(super) fn copy(canvas: &mut Canvas, area: Area, art: &Art) {
    canvas.paint_rows(area, |x, y, row| {
        for (to, [red, green, blue]) in row.iter_mut().zip(colors(art, x - area.x, y - area.y)) {
            *to = u32::from_be_bytes([255, *red, *green, *blue]);
        }
    });
}

/// A picture with round corners on the ground of the page. `presence` is how much of it is there,
/// 0 to 1.
pub(super) fn paint(canvas: &mut Canvas, x: i32, bottom: i32, art: &Art, presence: f32) {
    let area = place(x, bottom, art);
    let size = art.size.map(f32::from);
    // How far the middle of a point is outside of the box between the middles of the corners.
    let outside = |at: i32, size: f32| {
        let at = at as f32 + 0.5;
        (CORNER - at).max(at - size + CORNER).max(0.0)
    };
    let share = (presence * 256.0) as u32;
    canvas.paint_rows(area, |x, y, row| {
        let (x, y) = (x - area.x, y - area.y);
        for (to, [red, green, blue]) in row.iter_mut().zip(colors(art, x, y)) {
            let color = u32::from_be_bytes([0, *red, *green, *blue]);
            *to = with_alpha(mix(INK, color, share), 255);
        }
        let below = outside(y, size[1]);
        if below > 0.0 {
            for (to, x) in row.iter_mut().zip(x..) {
                let far = outside(x, size[0]).hypot(below);
                let cover = (CORNER + 0.5 - far).clamp(0.0, 1.0);
                *to = with_alpha(mix(INK, *to, (cover * 256.0) as u32), 255);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_has_its_colors_and_round_corners_on_the_ground() {
        let art = Art {
            name: "a".into(),
            size: [100, 60],
            colors: [200, 100, 50].repeat(100 * 60),
        };
        let area = Area::new(40, 40, 100, 60);
        assert_eq!(place(40, 100, &art), area);
        let mut canvas = Canvas::new();
        canvas.rounded(Area::SCREEN, 0, INK);
        let point = |canvas: &Canvas, x: i32, y: i32| {
            let at = y as usize * crate::WIDTH + x as usize;
            canvas.pixels()[at]
        };
        paint(&mut canvas, 40, 100, &art, 1.0);
        assert_eq!(point(&canvas, 90, 70), 0xffc8_6432);
        for (x, y) in [(40, 40), (139, 40), (40, 99), (139, 99)] {
            assert_eq!(point(&canvas, x, y), INK);
        }
        for (x, y) in [(40, 70), (139, 70), (90, 40), (90, 99)] {
            assert_eq!(point(&canvas, x, y), 0xffc8_6432);
        }
        // A part of it is the same as in the whole.
        let whole = canvas.pixels().to_vec();
        canvas.within(Area::new(30, 30, 25, 40), |canvas| {
            canvas.rounded(Area::SCREEN, 0, INK);
            paint(canvas, 40, 100, &art, 1.0);
        });
        assert!(canvas.pixels().to_vec() == whole);
        paint(&mut canvas, 40, 100, &art, 0.0);
        assert_eq!(point(&canvas, 90, 70), INK);
    }
}
