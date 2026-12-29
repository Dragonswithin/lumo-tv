// SPDX-License-Identifier: GPL-2.0-or-later
//! Watch, the first page. The top two controls always belong to the retained socket. An
//! owner's pins, including another HDMI input, cannot change their meaning.
//!
//! The landscape, the cards of the favorites and the buttons below them are finished
//! pictures, see `Picture`. What moves is the `Bar` at the focus and, when it rests, the help
//! in the last line. Both are small enough for every picture of the panel.
mod art;
mod bar;

use super::picture::Picture;
use super::soft::Soft;
use super::{HEADER, Hub, Item, grid, name, note};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::crew::share;
use crate::shape::{circle, convex, line, outline};
use crate::text::{BODY, LABEL, NAME, SMALL, TITLE};
use crate::view::style::{self, INK, MINT, QUIET, RIM, SAFE, SOFT, WHITE, between, faded};
use bar::{Bar, Shape};
use lumo_line::hub::{ACTIONS, DESTINATIONS};
use std::sync::LazyLock;
use std::time::Instant;

const GAP: i32 = 24;
const SIGNAL: Area = Area::new(SAFE.x - 6, 332, 1104, 64);
const FOOT: Area = Area::new(SAFE.x - 6, 952, SAFE.width + 12, 68);
/// The bar around the name of the Hub.
const TITLE_BAR: Area = Area::new(SAFE.x, SAFE.y, 394, 94);
const ACTION_RADIUS: i32 = 30;
const DESTINATION_RADIUS: i32 = 28;

static LANDSCAPE: LazyLock<Picture> =
    LazyLock::new(|| Picture::new(art::LANDSCAPE, art::landscape));

/// Draw the landscape for the first visit.
pub(super) fn prepare() {
    LazyLock::force(&LANDSCAPE);
}

pub(super) fn landscape(canvas: &mut Canvas) {
    LANDSCAPE.draw(canvas);
}

// The poster needs room outside its picture for the mint focus ring.
fn outset(area: Area, by: i32) -> Area {
    Area::new(
        area.x - by,
        area.y - by,
        area.width + by * 2,
        area.height + by * 2,
    )
}

fn place(index: usize, count: usize) -> Area {
    let at = |n: usize, total: usize, y, height| {
        let step = (SAFE.width + GAP) / total as i32;
        Area::new(SAFE.x + n as i32 * step, y, step - GAP, height)
    };
    let last = count - DESTINATIONS;
    if index < ACTIONS {
        Area::new(SAFE.x + index as i32 * 332, 416, 306, 102)
    } else if index < last {
        at(index - ACTIONS, last - ACTIONS, 580, 188)
    } else {
        at(index - last, DESTINATIONS, 816, 110)
    }
}

/// The bar around a card, or around the name of the Hub.
fn focus(hub: &Hub) -> Shape {
    let count = hub.page.rows.len();
    let (area, radius, filled) = match hub.focus {
        None => (TITLE_BAR, 26, 1.0),
        Some(i) if i < ACTIONS => (place(i, count), ACTION_RADIUS, 1.0),
        Some(i) if i < count - DESTINATIONS => (outset(place(i, count), 11), 33, 0.0),
        Some(i) => (place(i, count), DESTINATION_RADIUS, 1.0),
    };
    Shape {
        area,
        radius,
        filled,
        presence: if hub.covered { 0.0 } else { 1.0 },
    }
}

/// The finished pictures of the favorites and of the buttons below them, in the order of
/// their rows.
#[derive(Default)]
pub(super) struct Cards(Vec<Card>);

struct Card {
    item: Item,
    picture: Picture,
}

impl Cards {
    /// Have the cards for this page. Those that are there already stay, also from the last
    /// visit. All processors draw the others.
    pub fn prepare(&mut self, hub: &Hub) {
        let rows = &hub.page.rows;
        let (pictured, last) = (ACTIONS..rows.len(), rows.len() - DESTINATIONS);
        let is_same = |card: &Card, i: usize| {
            card.item == rows[i] && card.picture.area() == place(i, rows.len())
        };
        let mut known = pictured.clone().zip(&self.0);
        if pictured.len() == self.0.len() && known.all(|(i, card)| is_same(card, i)) {
            return;
        }
        let mut old = std::mem::take(&mut self.0);
        let mut cards: Vec<_> = pictured
            .map(|i| {
                let known = old.iter().position(|card| is_same(card, i));
                (i, known.map(|known| old.swap_remove(known)))
            })
            .collect();
        let missing = cards.iter_mut().filter(|(_, card)| card.is_none());
        share(usize::MAX, missing, |(i, card)| {
            let (area, item) = (place(*i, rows.len()), rows[*i].clone());
            let picture = Picture::new(area, |canvas| {
                if *i < last {
                    poster(canvas, area, &item);
                } else {
                    button(canvas, area, &item);
                }
            });
            *card = Some(Card { item, picture });
        });
        self.0 = cards.into_iter().filter_map(|(_, card)| card).collect();
    }
}

