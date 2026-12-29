// SPDX-License-Identifier: GPL-2.0-or-later
//! The pages of the Hub that have a list, and what moves on them.
//!
//! The list is a page of the menu on its panel, see `Sheet`, and moves like one. Beside it
//! is more room than in the menu for what the row with the focus is about: a drawing, its
//! name and some sentences. They change when the focus has arrived at another row. If they
//! change while the focus stays, like the score of a game, they do it at once, because that
//! is the answer to a key. While the menu or the choice of the input is open, the list has no
//! bar, because those have one of their own.
use super::soft::{FADE, Soft};
use super::{HEADER, Hub, grid, name, note};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::motion::Glide;
use crate::shape::{circle, line, outline};
use crate::text::{BODY, Font, NAME, SMALL, TITLE};
use crate::view::menu;
use crate::view::sheet::{PANEL, Sheet};
use crate::view::style::{DIM, MINT, SAFE, SOFT, WHITE, faded};
use crate::view::{Page, Row, Value};
use lumo_line::page::Value as Kind;
use std::time::Instant;

/// The room beside the list.
const DETAIL: Area = Area::new(
    PANEL.right() + 80,
    164,
    SAFE.right() - PANEL.right() - 80,
    856,
);
/// Above it.
const LINE: Area = Area::new(DETAIL.x, HEADER.y, DETAIL.width, HEADER.height);
/// The drawing, the name and the sentences, with the overhang of italic or accented letters.
const PARTS: [Area; 3] = [
    Area::new(DETAIL.x - 12, 230, 120, 120),
    Area::new(DETAIL.x - 12, 352, DETAIL.width + 24, 220),
    Area::new(DETAIL.x - 12, 572, DETAIL.width + 24, 324),
];
const REMARK: Area = Area::new(DETAIL.x - 12, 912, DETAIL.width + 24, 100);

pub(super) struct List {
    page: Page,
    sheet: Sheet,
    /// How much of the bar is there, 0 to 1.
    fade: Glide,
    bar: f32,
    /// What `PARTS` should show, and what they do.
    about: [String; 3],
    parts: [Soft<String>; 3],
}

impl List {
    /// The page as it is when nothing moves.
    pub fn new(hub: &Hub, is_late: bool) -> Self {
        let page = page(hub, is_late);
        let bar = if hub.covered { 0.0 } else { 1.0 };
        let about = about(hub);
        Self {
            sheet: Sheet::new(&page),
            page,
            fade: Glide::new(bar, FADE),
            bar,
            parts: about.clone().map(Soft::new),
            about,
        }
    }

