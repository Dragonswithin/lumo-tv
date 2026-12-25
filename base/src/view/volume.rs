// SPDX-License-Identifier: GPL-2.0-or-later
//! The volume: a tall bar at the right edge that fills from below, with its number on
//! top and a loudspeaker at the bottom.
use super::Volume;
use super::part::{Element, Step};
use super::style::{GOLD, INK, MINT, QUIET, SAFE, SOFT, SPEAKER_AREA, WHITE, panel, speaker};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::motion::Glide;
use crate::text::NAME;
use std::time::{Duration, Instant};

/// At the edge, where it covers little of the picture, and between the places of the notice
/// and of the choice.
const PLACE: Area = Area::new(SAFE.right() - 140, 270, 140, 520);
const RADIUS: i32 = 46;
/// The rows of the number, and the middle of the loudspeaker.
const NUMBER: Area = Area::new(PLACE.x + 10, PLACE.y + 34, PLACE.width - 20, 46);
const SPEAKER: (i32, i32) = (PLACE.x + 68, PLACE.bottom() - 60);
/// How long the bar takes to its next level.
const FILL: Duration = Duration::from_millis(120);

pub struct Pill {
    volume: Volume,
    level: Glide,
    /// The first row of the fill.
    top: i32,
}

/// The first row of the fill at a level.
fn top(level: f32) -> i32 {
    PLACE.bottom() - (level * PLACE.height as f32 / 100.0).round() as i32
}

/// How many waves come out of the loudspeaker.
fn waves(volume: Volume) -> usize {
    match volume.level {
        0 => 0,
        _ if volume.muted => 0,
        1..50 => 1,
        _ => 2,
    }
}

impl Element for Pill {
    type State = Volume;

    fn new(volume: &Volume, _: Instant) -> Self {
        Self {
            volume: *volume,
            level: Glide::new(volume.level.into(), FILL),
            top: top(volume.level.into()),
        }
    }

    fn follow(&mut self, volume: Option<&Volume>, now: Instant) -> Step {
        let volume = *volume.unwrap_or(&self.volume);
        let old = std::mem::replace(&mut self.volume, volume);
        let top = top(self.level.toward(volume.level.into(), now));
        let before = std::mem::replace(&mut self.top, top);
        let mut again = Vec::new();
        if volume.muted != old.muted {
            again.push(PLACE);
        }
        if volume.level != old.level {
            again.push(NUMBER);
        }
        if waves(volume) != waves(old) {
            again.push(SPEAKER_AREA.moved(SPEAKER.0, SPEAKER.1));
        }
        if top != before {
            let height = (top - before).abs();
            again.push(Area::new(PLACE.x, top.min(before), PLACE.width, height));
        }
        Step {
            again,
            next: self.level.moves(now).then_some(now),
        }
    }

    fn area(&self) -> Area {
        PLACE
    }

    fn way(&self) -> (i32, i32) {
        (40, 0)
    }

    fn draw(&self, canvas: &mut Canvas) {
        let Volume { level, muted } = self.volume;
        let empty = Area::new(PLACE.x, PLACE.y, PLACE.width, self.top - PLACE.y);
        let full = Area::new(PLACE.x, self.top, PLACE.width, PLACE.bottom() - self.top);
        panel(canvas, PLACE, RADIUS);
        let fill = if muted { QUIET } else { MINT };
        canvas.within(full, |canvas| {
            canvas.rounded(PLACE, RADIUS, fill);
        });
        // What the fill reaches changes its color exactly at the edge of the fill.
        let number = level.to_string();
        let x = PLACE.x + (PLACE.width - NAME.width(&number)) / 2;
        let waves = waves(self.volume);
        for (area, on) in [(empty, false), (full, true)] {
            let (text, icon) = match (muted, on) {
                (true, _) => (SOFT, GOLD),
                (false, true) => (INK, INK),
                (false, false) => (WHITE, WHITE),
            };
            canvas.within(area, |canvas| {
                canvas.text(&NAME, x, PLACE.y + 38 + NAME.capital, text, &number);
                canvas.moved(SPEAKER.0, SPEAKER.1, |canvas| {
                    speaker(canvas, icon, waves);
                });
            });
        }
    }
}
