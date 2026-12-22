// SPDX-License-Identifier: GPL-2.0-or-later
//! Draws the page of extra/page.rs: the list, one extra, and the question
//! before a removal. It uses the colors and the highlight of Home's tiles.
//!
//! The names come from `extra.json`. `Text` limits their length, and a long
//! one gets a smaller font here, so every line ends on the screen.
use super::{
    Body, Canvas, GOLD, INK, Label, MINT, Name, SKY, SOFT, TILE, Tag, Title, WHITE, width,
};
use crate::extra::page::{Place, Row, Step};

/// What fits below the heading. A longer list continues on a further page.
const ROWS: usize = 5;

/// The buttons of Lumo Remote that work here, for the bottom line.
pub(super) fn keys(place: Option<Place>) -> &'static str {
    match place.unwrap_or_default().step {
        Step::List => "Arrows   Move                     OK   Open                     Back   Home",
        _ => "Arrows   Move                     OK   Select                     Back   Return",
    }
}

fn state(row: &Row) -> (&'static str, u32) {
    match (row.on, row.works) {
        (true, true) => ("On", MINT),
        (true, false) => ("Not working", GOLD),
        (false, _) => ("Off", SOFT),
    }
}

/// The same on the page of one extra, with a way out if it does not work.
fn advice(row: &Row) -> (&'static str, u32) {
    if row.on && !row.works {
        let text = "Not working. Lumo tries it again later. To try it now, turn it off and on.";
        return (text, GOLD);
    }
    state(row)
}

impl Canvas {
    /// Two switches: one is on, the other one off.
    pub(super) fn extras_icon(&mut self, x: usize, y: usize, c: u32, bg: u32) {
        self.rect(x, y, 64, 31, 15, c);
        self.rect(x + 36, y + 4, 23, 23, 11, bg);
        self.rect(x, y + 39, 64, 31, 15, c);
        self.rect(x + 4, y + 43, 56, 23, 11, bg);
        self.rect(x + 8, y + 47, 15, 15, 7, c);
    }

    fn heading(&mut self, tag: &str, title: &str, lines: [(&str, u32); 2]) {
        self.text(104, 191, Tag, tag, MINT);
        let font = if width(Title, title) <= 1560 {
            Title
        } else {
            Name
        };
        self.text(100, 274, font, title, WHITE);
        for (y, (line, color)) in [334, 381].into_iter().zip(lines) {
            self.text(104, y, Body, line, color);
        }
        self.extras_icon(1752, 208, SKY, INK);
    }

    fn bar(&mut self, y: usize, h: usize, focus: bool) {
        if focus {
            self.rect(99, y - 5, 1722, h + 10, 22, MINT);
        }
        self.rect(104, y, 1712, h, 17, if focus { 0x203e46 } else { TILE });
    }

    fn buttons(&mut self, second: bool, texts: [(&str, &str); 2]) {
        for (n, (name, effect)) in texts.into_iter().enumerate() {
            let y = 445 + n * 155;
            self.bar(y, 130, second == (n == 1));
            self.text(138, y + 57, Label, name, WHITE);
            self.text(138, y + 102, Body, effect, SOFT);
        }
    }

    pub(super) fn extras(&mut self, place: Place, rows: &[Row]) {
        let chosen = usize::from(place.row);
        let Some(row) = rows.get(chosen) else {
            return;
        };
        match place.step {
            Step::List => {
                let hint = "The TV works without them. Turn them off or remove them at any time.";
                self.heading("LUMO", "Extras", [(hint, SOFT), ("", SOFT)]);
                let first = chosen / ROWS * ROWS;
                for (n, row) in rows.iter().enumerate().skip(first).take(ROWS) {
                    let y = 425 + (n - first) * 111;
                    let (word, color) = state(row);
                    self.bar(y, 98, n == chosen);
                    self.text(138, y + 62, Label, &row.name, WHITE);
                    self.text(1500, y + 60, Body, word, color);
                }
                if rows.len() > ROWS {
                    let count = format!("{} of {}", chosen + 1, rows.len());
                    self.text(1816 - width(Body, &count), 381, Body, &count, SOFT);
                }
            }
            Step::Extra => {
                self.heading("EXTRA", &row.name, [(&row.does, SOFT), advice(row)]);
                let switch = match row.on {
                    true => (
                        "Turn off",
                        "It stops at once. Its settings and its permission stay for later.",
                    ),
                    false => (
                        "Turn on",
                        "It starts again with the same settings and the same permission.",
                    ),
                };
                let remove = "This deletes the program, its settings and its permission.";
                self.buttons(place.second, [switch, ("Remove", remove)]);
            }
            Step::Remove => {
                let rest = "The rest of the TV stays the same. You can install it again later.";
                let title = format!("Remove {}?", &*row.name);
                self.heading("EXTRA", &title, [(&row.without, WHITE), (rest, SOFT)]);
                let texts = [
                    ("Keep it", "Nothing changes."),
                    ("Remove it", "Delete it now."),
                ];
                self.buttons(place.second, texts);
            }
        }
    }
}
