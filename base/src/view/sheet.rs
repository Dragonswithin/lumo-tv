// SPDX-License-Identifier: GPL-2.0-or-later
//! A page of the menu on its panel: the title with the time, the list of rows and the help.
//!
//! The list scrolls so that the focus stays in the middle while there are rows on both
//! sides. An arrow at its upper or lower edge shows that there are more rows. A bright bar
//! shows the focus and glides from row to row, and to the title. For a level only a part
//! of it is bright, up to the value.
mod cache;

use super::page::{Page, Scale};
use super::row::{ALONE, BRIGHT, LISTED, Tone};
use super::style::{
    DIM, INK, MINT, QUIET, RIM, SAFE, SOFT, THICK_GLASS, WHITE, back, between, cross, faded, more,
    moved,
};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::motion::Glide;
use crate::text::{LABEL, NAME, SMALL};
use std::time::{Duration, Instant};

/// The right 60 percent of the screen stay free.
pub const PANEL: Area = Area::new(SAFE.x, SAFE.y, 672, SAFE.height);
const HEADER: i32 = 148;
const PITCH: i32 = 84;
pub(super) const SHOWN: i32 = 7;
/// From the edge of the panel to the bar and to the words.
const INSET: i32 = 14;
const WORDS: i32 = 44;
/// As wide as the bar. Beside it nothing changes but the panel.
const LIST: Area = Area::new(
    PANEL.x + INSET,
    PANEL.y + HEADER,
    PANEL.width - 2 * INSET,
    SHOWN * PITCH,
);
/// The list with the arrows at its edges: everything that changes when it scrolls.
const SCROLLED: Area = Area::new(LIST.x, LIST.y - 4, LIST.width, LIST.height + 19);
const TITLE: Area = Area::new(LIST.x, PANEL.y, LIST.width, HEADER);
/// Everything that the bar can reach: the title and the list.
const REACH: Area = Area::new(LIST.x, PANEL.y, LIST.width, HEADER + LIST.height);
/// The bar around a title alone, and around one with a second line: its upper edge and its
/// height.
const TITLE_BARS: [(i32, i32); 2] = [(PANEL.y + 35, PITCH), (PANEL.y + 24, 120)];
/// The room for words.
pub const WIDTH: i32 = PANEL.width - 2 * WORDS;
/// What the sign beside a title takes of it: the arrow back before it, or the cross.
pub const SIGN: i32 = 34;
/// Between the title and the time.
const SPACE: i32 = 32;
/// Between two lines of the help.
const LINE: i32 = 42;
pub const LINES: usize = 4;
/// The first line of the help stands on this row.
const FIRST: i32 = LIST.bottom() + 58;
const MOVE: Duration = Duration::from_millis(160);
const HELP_FADE: Duration = Duration::from_millis(110);

/// The bar: the part up to the value, and the rest. First of a row that works, then of
/// one that has no effect. Alone in the picture it is dark, so that it does not change
/// how the picture looks.
const FILL: [u32; 2] = [MINT, DIM];
const REST: [u32; 2] = [0xff4a_a98e, 0xff62_7884];
const DARK_FILL: [u32; 2] = [0xff2b_6b59, QUIET];
const RADIUS: i32 = 26;
/// The width of the line at the value of a level that is alone, and of the one at 0 in a
/// level with two directions.
const EDGE: i32 = 6;
const CENTER: i32 = 3;

/// Everything that moves, as it is now.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Now {
    /// The upper edge of the bar in the list, and how far the list has scrolled, in pixels.
    /// On the title the bar is one row above the first one.
    bar: i32,
    scrolled: i32,
    /// The bright part of the bar, from and to, 0 to 1.
    fill: [f32; 2],
    /// The knob or the mark inside of the row with the focus, whether this row works, and
    /// how much of the help is there, 0 to 1.
    knob: f32,
    works: f32,
    help: f32,
}