/// What the last line says about OK.
#[derive(Clone, Debug, PartialEq)]
enum Help {
    Opening,
    /// The first button also explains the arrows.
    First,
    Words(String),
}

impl Help {
    fn new(hub: &Hub, is_late: bool) -> Self {
        if is_late {
            return Self::Opening;
        }
        if hub.focus == Some(0) {
            return Self::First;
        }
        let help = hub.item().map(|item| item.help.as_str());
        Self::Words(help.unwrap_or("Return to the picture.").into())
    }
}

/// What moves on the page.
pub(super) struct Watch {
    bar: Bar,
    help: Soft<Help>,
}

impl Watch {
    /// The page as it is when nothing moves.
    pub fn new(hub: &Hub) -> Self {
        Self {
            bar: Bar::new(focus(hub)),
            help: Soft::new(Help::new(hub, false)),
        }
    }

    /// Take over another state of the page.
    pub fn turn_to(&mut self, before: &Hub, hub: &Hub, areas: &mut Vec<Area>) {
        if before.page != hub.page || before.source != hub.source {
            areas.push(Area::SCREEN);
            if before.page.rows.len() != hub.page.rows.len() {
                *self = Self::new(hub);
            }
            return;
        }
        if before.clock != hub.clock {
            areas.push(HEADER);
        }
        if before.signal != hub.signal {
            areas.push(SIGNAL);
        }
    }

    /// Go on to this time. The areas that look different now are added to `areas`. Returns
    /// when the next picture is due.
    pub fn follow(
        &mut self,
        hub: &Hub,
        is_late: bool,
        now: Instant,
        areas: &mut Vec<Area>,
    ) -> Option<Instant> {
        areas.extend(self.bar.follow(focus(hub), now));
        let bar_moves = self.bar.moves(now);
        if self.help.follow(&Help::new(hub, is_late), !bar_moves, now) {
            areas.push(FOOT);
        }
        (bar_moves || self.help.moves(now)).then_some(now)
    }

    pub fn draw(&self, hub: &Hub, cards: &Cards, canvas: &mut Canvas) {
        landscape(canvas);
        if !canvas.visible(HEADER).is_empty() {
            if !self.bar.hides(TITLE_BAR, 26) {
                name(canvas, SAFE.x, MINT, WHITE);
            }
            hub.draw_corner(canvas);
        }
        if !canvas.visible(Area::new(0, 176, 1130, 224)).is_empty() {
            draw_input(hub, canvas);
        }
        let rows = &hub.page.rows;
        let count = rows.len();
        for (i, item) in rows.iter().enumerate() {
            let area = place(i, count);
            if canvas.visible(area).is_empty() {
                continue;
            }
            if i < ACTIONS {
                if !self.bar.hides(area, ACTION_RADIUS) {
                    canvas.rounded(area, ACTION_RADIUS, between(INK, QUIET, 0.72));
                    action(canvas, area, item, WHITE);
                }
            } else if let Some(card) = cards.0.get(i - ACTIONS)
                && !self.bar.hides(area, DESTINATION_RADIUS)
            {
                card.picture.draw(canvas);
            }
        }
        if !canvas.visible(FOOT).is_empty() {
            self.draw_foot(hub, canvas);
        }
        self.bar.draw(canvas, |canvas, bar, color| {
            if !bar.common(TITLE_BAR).is_empty() {
                name(canvas, SAFE.x + 20, color, color);
            }
            for (i, item) in rows.iter().enumerate() {
                let area = place(i, count);
                if bar.common(area).is_empty() {
                    continue;
                }
                if i < ACTIONS {
                    action(canvas, area, item, color);
                } else if i >= count - DESTINATIONS {
                    destination(canvas, area, item, color, color);
                }
            }
        });
    }

    fn draw_foot(&self, hub: &Hub, canvas: &mut Canvas) {
        let back = format!("Back to {}", hub.source);
        let left = SAFE.right() - SMALL.width(&back);
        canvas.text(&LABEL, SAFE.x, 1000, WHITE, "OK");
        let start = SAFE.x + LABEL.width("OK") + 16;
        let [white, soft] = [WHITE, SOFT].map(|color| faded(color, self.help.presence));
        let help = match &self.help.value {
            Help::Opening => "Opening…",
            Help::First => "Return",
            Help::Words(words) => words.as_str(),
        };
        let help = SMALL.fit(help, left - start - 86);
        canvas.text(&SMALL, start, 998, soft, &help);
        if self.help.value == Help::First {
            let next = start + SMALL.width("Return") + 48;
            canvas.text(&LABEL, next, 1000, white, "Arrows");
            canvas.text(&SMALL, next + LABEL.width("Arrows") + 16, 998, soft, "Move");
        }
        style::back(canvas, left - 42, 986, MINT);
        canvas.text(&SMALL, left, 998, WHITE, &back);
    }
}

