// SPDX-License-Identifier: GPL-2.0-or-later
//! A pairing code belongs only to the panel. No Page, Scene, keyboard,
//! shared overlay or printable structure ever contains these digits.
use super::style::{SOFT, WHITE, panel};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::language::say;
use crate::text::{NUMBER, SMALL};

const BOX: Area = Area::new(866, 328, 860, 364);

#[derive(Default)]
pub(super) struct Prompt {
    number: Option<u32>,
    changed: bool,
}

impl Prompt {
    pub(super) fn set(&mut self, number: Option<u32>) {
        let number = number.filter(|n| *n < 1_000_000);
        self.changed |= self.number != number;
        self.number = number;
    }

    pub(super) fn visible(&self) -> bool {
        self.number.is_some() || self.changed
    }

    pub(super) fn update(&mut self, areas: &mut Vec<Area>) {
        if std::mem::take(&mut self.changed) {
            areas.push(BOX);
        }
    }

    pub(super) fn draw(&self, canvas: &mut Canvas) {
        let Some(n) = self.number else { return };
        if canvas.visible(BOX).is_empty() {
            return;
        }
        panel(canvas, BOX, 36);
        let digits = format!("{n:06}");
        let x = BOX.x + (BOX.width - NUMBER.width(&digits)) / 2;
        canvas.text(&NUMBER, x, BOX.y + 163, WHITE, &digits);
        let help = say("Type the six digits on the Bluetooth keyboard and press Enter.");
        for (i, line) in SMALL.lines(help, BOX.width - 80, 3).iter().enumerate() {
            let x = BOX.x + (BOX.width - SMALL.width(line)) / 2;
            canvas.text(&SMALL, x, BOX.y + 234 + 42 * i as i32, SOFT, line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{Scene, View};
    use std::time::Instant;

    #[test]
    fn large_digits_fit_and_clear_on_the_first_picture() {
        let now = Instant::now();
        let mut view = View::new();
        let mut canvas = Canvas::new();
        let scene = Scene::default();
        let clear = canvas.pixels();
        let widest = ('0'..='9')
            .map(|d| NUMBER.width(&d.to_string()))
            .max()
            .unwrap();
        assert!(6 * widest <= BOX.width - 80);
        assert!(NUMBER.capital >= 90);
        view.radio_code(Some(23));
        view.draw(&mut canvas, &scene, now);
        assert!(canvas.pixels() != clear && view.radio_prompt());
        view.radio_code(None);
        view.draw(&mut canvas, &scene, now);
        assert!(canvas.pixels() == clear && !view.radio_prompt());
    }
}
