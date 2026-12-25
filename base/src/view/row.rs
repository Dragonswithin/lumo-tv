// SPDX-License-Identifier: GPL-2.0-or-later
//! How a row of the menu looks: its title, and its value as words or as a small drawing.
//!
//! A row is in the list, on the bright bar of the focus, or alone in the picture. Each of
//! these places has a `Tone`. Only a row with the focus shows what the keys do with it.
use super::page::{Row, Value};
use super::style::{DIM, INK, MINT, QUIET, SOFT, WHITE, arrow, check, faded, switch};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::color::with_alpha;
use crate::text::{BODY, Font, LABEL, NAME, SMALL};
use std::borrow::Cow;

/// The letters and the colors of a row in one of its places.
pub struct Tone {
    /// The second one is for a title that has too little room.
    title: [&'static Font; 2],
    value: &'static Font,
    /// From the edge of the row to its words.
    inset: i32,
    /// The colors of the title and of the value, and of both in a row that has no effect.
    /// That value is hard to read, because it does not count now.
    words: [u32; 2],
    dim: [u32; 2],
    /// The colors of a switch and of the knob on it, when it is off and when it is on.
    switch: [[u32; 2]; 2],
    /// Only with the focus.
    marks: Option<Marks>,
}

/// What the keys do with a choice: an arrow on each side of its name, and under it one
/// small mark for each value. The one of the present value has another color.
struct Marks {
    /// From the name to the middle of an arrow.
    arrow: i32,
    /// From the middle of the row down to them.
    down: i32,
    /// The size of one, and the space to the next one.
    size: (i32, i32),
    space: i32,
    colors: [u32; 2],
}

pub const LISTED: Tone = Tone {
    title: [&BODY, &SMALL],
    value: &SMALL,
    inset: 30,
    words: [WHITE, SOFT],
    dim: [DIM, 0xff5f_7480],
    switch: [[QUIET, SOFT], [MINT, INK]],
    marks: None,
};

/// On the bright bar.
pub const BRIGHT: Tone = Tone {
    title: [&BODY, &SMALL],
    value: &SMALL,
    inset: 30,
    words: [INK, INK],
    dim: [INK, INK],
    switch: [[0xff3a_8f77, INK], [INK, MINT]],
    marks: Some(Marks {
        arrow: 18,
        down: 23,
        size: (16, 5),
        space: 6,
        colors: [with_alpha(INK, 0x48), INK],
    }),
};

/// Alone on the dark strip.
pub const ALONE: Tone = Tone {
    title: [&NAME, &LABEL],
    value: &NAME,
    inset: 44,
    words: [WHITE, WHITE],
    dim: [SOFT, SOFT],
    switch: [[QUIET, SOFT], [MINT, INK]],
    marks: Some(Marks {
        arrow: 23,
        down: 36,
        size: (26, 6),
        space: 8,
        colors: [0xff5f_7480, MINT],
    }),
};

/// The width that an arrow takes, with the space to the words beside it.
const ARROW: i32 = 34;
/// Between the title and the value.
const SPACE: i32 = 32;
/// Between a note and the check beside it.
const CHECK_SPACE: i32 = 14;
/// More values than this do not get a mark each, only one line for all of them.
const MOST_MARKS: usize = 10;

/// The words of a row as they fit into it.
#[derive(Debug, PartialEq)]
pub struct Words {
    pub title: String,
    pub value: String,
}

impl Tone {
    /// The words of a row that is `width` pixels wide, and the letters of its title. If
    /// there is too little room, the title gets smaller letters first. Then both get cut,
    /// the value down to half of the room.
    pub fn fit(&self, row: &Row, width: i32) -> (&'static Font, Words) {
        let value = match &row.value {
            Value::Page(name) | Value::Choice { name, .. } | Value::Fact(name) => name.clone(),
            Value::Pick { note, .. } => note.clone(),
            // A sign for both directions if there are two.
            Value::Level { value, lowest, .. } if *lowest < 0 && *value > 0 => format!("+{value}"),
            Value::Level { value, .. } => value.to_string().replace('-', "−"),
            Value::Switch(_) | Value::Action => String::new(),
        };
        let beside = drawing(&row.value);
        let space = if value.is_empty() && beside == 0 {
            0
        } else {
            SPACE
        };
        let room = width - 2 * self.inset - beside - space;
        let [large, small] = self.title;
        let is_enough = large.width(&row.title) + self.value.width(&value) <= room;
        let font = if is_enough { large } else { small };
        let left = room - font.width(&row.title);
        let value = self.value.fit(&value, left.max(room * 9 / 20));
        let title = font.fit(&row.title, room - self.value.width(&value));
        let [title, value] = [title, value].map(Cow::into_owned);
        (font, Words { title, value })
    }

