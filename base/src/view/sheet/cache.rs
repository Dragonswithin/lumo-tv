// SPDX-License-Identifier: GPL-2.0-or-later
//! Reuse the ink of a moving list. Only whole, unfaded rows on a
//! single color can enter this cache. Capture them before drawing
//! arrows or the moving bar. A changed row gets its own new print.
//! The visible list and one extra row bound the cost of a long menu.
use super::super::page::Page;
use super::SHOWN;
use crate::area::Area;
use crate::canvas::Canvas;
use crate::raster::{BLOCK, Piece};
use std::cell::RefCell;

#[derive(Default)]
pub(super) struct List {
    entries: RefCell<Vec<Print>>,
}

#[derive(Default)]
struct Print {
    row: Option<usize>,
    ground: u32,
    // Horizontal pieces of ink, relative to the upper left of the row.
    spans: Vec<[u16; 3]>,
    pixels: Vec<u32>,
}

impl List {
    pub fn change(&mut self, was: &Page, now: &Page) {
        for entry in self.entries.get_mut() {
            entry
                .row
                .take_if(|&mut i| was.rows.get(i) != now.rows.get(i));
        }
    }

    pub fn paint(
        &self,
        canvas: &mut Canvas,
        area: Area,
        row: usize,
        draw: impl FnOnce(&mut Canvas),
    ) {
        let place = canvas.placed(area);
        if canvas.on_canvas(place) != place {
            return draw(canvas);
        }
        let mut entries = self.entries.borrow_mut();
        let index = row % (SHOWN as usize + 1);
        if index >= entries.len() {
            entries.resize_with(index + 1, Print::default);
        }
        let entry = &mut entries[index];
        if entry.row == Some(row) && entry.put(canvas, place) {
            return;
        }
        let ground = flat(canvas, place);
        draw(canvas);
        if let Some(color) = ground {
            entry.take(canvas, place, row, color);
        }
    }
}

/// Neither a covered row nor a partial print is a source of letters.
/// The two end blocks can include part of the panel's rim outside
/// the list, so check just the columns inside the row.
fn flat(canvas: &mut Canvas, place: Area) -> Option<u32> {
    let columns = place.x as usize..place.right() as usize;
    let x = columns.start + BLOCK;
    let ground = canvas.raster.row(place.y as usize).color(x..x + 1)?;
    for y in place.y..place.bottom() {
        for (_, piece) in canvas.raster.pieces(y as usize, columns.clone()) {
            let same = match piece {
                Piece::Flat(color) => color == ground,
                Piece::Mixed(pixels) => pixels.iter().all(|&c| c == ground),
            };
            if !same {
                return None;
            }
        }
    }
    Some(ground)
}

impl Print {
    fn take(&mut self, canvas: &Canvas, place: Area, row: usize, ground: u32) {
        self.row = Some(row);
        self.ground = ground;
        self.spans.clear();
        self.pixels.clear();
        let columns = place.x as usize..place.right() as usize;
        for y in place.y..place.bottom() {
            for (part, piece) in canvas.raster.pieces(y as usize, columns.clone()) {
                match piece {
                    Piece::Flat(color) if color == ground => continue,
                    Piece::Flat(color) => self.pixels.resize(self.pixels.len() + part.len(), color),
                    Piece::Mixed(from) => {
                        if from.iter().all(|&c| c == ground) {
                            continue;
                        }
                        self.pixels.extend_from_slice(from);
                    }
                }
                self.spans.push([
                    (part.start - columns.start) as u16,
                    (y - place.y) as u16,
                    part.len() as u16,
                ]);
            }
        }
    }

