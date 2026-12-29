// SPDX-License-Identifier: GPL-2.0-or-later
//! The menu: a panel at the left that shows one page at a time.
//!
//! If the page wants its row `alone`, there is no panel, but the bar of the focus is a dark
//! strip low in the picture.
//!
//! Over the picture of an input, each page and each such strip is a floor of its own and
//! moves with the whole screen, see `View::next_floor`. Over a page of the Hub, which stays
//! where it is, the panel comes from the left edge of the screen and goes back there. A page
//! below then comes from the right like a card, over the page above it, and goes back to the
//! right. The bar leaves the list and becomes the strip, while the panel goes. All movements
//! turn around wherever they are.
//!
//! The panel is dark glass. The picture of an input shines through it a little. A page of
//! the Hub does not, see `over`.
use super::page::Page;
use super::part::{Element, Step};
use super::sheet::{PANEL, Sheet};
use super::style::{INK, RIM, SAFE, THICK_GLASS, faded};
use crate::HEIGHT;
use crate::area::Area;
use crate::canvas::Canvas;
use crate::motion::Glide;
use std::time::{Duration, Instant};

const RADIUS: i32 = 36;
/// The panel without its rim.
const INSIDE: Area = Area::new(PANEL.x + 2, PANEL.y + 2, PANEL.width - 4, PANEL.height - 4);
/// Where the row is that is alone: low, so that the middle of the picture is free.
const STRIP: Area = Area::new(340, SAFE.bottom() - 120, 1240, 120);
const TURN: Duration = Duration::from_millis(240);
const LEAVE: Duration = Duration::from_millis(220);

/// The Hub has pages of its own that look like this one: the same panel, letters, bar and
/// help as Settings. The page has the color of the glass already. `bar` is how much of the
/// bar is there, 0 to 1.
pub(super) fn still(canvas: &mut Canvas, sheet: &Sheet, bar: f32) {
    canvas.rim(PANEL, RADIUS, 2, RIM);
    canvas.within(INSIDE, |canvas| sheet.draw(canvas, 1.0, Some(bar)));
}

/// Draw a `page` that fills the screen, and then the ground for the menu, whose panel is at
/// `panel` now. Letters and pictures that shine through the glass only disturb those of the
/// menu, and the TV would need longer for them than one picture of a movement may take. So
/// below the panel there is only the color of the glass.
pub(super) fn over(canvas: &mut Canvas, panel: Area, page: impl Fn(&mut Canvas)) {
    if panel.is_empty() {
        return page(canvas);
    }
    // Outside of the round corners the page is there.
    let sides = [panel.x, panel.right() - RADIUS];
    let ends = [panel.y, panel.bottom() - RADIUS];
    let corners = sides.map(|x| ends.map(|y| Area::new(x, y, RADIUS, RADIUS)));
    let beside = Area::SCREEN.without(panel);
    for area in beside.chain(corners.into_iter().flatten()) {
        if !canvas.visible(area).is_empty() {
            canvas.within(area, &page);
        }
    }
    canvas.rounded(panel, RADIUS, INK);
}

pub struct Menu {
    sheet: Sheet,
    /// The page on the other side while one page goes over into another.
    other: Option<Sheet>,
    /// How far the lower one of both has come, 0 to 1, and whether `sheet` is the lower one.
    turn: Glide,
    turned: f32,
    is_lower: bool,
    /// How far the bar has left the list, 0 to 1.
    leave: Glide,
    alone: f32,
}

impl Menu {
    /// See `Page::floor`.
    pub fn floor(&self) -> usize {
        self.sheet.floor()
    }

    /// Whether this is the page of the menu now, though its rows may have changed.
    pub fn shows(&self, page: &Page) -> bool {
        self.sheet.is(page)
    }

    fn has_panel(&self) -> bool {
        self.panel().right() > 0
    }

    fn bar(&self) -> Area {
        let (from, to) = (self.sheet.bar(), STRIP);
        let way = |from: i32, to: i32| from + ((to - from) as f32 * self.alone).round() as i32;
        Area::new(
            way(from.x, to.x),
            way(from.y, to.y),
            way(from.width, to.width),
            way(from.height, to.height),
        )
    }

    /// Begin the way to another page, or turn around on the way.
    fn turn_to(&mut self, page: &Page) {
        let (new, is_lower) = match self.other.take() {
            Some(other) if other.is(page) => (other, !self.is_lower),
            _ => {
                let is_lower = page.depth >= self.sheet.depth();
                self.turn = Glide::new(if is_lower { 0.0 } else { 1.0 }, TURN);
                (Sheet::new(page), is_lower)
            }
        };
        self.is_lower = is_lower;
        self.other = Some(std::mem::replace(&mut self.sheet, new));
    }
}

