// SPDX-License-Identifier: GPL-2.0-or-later
//! The screen while Lumo Player plays music: what it is, how far it has come and what follows.
//!
//! There is no picture below it, so it is opaque and stays for as long as the music does. Each
//! second only the line with the time changes, see `changes`. The drawing at the left is the same
//! for every song, because the decoder of the TV reads films and not the pictures of albums.
use super::{Area, Canvas, INK, MINT, SAFE, SOFT, WHITE, right};
use crate::language;
use crate::shape::{circle, convex};
use crate::text::{BODY, LABEL, NAME, SMALL};
use crate::view::style::{DIM, QUIET};
use lumo_line::player::{Film, State};
use std::time::Duration;

const SIGN: Area = Area::new(SAFE.x, 312, 300, 300);
const LEFT: i32 = SIGN.right() + 64;
const WIDTH: i32 = SAFE.right() - LEFT;
/// The bar, and the times below it.
const PROGRESS: Area = Area::new(SAFE.x, 700, SAFE.width, 86);
const HINT: &str =
    "Left or Right changes the song. Up or Down shows all songs. OK plays or pauses. Back stops.";

/// Everything but the time that goes by.
pub(super) fn changes(before: &Film, now: &Film) -> Area {
    let still = Film {
        position: now.position,
        taken: now.taken,
        ..before.clone()
    };
    if still == *now {
        PROGRESS
    } else {
        Area::SCREEN
    }
}

/// Two notes under one beam.
fn sign(canvas: &mut Canvas) {
    canvas.rounded(SIGN, 40, QUIET);
    let [x, y] = [SIGN.x + 150, SIGN.y + 150].map(|middle| middle as f32);
    for (dx, dy) in [(-46.0, 62.0), (54.0, 42.0)] {
        canvas.draw(SIGN, MINT, circle(x + dx, y + dy, 27.0));
    }
    let bar = |[left, top, right, bottom]: [f32; 4], slope: f32| {
        convex([
            (x + left, y + top),
            (x + right, y + top - slope),
            (x + right, y + bottom - slope),
            (x + left, y + bottom),
        ])
    };
    canvas.draw(SIGN, MINT, bar([-31.0, -70.0, -19.0, 62.0], 0.0));
    canvas.draw(SIGN, MINT, bar([69.0, -84.0, 81.0, 42.0], 0.0));
    canvas.draw(SIGN, MINT, bar([-31.0, -70.0, 81.0, -40.0], 20.0));
}

fn progress(canvas: &mut Canvas, film: &Film, clock: impl Fn(Duration) -> String) {
    let track = Area::new(PROGRESS.x, PROGRESS.y, PROGRESS.width, 10);
    canvas.rounded(track, 5, QUIET);
    let baseline = PROGRESS.y + 66;
    canvas.text(&BODY, track.x, baseline, WHITE, &clock(film.position));
    let Some(length) = film.length.filter(|length| !length.is_zero()) else {
        return;
    };
    let part = film.position.min(length).as_millis() * track.width as u128;
    let width = (part / length.as_millis().max(1)) as i32;
    if width > 0 {
        canvas.rounded(Area { width, ..track }, 5.min(width / 2), MINT);
    }
    right(canvas, &BODY, track.right(), baseline, SOFT, &clock(length));
}

pub(super) fn draw(canvas: &mut Canvas, film: &Film, clock: impl Fn(Duration) -> String) {
    canvas.rounded(Area::SCREEN, 0, INK);
    progress(canvas, film, clock);
    if canvas.visible(SIGN).is_empty() {
        // Only a second has gone by.
        return;
    }
    sign(canvas);
    let state = language::say(match film.state {
        State::Opening => "Opening…",
        State::Plays => "Playing",
        State::Waits => "Buffering…",
        State::Paused => "Paused",
    });
    canvas.text(&BODY, LEFT, SIGN.y + 48, MINT, state);
    let mut baseline = SIGN.y + 130;
    for line in NAME.lines(&film.title, WIDTH, 2) {
        canvas.text(&NAME, LEFT, baseline, WHITE, &line);
        baseline += 66;
    }
    let about = LABEL.fit(&film.about, WIDTH);
    canvas.text(&LABEL, LEFT, baseline + 4, SOFT, &about);
    if let Some(next) = &film.next {
        let next = language::tell(&format!("Next: {next}"));
        let next = BODY.fit(&next, SAFE.width);
        canvas.text(&BODY, SAFE.x, 880, SOFT, &next);
    }
    let hint = SMALL.fit(language::say(HINT), SAFE.width);
    canvas.text(&SMALL, SAFE.x, SAFE.bottom() - 12, DIM, &hint);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_fit_in_all_languages() {
        for lang in language::Language::ALL {
            language::speak(lang, || {
                let hint = language::say(HINT);
                assert!(SMALL.width(hint) <= SAFE.width, "{hint}");
                assert!(language::tell("Next: Noon").ends_with(" Noon"));
                assert_eq!(language::check::missing(), Vec::<String>::new());
            });
        }
    }
}
