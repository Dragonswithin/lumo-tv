// SPDX-License-Identifier: GPL-2.0-or-later
//! The number that a person has to type into a new phone, at the upper right.
//!
//! Somebody reads it from the sofa with a phone in the hand, so its digits are the largest
//! ones that Lumo shows. Nothing covers it. Only a notice would have the same place, and
//! goes below it.
use super::part::{Element, Step};
use super::style::{SAFE, SOFT, WHITE, panel};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::language::say;
use crate::text::{Font, NUMBER, SMALL, TITLE};
use std::time::Instant;

const RIGHT: i32 = SAFE.right();
const TOP: i32 = SAFE.y;
/// Room for digits 100 pixels high, or for three lines of words.
const HEIGHT: i32 = 164;
pub const BOTTOM: i32 = TOP + HEIGHT;
const RADIUS: i32 = 36;
const PADDING: i32 = 36;
/// Between the number and the words.
const SPACE: i32 = 40;
pub const WORDS: &str = "Enter this code on your phone. Rear Input cancels.";
/// The width of these words in three lines, and from one line to the next.
pub const WIDTH: i32 = 353;
const LINE: i32 = 42;
/// A longer number has smaller digits.
const LARGE: usize = 4;

pub struct Pin {
    number: String,
}

impl Pin {
    fn font(&self) -> &'static Font {
        let is_short = self.number.len() <= LARGE;
        if is_short && self.number.bytes().all(|digit| digit.is_ascii_digit()) {
            &NUMBER
        } else {
            &TITLE
        }
    }
}

impl Element for Pin {
    type State = String;

    fn new(number: &String, _: Instant) -> Self {
        let number = number.clone();
        Self { number }
    }

    fn follow(&mut self, number: Option<&String>, now: Instant) -> Step {
        let Some(number) = number.filter(|number| **number != self.number) else {
            return Step::default();
        };
        let before = self.area();
        *self = Self::new(number, now);
        Step {
            again: vec![before.around(self.area())],
            next: None,
        }
    }

    fn area(&self) -> Area {
        let number = self.font().width(&self.number);
        let width = 2 * PADDING + number + SPACE + WIDTH;
        Area::new(RIGHT - width, TOP, width, HEIGHT)
    }

    fn way(&self) -> (i32, i32) {
        (0, -32)
    }

    fn draw(&self, canvas: &mut Canvas) {
        let (area, font) = (self.area(), self.font());
        panel(canvas, area, RADIUS);
        let middle = area.y + area.height / 2;
        let line = middle + font.capital / 2;
        canvas.text(font, area.x + PADDING, line, WHITE, &self.number);
        let lines = SMALL.lines(say(WORDS), WIDTH, 3);
        let first = middle + SMALL.capital / 2 - LINE * (lines.len() as i32 - 1) / 2;
        for (line, y) in lines.iter().zip((first..).step_by(LINE as usize)) {
            canvas.text(&SMALL, RIGHT - PADDING - WIDTH, y, SOFT, line);
        }
    }
}