pub struct Sheet {
    page: Page,
    list: cache::List,
    scrolling: bool,
    /// The help on the screen, and its lines.
    help: String,
    lines: Vec<String>,
    help_area: Area,
    /// The ways to the values in `now`, in their order.
    glides: [Glide; 7],
    now: Now,
}

/// What looks different after a step in time.
#[derive(Default)]
pub struct Changes {
    /// The areas on the panel.
    pub areas: Vec<Area>,
    /// Whether the bar does, wherever it is.
    pub bar: bool,
}

/// Where the values in `now` go if the page stays as it is. The help is not a part of it.
fn targets(page: &Page) -> [f32; 6] {
    let bar = page.focus.map_or(-1, |row| row as i32) * PITCH;
    let hidden = (page.rows.len() as i32 * PITCH - LIST.height).max(0);
    let scrolled = (bar - (LIST.height - PITCH) / 2).clamp(0, hidden);
    let row = page.row();
    let scale = row.and_then(|row| row.value.scale());
    let [from, to] = scale.map_or([0.0, 1.0], |scale| scale.fill);
    let works = f32::from(u8::from(row.is_none_or(|row| row.works)));
    [bar as f32, scrolled as f32, from, to, knob(page), works]
}

fn position(y: i32, scroll: i32) -> Area {
    Area::new(LIST.x, LIST.y + y - scroll, LIST.width, PITCH)
}

/// The place of the knob in the row with the focus.
fn knob(page: &Page) -> f32 {
    let row = page.row();
    row.map_or(0.0, |row| row.value.knob())
}

fn wrapped(help: &str) -> (Vec<String>, Area) {
    let lines = SMALL.lines(help, WIDTH, LINES);
    let area = lines
        .iter()
        .zip((FIRST..).step_by(LINE as usize))
        .map(|(line, y)| SMALL.bounds(PANEL.x + WORDS, y, line))
        .fold(Area::default(), Area::around);
    (lines.into_iter().map(Into::into).collect(), area)
}

impl Sheet {
    /// A page as it is when nothing moves.
    pub fn new(page: &Page) -> Self {
        let [bar, scrolled, from, to, knob, works] = targets(page);
        let glide = |value| Glide::new(value, MOVE);
        let (lines, help_area) = wrapped(&page.help);
        Self {
            page: page.clone(),
            list: cache::List::default(),
            scrolling: false,
            help: page.help.clone(),
            lines,
            help_area,
            glides: [
                glide(bar),
                glide(scrolled),
                glide(from),
                glide(to),
                glide(knob),
                glide(works),
                Glide::new(1.0, HELP_FADE),
            ],
            now: Now {
                bar: bar as i32,
                scrolled: scrolled as i32,
                fill: [from, to],
                knob,
                works,
                help: 1.0,
            },
        }
    }

    /// Whether this is the same page, though its rows may have changed.
    pub fn is(&self, page: &Page) -> bool {
        (self.page.depth, &self.page.title) == (page.depth, &page.title)
    }

    pub fn depth(&self) -> usize {
        self.page.depth
    }

    pub fn floor(&self) -> usize {
        self.page.floor()
    }

    /// Whether a person sees the bar and the list at rest, though the slow end of their way
    /// may not be over.
    pub fn has_arrived(&self) -> bool {
        let [bar, scrolled, ..] = targets(&self.page).map(|value| value.round() as i32);
        (bar, scrolled) == (self.now.bar, self.now.scrolled)
    }

    pub fn moves(&self, now: Instant) -> bool {
        self.help != self.page.help || self.glides.iter().any(|glide| glide.moves(now))
    }