    fn put(&self, canvas: &mut Canvas, place: Area) -> bool {
        let at = |[x, y, count]: [u16; 3]| {
            let left = place.x as usize + usize::from(x);
            (
                place.y as usize + usize::from(y),
                left..left + usize::from(count),
            )
        };
        // Check every destination before writing anything. A different
        // underlay needs fresh blending, including the text edges.
        for &span in &self.spans {
            let (y, columns) = at(span);
            if canvas.raster.row(y).color(columns) != Some(self.ground) {
                return false;
            }
        }
        let mut pixels = &self.pixels[..];
        for &span in &self.spans {
            let (y, columns) = at(span);
            let (from, rest) = pixels.split_at(columns.len());
            canvas.raster.row(y).renew(columns).copy_from_slice(from);
            pixels = rest;
        }
        canvas.has_changed(place);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::sheet::{LIST, PITCH, Sheet};
    use crate::view::style::{INK, THICK_GLASS};
    use crate::view::{Row, Value};
    use std::time::{Duration, Instant};

    #[test]
    fn only_intact_rows_with_the_same_ground_and_values_are_reused() {
        let mut list = List::default();
        let box_ = Area::new(0, 0, LIST.width, PITCH);
        let mut canvas = Canvas::sized(box_);
        let calls = std::cell::Cell::new(0);
        let ink = Area::new(75, 21, 28, 34);
        let draw = |c: &mut Canvas| {
            calls.set(calls.get() + 1);
            c.rounded(ink, 9, 0x90f0_f0f0);
        };
        list.paint(&mut canvas, box_, 1, draw);
        let expected = canvas.pixels();
        canvas.clear(box_);
        list.paint(&mut canvas, box_, 1, draw);
        assert_eq!(calls.get(), 1);
        assert!(expected == canvas.pixels());
        canvas.clear(box_);
        canvas.rounded(ink, 4, INK);
        list.paint(&mut canvas, box_, 1, draw);
        assert_eq!(calls.get(), 2);
        canvas.clear(box_);
        canvas.within(ink, |c| list.paint(c, box_, 1, draw));
        assert_eq!(calls.get(), 3);
        canvas.clear(box_);
        list.paint(&mut canvas, box_, 1, draw);
        assert_eq!(calls.get(), 3);
        let row = Row {
            title: "Test".into(),
            value: Value::Switch(true),
            works: true,
        };
        let mut page = Page {
            rows: vec![row; 2],
            ..Default::default()
        };
        let was = page.clone();
        page.rows[1].works = false;
        list.change(&was, &page);
        canvas.clear(box_);
        list.paint(&mut canvas, box_, 1, draw);
        assert_eq!(calls.get(), 4);
    }

    #[test]
    fn scrolling_and_reversing_match_fresh_ink_through_changes() {
        let mut page = Page {
            rows: (0..27)
                .map(|i| Row {
                    title: format!("Picture {i}  ñãà — Écran"),
                    works: i % 3 != 0,
                    value: match i % 4 {
                        0 => Value::Choice {
                            name: "Automatic".into(),
                            place: i % 8,
                            count: 8,
                        },
                        1 => Value::Switch(i % 5 == 0),
                        2 => Value::Level {
                            value: i as i16,
                            lowest: -50,
                            highest: 50,
                        },
                        _ => Value::Page("More".into()),
                    },
                })
                .collect(),
            focus: Some(4),
            ..Default::default()
        };
        let mut menu = Sheet::new(&page);
        let mut now = Instant::now();
        for (part, focus) in [6, 11, 10, 22, 3, 8].into_iter().enumerate() {
            page.focus = Some(focus);
            for tick in 0..7 {
                if tick == 4 {
                    page.rows[focus - 1].title.push('!');
                    page.rows[focus].value = Value::Switch(part % 2 == 1);
                }
                menu.follow(&page, now);
                now += Duration::from_millis(17);
                let render = |menu: &Sheet| {
                    let mut canvas = Canvas::sized(LIST);
                    canvas.moved(-LIST.x, -LIST.y, |c| {
                        if part >= 3 {
                            c.rounded(LIST, 0, INK);
                        }
                        c.rounded(LIST, 0, THICK_GLASS);
                        menu.draw(c, 1.0, Some(1.0));
                    });
                    canvas.pixels()
                };
                let warm = render(&menu);
                let moving = std::mem::take(&mut menu.scrolling);
                let cold = render(&menu);
                assert!(warm == cold, "part {part} frame {tick}");
                menu.scrolling = moving;
            }
        }
        let prints = menu.list.entries.borrow();
        assert!(!prints.is_empty() && prints.len() <= (SHOWN as usize + 1));
        assert!(prints.iter().any(|entry| entry.row.is_some()));
    }
}