    /// Take over another state of the same page.
    pub fn turn_to(&mut self, before: &Hub, hub: &Hub, is_late: bool, areas: &mut Vec<Area>) {
        self.page = page(hub, is_late);
        if !self.sheet.is(&self.page) {
            self.sheet = Sheet::new(&self.page);
            areas.push(PANEL);
        }
        if before.clock != hub.clock {
            areas.push(LINE);
        }
        if before.source != hub.source {
            areas.extend([LINE, REMARK]);
        }
        self.about = about(hub);
        if before.focus == hub.focus {
            let parts = self.parts.iter_mut().zip(&self.about).zip(PARTS);
            let changed = parts.filter_map(|((part, about), area)| part.set(about).then_some(area));
            areas.extend(changed);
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
        if is_late != (self.page.help == OPENING) {
            self.page = page(hub, is_late);
        }
        areas.extend(self.sheet.follow(&self.page, now).areas);
        let target = if hub.covered { 0.0 } else { 1.0 };
        let bar = self.fade.toward(target, now);
        if std::mem::replace(&mut self.bar, bar) != bar {
            areas.push(self.sheet.bar().common(PANEL));
        }
        let mut moves = self.sheet.moves(now) || self.fade.moves(now);
        let rests = self.sheet.has_arrived();
        for ((part, about), area) in self.parts.iter_mut().zip(&self.about).zip(PARTS) {
            if part.follow(about, rests, now) {
                areas.push(area);
            }
            moves |= part.moves(now);
        }
        moves.then_some(now)
    }

    pub fn draw(&self, hub: &Hub, canvas: &mut Canvas) {
        if !canvas.visible(PANEL).is_empty() {
            menu::still(canvas, &self.sheet, self.bar);
        }
        let x = DETAIL.x;
        if !canvas.visible(LINE).is_empty() {
            name(canvas, x, MINT, WHITE);
            hub.draw_corner(canvas);
        }
        let [mark, title, words] = &self.parts;
        let sees = |area| !canvas.visible(area).is_empty();
        let [sees_mark, sees_title, sees_words] = PARTS.map(sees);
        let at = |y| Area::new(x, y, DETAIL.width, 0);
        if sees_mark {
            icon(canvas, &mark.value, x + 46, 290, faded(MINT, mark.presence));
        }
        if sees_title {
            let is_short = TITLE.width(&title.value) < DETAIL.width;
            let font = if is_short { &TITLE } else { &NAME };
            let color = faded(WHITE, title.presence);
            wrap(canvas, at(456), font, color, &title.value, 2);
        }
        if sees_words {
            let color = faded(SOFT, words.presence);
            wrap(canvas, at(620), &BODY, color, &words.value, 6);
        }
        if let Some(text) = remark(&hub.name) {
            canvas.text(&SMALL, x, 963, MINT, text);
        } else {
            let text = format!("Exit returns to {}", hub.source);
            canvas.text(&SMALL, x, 963, DIM, &text);
        }
    }
}

const OPENING: &str = "Opening…";

/// The list as a page of the menu.
fn page(hub: &Hub, is_late: bool) -> Page {
    let rows = hub.page.rows.iter().map(|row| {
        let entry = note(row);
        let value = if hub.name.starts_with("player.") {
            match &row.value {
                Kind::Fact(text) => Value::Fact(text.clone()),
                Kind::Pick { chosen, note } => Value::Pick {
                    chosen: *chosen,
                    note: note.clone(),
                },
                Kind::Page { summary, .. } => Value::Page(summary.clone()),
                _ => Value::Action,
            }
        } else if hub.name == "edit" && row.id != "defaults" {
            Value::Switch(entry.starts_with("Pin "))
        } else if let Kind::Page { id, .. } = &row.value
            && (id.starts_with("do.") || id.starts_with("tv.") || id.starts_with("run."))
        {
            if entry.is_empty() {
                Value::Action
            } else {
                Value::Fact(entry.into())
            }
        } else {
            Value::Page(entry.into())
        };
        Row {
            title: row.title.clone(),
            value,
            works: row.obstacle.is_empty(),
        }
    });
    let help = if is_late {
        OPENING
    } else if hub.name.starts_with("player.") {
        "Left and Right move seven rows. Back goes up one page."
    } else if hub.name.starts_with("run.") {
        "OK chooses. Back leaves the app."
    } else if hub.name == "edit" {
        "OK adds or removes a favorite. Back returns to Lumo Hub."
    } else if hub.name == "assistant" || hub.name == "guide" {
        "Up and Down show each step. Back returns to the previous page."
    } else {
        "OK selects. Back returns to the previous page."
    };
    Page {
        depth: 1,
        title: hub.page.title.clone(),
        about: hub.page.about.clone(),
        clock: String::new(),
        rows: rows.collect(),
        focus: hub.focus,
        help: help.into(),
        alone: false,
    }
}

/// The name of the drawing, the title and the sentences beside the list.
fn about(hub: &Hub) -> [String; 3] {
    let item = hub.item();
    let mark = if hub.name == "store" || hub.name.starts_with("detail.") {
        "store"
    } else if hub.name.starts_with("run.") {
        "apps"
    } else if matches!(hub.name.as_str(), "signal" | "guide" | "assistant") {
        &hub.name
    } else {
        item.map_or("tools", |row| row.id.as_str())
    };
    let title = if hub.name.starts_with("run.") {
        hub.page.about.as_str()
    } else if hub.name == "signal" {
        hub.source.as_str()
    } else {
        item.map_or("Go back", |row| row.title.as_str())
    };
    let words = if let Some(signal) = &hub.signal {
        signal.as_str()
    } else {
        item.map_or("Return to the previous page.", |row| {
            if row.obstacle.is_empty() {
                &row.help
            } else {
                &row.obstacle
            }
        })
    };
    [mark, title, words].map(str::to_owned)
}

/// What a page says at its lower edge, instead of where Exit leads to.
fn remark(name: &str) -> Option<&'static str> {
    if name.starts_with("detail.") || name == "store" {
        Some("Works offline   ·   No permissions")
    } else if name.starts_with("run.") {
        Some("Back leaves the app")
    } else {
        None
    }
}

fn wrap(canvas: &mut Canvas, area: Area, font: &Font, color: u32, words: &str, lines: usize) {
    let height = font.size + 12;
    for (i, part) in font.lines(words, area.width, lines).iter().enumerate() {
        canvas.text(font, area.x, area.y + i as i32 * height, color, part);
    }
}

fn icon(canvas: &mut Canvas, id: &str, x: i32, y: i32, color: u32) {
    canvas.moved(x, y, |canvas| {
        let square = Area::new(-50, -50, 100, 100);
        let stroke = |canvas: &mut Canvas, a, b| canvas.draw(square, color, line(a, b, 7.0));
        match id {
            "signal" => {
                for (i, height) in [24, 42, 60, 78].into_iter().enumerate() {
                    canvas.rounded(
                        Area::new(-40 + 22 * i as i32, 38 - height, 13, height),
                        6,
                        color,
                    );
                }
            }
            "assistant" => {
                stroke(canvas, (-42.0, 0.0), (0.0, -40.0));
                stroke(canvas, (0.0, -40.0), (42.0, 0.0));
                for side in [-32.0, 32.0] {
                    stroke(canvas, (side, -8.0), (side, 36.0));
                    stroke(canvas, (side, 36.0), (0.0, 36.0));
                }
                stroke(canvas, (0.0, 36.0), (0.0, 4.0));
                canvas.draw(square, color, circle(0.0, 2.0, 9.0));
            }
            "store" => {
                canvas.rim(Area::new(-37, -20, 74, 62), 12, 7, color);
                canvas.draw(
                    Area::new(-22, -46, 44, 27),
                    color,
                    outline(circle(0.0, -20.0, 21.0), 7.0),
                );
                stroke(canvas, (-11.0, 10.0), (11.0, 10.0));
                stroke(canvas, (0.0, -1.0), (0.0, 21.0));
            }
            "guide" => {
                canvas.rim(Area::new(-25, -46, 50, 92), 18, 6, color);
                canvas.draw(square, color, outline(circle(0.0, -17.0, 14.0), 5.0));
                for y in [12.0, 25.0] {
                    stroke(canvas, (-8.0, y), (8.0, y));
                }
            }
            _ if id.starts_with("hdmi") || id == "devices" => {
                canvas.rim(Area::new(-46, -34, 92, 60), 9, 7, color);
                stroke(canvas, (-20.0, 38.0), (20.0, 38.0));
            }
            _ => grid(canvas, color, 18),
        }
    });
}