    /// Go on to this time with the present state of the page.
    pub fn follow(&mut self, page: &Page, now: Instant) -> Changes {
        let bar_before = self.seen_bar();
        let mut changes = Changes::default();
        if *page != self.page {
            self.turn_to(page, &mut changes);
        }
        let before = self.now;
        let mut values = targets(&self.page);
        for (value, glide) in values.iter_mut().zip(&mut self.glides) {
            *value = glide.toward(*value, now);
        }
        let [bar, scrolled, from, to, knob, works] = values;
        (self.now.bar, self.now.scrolled) = (bar.round() as i32, scrolled.round() as i32);
        // The help changes while the focus rests, so that nothing flickers while somebody
        // holds a key.
        let is_gone = before.help == 0.0 && self.has_arrived();
        let is_old = self.help != self.page.help;
        if is_old && is_gone {
            self.help.clone_from(&self.page.help);
            (self.lines, self.help_area) = wrapped(&self.help);
        }
        let help = if is_old && !is_gone { 0.0 } else { 1.0 };
        let help = self.glides[6].toward(help, now);
        self.now = Now {
            fill: [from, to],
            knob,
            works,
            help,
            ..self.now
        };
        if help != before.help && !self.help_area.is_empty() {
            // Replace the text only once its old masks have faded out.
            // Repaint those masks without touching unused help lines.
            changes.areas.push(self.help_area);
        }
        let scrolls = self.now.scrolled != before.scrolled;
        self.scrolling = scrolls;
        if scrolls {
            changes.areas.push(SCROLLED);
        }
        if self.now.knob != before.knob {
            // Also where the bar has not come yet.
            changes.areas.extend(self.focused());
        }
        let look = |now: Now| (now.fill, now.knob, now.works);
        changes.bar |= look(self.now) != look(before);
        let bar = self.seen_bar();
        if changes.bar || scrolls {
            changes.areas.push(bar_before.around(bar));
        } else if bar != bar_before {
            // The words stand still while the bar goes over them.
            changes.areas.extend(moved(bar_before, bar, RADIUS));
        }
        changes
    }

    /// Take over another state of the page.
    fn turn_to(&mut self, page: &Page, changes: &mut Changes) {
        if (&page.about, &page.clock) != (&self.page.about, &self.page.clock) {
            changes.areas.push(TITLE);
        }
        if page.rows.len() != self.page.rows.len() {
            changes.areas.push(SCROLLED);
        }
        if page.focus != self.page.focus {
            if self.now.knob != knob(&self.page) {
                // It is still on its way, but only the row with the focus shows that.
                changes.areas.extend(self.focused());
            }
            self.now.knob = knob(page);
            self.glides[4] = Glide::new(self.now.knob, MOVE);
        }
        changes.bar = page.row() != self.page.row();
        let rows = self.page.rows.iter().zip(&page.rows).enumerate();
        let changed = rows.filter(|(_, (old, new))| old != new);
        let areas = changed.map(|(row, _)| self.row(row).common(LIST));
        changes.areas.extend(areas.filter(|area| !area.is_empty()));
        self.list.change(&self.page, page);
        self.page.clone_from(page);
    }

    pub(super) fn targets(&self, mut mut_target: impl FnMut(Area, Option<usize>, u64)) {
        if !self.page.alone {
            let mut add = |area, row| {
                if let Some(id) = self.page.identity(row) {
                    mut_target(area, row, id)
                }
            };
            add(TITLE, None);
            for i in self.rows(LIST) {
                add(self.row(i).common(LIST), Some(i));
            }
        }
    }

    /// Where a row is on the screen.
    fn row(&self, row: usize) -> Area {
        self.at(row as i32 * PITCH)
    }

    /// The part of the row with the focus that can be seen.
    fn focused(&self) -> Option<Area> {
        self.page.focus.map(|row| self.row(row).common(LIST))
    }

    /// Where the bar is on the screen while the page is there. Above the first row it grows
    /// into the one of the title.
    pub fn bar(&self) -> Area {
        let rows = self.page.rows.len();
        if self.page.focus.is_some_and(|row| row >= rows) {
            return Area::default();
        }
        let row = self.at(self.now.bar.max(0));
        let (y, height) = TITLE_BARS[usize::from(!self.page.about.is_empty())];
        let up = -self.now.bar.min(0);
        let way = |from: i32, to: i32| from + (to - from) * up / PITCH;
        Area::new(row.x, way(row.y, y), row.width, way(row.height, height))
    }