/// The input below the Hub, and what it shows.
fn draw_input(hub: &Hub, canvas: &mut Canvas) {
    let x = SAFE.x;
    canvas.rim(Area::new(x, 185, 37, 31), 6, 3, MINT);
    let play = convex([
        (x as f32 + 14., 192.),
        (x as f32 + 26., 200.),
        (x as f32 + 14., 208.),
    ]);
    canvas.draw(Area::new(x, 185, 37, 31), MINT, play);
    canvas.text(&SMALL, x + 54, 212, MINT, &SMALL.fit(&hub.page.title, 900));
    // TITLE contains only English. The other faces also cover
    // accented names and give long labels more room beside the sun.
    let title = &hub.page.about;
    // Keep the name to the left of the sunlit face of the ridge.
    let width = 864;
    let font = [&TITLE, &NAME, &LABEL, &BODY]
        .into_iter()
        .skip(usize::from(!title.is_ascii()))
        .find(|font| font.width(title) <= width)
        .unwrap_or(&SMALL);
    canvas.text(font, x, 306, WHITE, &font.fit(title, width));
    if let Some(info) = &hub.signal {
        canvas.text(&BODY, x, 374, SOFT, &BODY.fit(info, SIGNAL.width - 20));
    }
}

/// The words and the drawing of a button.
fn action(canvas: &mut Canvas, area: Area, row: &Item, color: u32) {
    let mid = area.y + area.height / 2;
    let title = LABEL.fit(&row.title, area.width - 98);
    let x = area.x + (area.width - LABEL.width(&title) - 62) / 2;
    if row.id == "return" {
        style::back(canvas, x, mid, color);
        canvas.rounded(Area::new(x + 4, mid - 3, 34, 6), 3, color);
    } else {
        canvas.moved(x + 20, mid, |canvas| {
            canvas.draw(
                Area::new(-21, -21, 42, 42),
                color,
                outline(circle(0., 0., 20.), 4.),
            );
            canvas.rounded(Area::new(-3, -3, 6, 15), 3, color);
            canvas.rounded(Area::new(-3, -12, 6, 6), 3, color);
        });
    }
    canvas.text(&LABEL, x + 58, mid + LABEL.capital / 2, color, &title);
}

/// A favorite with its name. It is a finished picture later, so nothing here depends on the
/// focus.
fn poster(canvas: &mut Canvas, area: Area, row: &Item) {
    let width = area.width - 60;
    let font = if LABEL.width(&row.title) <= width {
        &LABEL
    } else {
        &BODY
    };
    let lines = font.lines(&row.title, width, 2);
    art::poster(canvas, area, &row.id, lines.len() > 1);
    // Two consoles can share the same owner label. Keep the socket
    // number visible on the card when a name replaces it.
    if row.id.starts_with("hdmi") && note(row).starts_with("HDMI-") {
        canvas.text(&SMALL, area.x + 30, area.y + 49, WHITE, note(row));
    }
    let y = area.bottom() - 34 - if lines.len() > 1 { 46 } else { 0 };
    for (i, part) in lines.iter().enumerate() {
        canvas.text(font, area.x + 30, y + i as i32 * 46, WHITE, part);
    }
}

/// A button in the last row without the focus. The landscape ends above it.
fn button(canvas: &mut Canvas, area: Area, row: &Item) {
    canvas.rounded(area, 0, INK);
    canvas.rounded(area, DESTINATION_RADIUS, between(INK, QUIET, 0.19));
    canvas.rim(area, DESTINATION_RADIUS, 2, RIM);
    destination(canvas, area, row, MINT, WHITE);
}

/// The drawing and the name of such a button.
fn destination(canvas: &mut Canvas, area: Area, row: &Item, mark: u32, color: u32) {
    let mid = area.y + area.height / 2;
    canvas.moved(area.x + 54, mid, |canvas| match row.id.as_str() {
        "apps" => grid(canvas, mark, 11),
        "devices" => {
            canvas.rim(Area::new(-25, -20, 50, 35), 6, 4, mark);
            canvas.rounded(Area::new(-2, 14, 4, 9), 0, mark);
            canvas.rounded(Area::new(-14, 21, 28, 4), 2, mark);
        }
        "tools" => style::lines(canvas, mark),
        _ => {
            let points = [
                (0., -25.),
                (8., -9.),
                (25., -6.),
                (13., 6.),
                (16., 24.),
                (0., 15.),
                (-16., 24.),
                (-13., 6.),
                (-25., -6.),
                (-8., -9.),
            ];
            for i in 0..points.len() {
                let edge = line(points[i], points[(i + 1) % points.len()], 4.);
                canvas.draw(Area::new(-28, -28, 56, 56), mark, edge);
            }
        }
    });
    canvas.text(
        &BODY,
        area.x + 100,
        mid + BODY.capital / 2,
        color,
        &BODY.fit(&row.title, area.width - 120),
    );
}
