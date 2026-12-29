// SPDX-License-Identifier: GPL-2.0-or-later
//! The first thing after switching on: Lumo's four bars rise, and its name appears next
//! to them.
use super::part::{Element, Step};
use super::style::{MINT, WHITE};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::color::with_alpha;
use crate::text::LOGO;
use std::time::Instant;

/// The heights of the bars, their width, and the way from one to the next.
const BARS: [i32; 4] = [84, 148, 116, 64];
const WIDTH: i32 = 32;
const PITCH: i32 = 45;

/// The same mark beside a title or on an input card.
pub(super) fn mark(canvas: &mut Canvas, x: i32, bottom: i32, height: i32, color: u32) {
    let scale = |size| (size * height + BARS[1] / 2) / BARS[1];
    let width = scale(WIDTH);
    for (i, bar) in BARS.into_iter().enumerate() {
        let h = scale(bar);
        canvas.rounded(
            Area::new(x + scale(PITCH * i as i32), bottom - h, width, h),
            width / 2,
            color,
        );
    }
}
/// Between the bars and the name.
const SPACE: i32 = 50;
/// The last row of the bars.
const BOTTOM: i32 = 600;
/// In milliseconds: how long a bar rises, how much later the next one starts, and when
/// the name starts and is there.
const RISE: f32 = 320.0;
const LATER: f32 = 60.0;
const NAME: (f32, f32) = (160.0, 460.0);

pub struct Logo {
    since: Instant,
    /// How long the logo has been there, in milliseconds.
    passed: f32,
}

impl Element for Logo {
    type State = ();

    fn new((): &(), now: Instant) -> Self {
        Self {
            since: now,
            passed: 0.0,
        }
    }

    fn follow(&mut self, _: Option<&()>, now: Instant) -> Step {
        let end = NAME.1.max(RISE + LATER * (BARS.len() - 1) as f32);
        if self.passed >= end {
            return Step::default();
        }
        self.passed = (now - self.since).as_secs_f32() * 1000.0;
        Step {
            again: vec![self.area()],
            next: Some(now),
        }
    }

    fn area(&self) -> Area {
        let width = PITCH * 3 + WIDTH + SPACE + LOGO.width("Lumo");
        let height = BARS[1];
        Area::new((1920 - width) / 2, BOTTOM - height, width, height)
    }

    fn way(&self) -> (i32, i32) {
        (0, 0)
    }

    fn draw(&self, canvas: &mut Canvas) {
        let area = self.area();
        for (i, height) in BARS.into_iter().enumerate() {
            let left = 1.0 - (self.passed - LATER * i as f32) / RISE;
            let there = 1.0 - left.clamp(0.0, 1.0).powi(3);
            // A bar begins as a dot.
            let height = WIDTH + ((height - WIDTH) as f32 * there) as i32;
            let bar = Area::new(area.x + PITCH * i as i32, BOTTOM - height, WIDTH, height);
            canvas.rounded(bar, WIDTH / 2, MINT);
        }
        let there = (self.passed - NAME.0) / (NAME.1 - NAME.0);
        let color = with_alpha(WHITE, (there.clamp(0.0, 1.0) * 255.0) as u32);
        let x = area.x + PITCH * 3 + WIDTH + SPACE;
        canvas.text(&LOGO, x, BOTTOM - 10, color, "Lumo");
    }
}