    /// The part of the bar that can be seen. It leaves the list only for the title.
    fn seen_bar(&self) -> Area {
        let reach = if self.now.bar < 0 { REACH } else { LIST };
        self.bar().common(reach)
    }

    fn at(&self, y: i32) -> Area {
        position(y, self.now.scrolled)
    }

    /// The rows that `area` touches.
    fn rows(&self, area: Area) -> impl Iterator<Item = usize> {
        let top = area.y - LIST.y + self.now.scrolled;
        let first = (top / PITCH).max(0) as usize;
        let last = ((top + area.height + PITCH - 1) / PITCH).max(0) as usize;
        first..last.min(self.page.rows.len())
    }

    fn write(&self, canvas: &mut Canvas, tone: &Tone, row: usize, presence: f32) {
        let has_focus = Some(row) == self.page.focus;
        let (area, row) = (self.row(row), &self.page.rows[row]);
        let knob = if has_focus {
            self.now.knob
        } else {
            row.value.knob()
        };
        tone.write(canvas, area, row, knob, presence);
    }

    /// Draw the page on the panel. `presence` is how much of it is there, and `bar` how much
    /// of the bar on it, 0 to 1. Without a bar, the row with the focus is somewhere else.
    pub fn draw(&self, canvas: &mut Canvas, presence: f32, bar: Option<f32>) {
        self.write_title(canvas, false, presence);
        canvas.within(LIST, |canvas| {
            for row in self
                .rows(LIST)
                .filter(|row| bar.is_some() || Some(*row) != self.page.focus)
            {
                // Only a row on its way in or out is faint.
                let inside = self.row(row).common(LIST).height as f32 / PITCH as f32;
                let opacity = presence * inside;
                let draw = |canvas: &mut Canvas| self.write(canvas, &LISTED, row, opacity);
                let moving = Some(row) == self.page.focus && self.now.knob != knob(&self.page);
                if self.scrolling && !moving && opacity == 1.0 {
                    self.list.paint(canvas, self.row(row), row, draw);
                } else {
                    draw(canvas);
                }
            }
        });
        self.draw_arrows(canvas, presence);
        if let Some(bar) = bar {
            canvas.within(self.seen_bar(), |canvas| {
                self.draw_bar(canvas, self.bar(), 0.0, presence * bar);
            });
        }
        for (line, y) in self.lines.iter().zip((FIRST..).step_by(LINE as usize)) {
            let color = faded(SOFT, presence * self.now.help);
            canvas.text(&SMALL, PANEL.x + WORDS, y, color, line);
        }
    }

    /// Write the title, the time and what the page is about. The words are dark on the bar,
    /// and a sign says what OK does there.
    fn write_title(&self, canvas: &mut Canvas, on_bar: bool, presence: f32) {
        if canvas.visible(TITLE).is_empty() {
            return;
        }
        let Page {
            title,
            about,
            clock,
            ..
        } = &self.page;
        let colors = if on_bar { [INK, INK] } else { [WHITE, SOFT] };
        let [color, soft] = colors.map(|color| faded(color, presence));
        let x = PANEL.x + WORDS;
        // Without a second line, the first one is in the middle.
        let y = PANEL.y + if about.is_empty() { 96 } else { 80 };
        // A long title has smaller letters.
        let width = WIDTH - SIGN;
        let is_long = NAME.width(title) > width;
        let font = if is_long { &LABEL } else { &NAME };
        let middle = y - font.capital / 2;
        let is_below = self.page.depth > 0;
        let left = x + if is_below { SIGN } else { 0 };
        let title = font.fit(title, width);
        canvas.text(font, left, y, color, &title);
        // The time is the least important thing here, so it is the first to go.
        let clock_at = x + WIDTH - SMALL.width(clock);
        if is_below {
            back(canvas, x, middle, soft);
        } else if on_bar {
            cross(canvas, x + WIDTH - 14, middle, soft);
        }
        if (is_below || !on_bar) && left + font.width(&title) + SPACE <= clock_at {
            canvas.text(&SMALL, clock_at, y, soft, clock);
        }
        canvas.text(&SMALL, x, y + 46, soft, &SMALL.fit(about, WIDTH));
    }

