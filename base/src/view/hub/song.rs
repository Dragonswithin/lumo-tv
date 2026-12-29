// SPDX-License-Identifier: GPL-2.0-or-later
//! The screen while Lumo Player plays music or a book: what it is, how far it has come and what
//! follows.
//!
//! There is no picture below it, so it is opaque and stays for as long as the music does. Each
//! second only the line with the time changes, see `changes`. At the left is the cover, if Player has
//! brought one, and otherwise the same drawing for every song or book.
use super::poster::{paint, place};
use super::{Area, Canvas, INK, MINT, SAFE, SOFT, WHITE, right};
use crate::language;
use crate::shape::{circle, convex};
use crate::text::{BODY, LABEL, NAME, SMALL};
use crate::view::style::{DIM, QUIET};
use lumo_line::player::{Content, Film, State, art::Art};
use std::time::Duration;

const SIGN: Area = Area::new(SAFE.x, 312, 300, 300);
/// The lower edge of a cover. The words beside it are at the same height as beside the drawing.
const GROUND: i32 = 640;
/// Everything above the bar.
const ABOVE: Area = Area::new(0, 0, SAFE.right(), 690);
const GAP: i32 = 64;
/// The bar, and the times below it.
const PROGRESS: Area = Area::new(SAFE.x, 700, SAFE.width, 86);
const HINT: &str =
    "Left or Right changes the song. Up or Down shows all songs. OK plays or pauses. Back stops.";
const BOOK: &str =
    "OK plays or pauses. Left or Right skips 10 s. Up or Down shows all chapters. Back stops.";

/// Everything but the time that goes by.
pub(super) fn changes(before: &Film, now: &Film, arts: [Option<&Art>; 2]) -> Area {
    let still = Film {
        position: now.position,
        taken: now.taken,
        ..before.clone()
    };
    if still == *now && arts[0] == arts[1] {
        PROGRESS
    } else {
        Area::SCREEN
    }
}

/// Two notes under one beam, or an open book.
fn sign(canvas: &mut Canvas, kind: Content) {
    canvas.rounded(SIGN, 40, QUIET);
    let [x, y] = [SIGN.x + 150, SIGN.y + 150].map(|middle| middle as f32);
    if kind == Content::Chapter {
        // Each page from its upper left corner on, in the direction of a clock.
        for page in [
            [(-92.0, -68.0), (-6.0, -48.0), (-6.0, 68.0), (-92.0, 48.0)],
            [(6.0, -48.0), (92.0, -68.0), (92.0, 48.0), (6.0, 68.0)],
        ] {
            let page = page.map(|(dx, dy)| (x + dx, y + dy));
            canvas.draw(SIGN, MINT, convex(page));
        }
        return;
    }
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

pub(super) fn draw(
    canvas: &mut Canvas,
    film: &Film,
    art: Option<&Art>,
    clock: impl Fn(Duration) -> String,
) {
    canvas.rounded(Area::SCREEN, 0, INK);
    progress(canvas, film, clock);
    if canvas.visible(ABOVE).is_empty() {
        // Only a second has gone by.
        return;
    }
    let sign = match art.filter(|art| !art.is_none()) {
        Some(art) => {
            paint(canvas, SAFE.x, GROUND, art, 1.0);
            place(SAFE.x, GROUND, art)
        }
        None => {
            sign(canvas, film.kind);
            SIGN
        }
    };
    let left = sign.right() + GAP;
    let width = SAFE.right() - left;
    let state = language::say(match film.state {
        State::Opening => "Opening…",
        State::Plays => "Playing",
        State::Waits => "Buffering…",
        State::Paused => "Paused",
    });
    canvas.text(&BODY, left, SIGN.y + 48, MINT, state);
    let mut baseline = SIGN.y + 130;
    for line in NAME.lines(&film.title, width, 2) {
        canvas.text(&NAME, left, baseline, WHITE, &line);
        baseline += 66;
    }
    let about = LABEL.fit(&film.about, width);
    canvas.text(&LABEL, left, baseline + 4, SOFT, &about);
    if let Some(next) = &film.next {
        let next = language::tell(&format!("Next: {next}"));
        let next = BODY.fit(&next, SAFE.width);
        canvas.text(&BODY, SAFE.x, 880, SOFT, &next);
    }
    let hint = if film.kind == Content::Chapter {
        BOOK
    } else {
        HINT
    };
    let hint = SMALL.fit(language::say(hint), SAFE.width);
    canvas.text(&SMALL, SAFE.x, SAFE.bottom() - 12, DIM, &hint);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_fit_in_all_languages() {
        for lang in language::Language::ALL {
            language::speak(lang, || {
                for hint in [HINT, BOOK] {
                    let hint = language::say(hint);
                    assert!(SMALL.width(hint) <= SAFE.width, "{hint}");
                }
                assert!(language::tell("Next: Noon").ends_with(" Noon"));
                assert_eq!(language::check::missing(), Vec::<String>::new());
            });
        }
    }
}