    /// Write a row into its area. `knob` is where the knob of a switch or the mark of a
    /// choice is now, and `presence` how much of the row is there, 0 to 1.
    pub fn write(&self, canvas: &mut Canvas, area: Area, row: &Row, knob: f32, presence: f32) {
        if presence == 0.0 || canvas.visible(area).is_empty() {
            return;
        }
        let [title, value] = if row.works { self.words } else { self.dim };
        let [title, value] = [title, value].map(|color| faded(color, presence));
        let (left, right) = (area.x + self.inset, area.right() - self.inset);
        let middle = area.y + area.height / 2;
        let line = |font: &Font| middle + font.capital / 2;
        let (font, words) = self.fit(row, area.width);
        canvas.text(font, left, line(font), title, &words.title);
        let beyond = match row.value {
            // The arrow to the right is beyond the edge of the words, so that they are in
            // the same place with and without the focus.
            Value::Choice { .. } => 0,
            _ => drawing(&row.value),
        };
        let start = right - beyond - self.value.width(&words.value);
        canvas.text(self.value, start, line(self.value), value, &words.value);
        let has_focus = self.marks.is_some();
        match row.value {
            Value::Page(_) => arrow(canvas, right - 8, middle, 1, value),
            Value::Choice { count, .. } => {
                if let Some(marks) = &self.marks {
                    arrow(canvas, start - marks.arrow, middle, -1, value);
                    arrow(canvas, right + marks.arrow, middle, 1, value);
                    marks.draw(canvas, right, middle, count, knob, presence);
                }
            }
            Value::Switch(_) => {
                let place = Area::new(right - 68, middle - 19, 68, 38);
                let colors = self
                    .switch
                    .map(|two| two.map(|color| faded(color, presence)));
                switch(canvas, place, colors, knob);
            }
            Value::Pick { chosen: true, .. } => {
                let color = if has_focus {
                    value
                } else {
                    faded(MINT, presence)
                };
                check(canvas, right - 14, middle, color);
            }
            Value::Action if has_focus => {
                let key = Area::new(right - 72, middle - 24, 72, 48);
                canvas.rim(key, 14, 3, value);
                let x = key.x + (key.width - SMALL.width("OK")) / 2;
                canvas.text(&SMALL, x, line(&SMALL), value, "OK");
            }
            _ => {}
        }
    }
}

/// The width of what is drawn beside the words of a value, with the space to them.
fn drawing(value: &Value) -> i32 {
    match value {
        // A choice only has its arrow with the focus, but then nothing should move.
        Value::Page(_) | Value::Choice { .. } => ARROW,
        Value::Switch(_) => 68,
        // Notes stand below each other, with the check of the chosen value beside them.
        Value::Pick { note, .. } if !note.is_empty() => 32 + CHECK_SPACE,
        Value::Pick { chosen: true, .. } => 32,
        Value::Action => 72,
        _ => 0,
    }
}

impl Marks {
    /// Draw the marks up to `right`. `place` is the mark of the present value, from 0. In
    /// between it is on its way.
    fn draw(&self, canvas: &mut Canvas, right: i32, y: i32, count: usize, place: f32, there: f32) {
        let count = count.max(1);
        let (y, (width, height)) = (y + self.down, self.size);
        let [others, present] = self.colors.map(|color| faded(color, there));
        let step = width + self.space;
        let all = step * count.min(MOST_MARKS) as i32 - self.space;
        let left = right - all;
        let mark = |canvas: &mut Canvas, x: i32, width: i32, color: u32| {
            canvas.rounded(Area::new(x, y, width, height), height / 2, color);
        };
        if count > MOST_MARKS {
            mark(canvas, left, all, others);
            let way = place / (count - 1) as f32 * (all - width) as f32;
            return mark(canvas, left + way.round() as i32, width, present);
        }
        for i in 0..count as i32 {
            // Not under the mark of the present value, for both let light through.
            if i as f32 != place {
                mark(canvas, left + i * step, width, others);
            }
        }
        let way = place * step as f32;
        mark(canvas, left + way.round() as i32, width, present);
    }
}