impl Element for Menu {
    type State = Page;
    const FADES: bool = false;

    fn new(page: &Page, _: Instant) -> Self {
        let alone = if page.alone { 1.0 } else { 0.0 };
        Self {
            sheet: Sheet::new(page),
            other: None,
            turn: Glide::new(0.0, TURN),
            turned: 0.0,
            is_lower: false,
            leave: Glide::new(alone, LEAVE),
            alone,
        }
    }

    fn follow(&mut self, page: Option<&Page>, now: Instant) -> Step {
        // What goes away stays as it is.
        let Some(page) = page else {
            return Step::default();
        };
        let (bar, panel) = (self.bar(), self.panel());
        let is_new = !self.sheet.is(page);
        if is_new {
            self.turn_to(page);
        }
        let changed = self.sheet.follow(page, now);
        let turns = self.other.is_some();
        if turns {
            let target = if self.is_lower { 1.0 } else { 0.0 };
            self.turned = self.turn.toward(target, now);
            if !self.turn.moves(now) {
                self.other = None;
            }
        }
        let before = self.alone;
        let target = if page.alone { 1.0 } else { 0.0 };
        self.alone = self.leave.toward(target, now);
        let left = self.alone != before;
        let mut again = Vec::new();
        if left {
            again.push(panel.around(self.panel()));
        } else if turns {
            again.push(INSIDE);
        } else if self.has_panel() {
            again = changed.areas;
        }
        if left || self.alone > 0.0 && (is_new || changed.bar) {
            again.push(bar.around(self.bar()));
        }
        let moves = [&self.turn, &self.leave]
            .iter()
            .any(|glide| glide.moves(now));
        Step {
            again,
            next: (moves || self.sheet.moves(now)).then_some(now),
        }
    }

    fn area(&self) -> Area {
        let panel = self.panel().common(Area::SCREEN);
        if self.alone > 0.0 {
            panel.around(self.bar())
        } else {
            panel
        }
    }

    /// Where the panel is while the bar leaves it. It is gone before the bar has arrived,
    /// and comes back when the bar is close.
    fn panel(&self) -> Area {
        let gone = (1.6 * self.alone).min(1.0);
        PANEL.moved((-gone * PANEL.right() as f32) as i32, 0)
    }

    fn way(&self) -> (i32, i32) {
        // A little farther, so that the slow end of the way is behind the edge.
        if self.has_panel() {
            (-self.area().right() - 120, 0)
        } else {
            (0, HEIGHT as i32 - STRIP.y + 60)
        }
    }

    fn draw(&self, canvas: &mut Canvas) {
        if self.has_panel() {
            canvas.moved(self.panel().x - PANEL.x, 0, |canvas| {
                canvas.rounded(PANEL, RADIUS, THICK_GLASS);
                canvas.rim(PANEL, RADIUS, 2, RIM);
                canvas.within(INSIDE, |canvas| self.draw_pages(canvas));
            });
        }
        if self.alone > 0.0 {
            self.sheet.draw_bar(canvas, self.bar(), self.alone, 1.0);
        }
    }
}

impl Menu {
    fn draw_pages(&self, canvas: &mut Canvas) {
        let draw = |sheet: &Sheet, canvas: &mut Canvas, shown: f32| {
            let alone = self.alone > 0.0 && std::ptr::eq(sheet, &self.sheet);
            sheet.draw(canvas, shown, (!alone).then_some(1.0));
        };
        let Some(other) = &self.other else {
            return draw(&self.sheet, canvas, 1.0);
        };
        let (upper, lower) = if self.is_lower {
            (other, &self.sheet)
        } else {
            (&self.sheet, other)
        };
        let gone = ((1.0 - self.turned) * INSIDE.width as f32).round() as i32;
        let edge = INSIDE.x + gone;
        // The upper page moves a third of the way and fades.
        let left = Area::new(INSIDE.x, INSIDE.y, gone, INSIDE.height);
        canvas.within(left, |canvas| {
            let shift = -(self.turned * INSIDE.width as f32 / 3.0) as i32;
            let shown = 1.0 - 0.8 * self.turned;
            canvas.moved(shift, 0, |canvas| draw(upper, canvas, shown));
        });
        let right = Area::new(edge, INSIDE.y, INSIDE.right() - edge, INSIDE.height);
        canvas.within(right, |canvas| {
            canvas.moved(gone, 0, |canvas| draw(lower, canvas, 1.0));
        });
        // The edge of the lower page, like the one of the panel.
        let line = Area::new(edge, INSIDE.y, 2, INSIDE.height);
        canvas.rounded(line, 0, faded(RIM, 1.0 - self.turned));
    }
}