    /// Draw an arrow at each edge of the list that hides rows.
    fn draw_arrows(&self, canvas: &mut Canvas, presence: f32) {
        let hidden = self.page.rows.len() as i32 * PITCH - LIST.height;
        let below = hidden - self.now.scrolled;
        for (way, y, hidden) in [
            (-1, LIST.y + 5, self.now.scrolled),
            (1, LIST.bottom() + 6, below),
        ] {
            let there = (hidden as f32 / PITCH as f32).clamp(0.0, 1.0);
            let color = faded(SOFT, presence * there);
            more(canvas, LIST.x + LIST.width / 2, y, way, color);
        }
    }

    /// Draw the bar with its words. `alone` is how far it has left the list, 0 to 1.
    pub fn draw_bar(&self, canvas: &mut Canvas, area: Area, alone: f32, presence: f32) {
        let row = self.page.row();
        let scale = row.and_then(|row| row.value.scale());
        let color = |[works, dim]: [u32; 2]| between(dim, works, self.now.works);
        let dark = if scale.is_some() {
            color(DARK_FILL)
        } else {
            THICK_GLASS
        };
        let fill = faded(between(color(FILL), dark, alone), presence);
        let rest = faded(between(color(REST), THICK_GLASS, alone), presence);
        let radius = RADIUS + (8.0 * alone) as i32;
        let [from, to] = self
            .now
            .fill
            .map(|at| (at * area.width as f32).round() as i32);
        // The part of the bar between two places in it.
        let part = |canvas: &mut Canvas, from: i32, to: i32, color: u32| {
            let part = Area::new(area.x + from, area.y, to - from, area.height);
            canvas.within(part, |canvas| canvas.rounded(area, radius, color));
        };
        part(canvas, 0, from, rest);
        part(canvas, from, to, fill);
        part(canvas, to, area.width, rest);
        if let Some(Scale { zero, .. }) = scale {
            let zero = (zero * area.width as f32).round() as i32;
            if 0 < zero && zero < area.width {
                let color = faded(between(INK, SOFT, alone), 0.5 * presence);
                part(canvas, zero - CENTER / 2, zero + CENTER / 2 + 1, color);
            }
            // The end that is not at 0 is the one of the value.
            let value = if zero - from > to - zero { from } else { to };
            let start = (value - EDGE / 2).clamp(0, area.width - EDGE);
            let color = faded(color(FILL), alone * presence);
            part(canvas, start, start + EDGE, color);
        }
        let Some(row) = row.filter(|_| alone > 0.0) else {
            // On its way it shows a part of two rows, or of a row and the title.
            return canvas.within(area, |canvas| {
                for row in self.rows(area) {
                    self.write(canvas, &BRIGHT, row, presence);
                }
                if self.now.bar < 0 {
                    self.write_title(canvas, true, presence);
                }
            });
        };
        canvas.rim(area, radius, 2, faded(RIM, alone * presence));
        // The letters have two sizes. The small ones are gone before the large ones come.
        let (small, large) = (1.0 - 4.0 * alone, 2.0 * alone - 0.5);
        for (tone, share) in [(&BRIGHT, small), (&ALONE, large)] {
            let presence = share.clamp(0.0, 1.0) * presence;
            tone.write(canvas, area, row, self.now.knob, presence);
        }
    }
}
