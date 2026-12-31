// SPDX-License-Identifier: GPL-2.0-or-later
//! Hit testing uses the geometry of the last frame accepted by the layer.
//! Store only positions and visit numbers. Never retain titles or field data.
use super::{Area, Canvas, Scene, View};
use crate::input::Card;
use crate::shape::{convex, line};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Input(Card),
    Menu(usize, Option<usize>, u64),
    Row(u64, usize),
    Media(u64),
}

pub(crate) type Targets = Vec<(Area, Target)>;

#[derive(Default)]
pub(super) struct Cursor {
    pub position: Option<(i32, i32)>,
    painted: Option<(i32, i32)>,
}

impl Cursor {
    pub(super) fn bounds((x, y): (i32, i32)) -> Area {
        Area::new(x - 4, y - 4, 42, 50)
    }

    pub fn update(&mut self, areas: &mut Vec<Area>) {
        if self.position != self.painted {
            areas.extend(
                [self.painted, self.position]
                    .into_iter()
                    .flatten()
                    .map(Self::bounds),
            );
            self.painted = self.position;
        }
    }

    pub fn draw(&self, canvas: &mut Canvas) {
        let Some(p) = self.position else { return };
        let area = Self::bounds(p);
        if canvas.visible(area).is_empty() {
            return;
        }
        let (x, y) = (p.0 as f32, p.1 as f32);
        let tip = convex([(x, y), (x + 31., y + 24.), (x + 14., y + 26.), (x, y + 37.)]);
        let stem = line((x + 12., y + 21.), (x + 22., y + 40.), 8.);
        let shape = |x, y| tip(x, y).min(stem(x, y));
        canvas.draw(area, 0xff09141e, |x, y| shape(x, y) - 2.5);
        canvas.draw(area, 0xfff4fffa, shape);
    }
}

impl View {
    pub(crate) fn cursor(&mut self, at: Option<(i32, i32)>) {
        self.cursor.position = at;
    }

    pub(crate) fn targets(&self, scene: &Scene, out: &mut Targets) {
        out.clear();
        if scene.pin.is_some() || self.board.is_visible() || self.turn.is_some() {
            return;
        }
        if let Some(choice) = self.choice.shown() {
            if scene.choice.is_some() && self.choice.at_rest() {
                choice.targets(out);
            }
        } else if let Some(menu) = self.menu.shown() {
            if let Some(page) = &scene.page
                && self.menu.at_rest()
                && menu.shows(page)
            {
                menu.targets(out);
            }
        } else if scene.page.is_none() && scene.choice.is_none() && self.hub_uncovered() {
            self.hub.targets(out);
        }
    }
}
