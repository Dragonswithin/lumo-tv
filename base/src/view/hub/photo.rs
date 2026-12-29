// SPDX-License-Identifier: GPL-2.0-or-later
//! A photo of Lumo Player on the whole screen.
//!
//! Player has made its size, so one side has all of the room. What is left is black, as on a panel
//! without a picture, and not the ground of the pages. For a few seconds after a key a panel at the lower
//! edge says which photo it is and what the keys do.
use super::poster::{copy, place};
use super::{Area, Canvas, MINT, SAFE, SOFT, WHITE, right};
use crate::language;
use crate::text::{BODY, LABEL, SMALL};
use crate::tv::{PhotoWords, PlayerPhoto};
use crate::view::style::GLASS;
use std::sync::Arc;

const BLACK: u32 = 0xff00_0000;
const PANEL: Area = Area::new(SAFE.x, SAFE.bottom() - 196, SAFE.width, 196);
const INSIDE: i32 = 36;
const SHOW: &str =
    "Left or Right changes the photo. OK starts a slide show. Back returns to the list.";
const RUNS: &str =
    "Left or Right changes the photo. OK stops the slide show. Back returns to the list.";
const BROKEN: &str = "The server has no picture of this photo.";

/// The part that is not the same as before.
pub(super) fn changes(before: &PlayerPhoto, now: &PlayerPhoto) -> Option<Area> {
    if !Arc::ptr_eq(&before.art, &now.art) && before.art != now.art {
        return Some(Area::SCREEN);
    }
    (before.words != now.words).then_some(PANEL)
}

fn panel(canvas: &mut Canvas, words: &PhotoWords) {
    let left = PANEL.x + INSIDE;
    let width = PANEL.width - 2 * INSIDE;
    let baseline = PANEL.y + 61;
    canvas.rounded(PANEL, 28, GLASS);
    let state = match (words.waits, words.plays) {
        (true, _) => "Opening…",
        (false, true) => "Slide show",
        (false, false) => "",
    };
    let state = language::say(state);
    let [number, count] = words.number;
    let number = format!("{number} / {count}");
    right(canvas, &BODY, left + width, baseline, WHITE, &number);
    let mut start = left;
    if !state.is_empty() {
        canvas.text(&BODY, left, baseline, MINT, state);
        start += BODY.width(state) + 38;
    }
    let room = left + width - BODY.width(&number) - 36 - start;
    let title = LABEL.fit(&words.title, room);
    canvas.text(&LABEL, start, baseline, WHITE, &title);
    let about = BODY.fit(&words.about, width);
    canvas.text(&BODY, left, PANEL.y + 109, SOFT, &about);
    let hint = language::say(if words.plays { RUNS } else { SHOW });
    canvas.text(&SMALL, left, PANEL.y + 160, SOFT, &SMALL.fit(hint, width));
}

pub(super) fn draw(canvas: &mut Canvas, photo: &PlayerPhoto) {
    let art = &photo.art;
    let [width, height] = art.size.map(i32::from);
    let screen = Area::SCREEN;
    let bottom = (screen.height + height) / 2;
    let area = place((screen.width - width) / 2, bottom, art);
    for edge in screen.without(area) {
        canvas.rounded(edge, 0, BLACK);
    }
    if art.is_none() {
        let words = language::say(BROKEN);
        let x = (screen.width - BODY.width(words)) / 2;
        canvas.text(&BODY, x, screen.height / 2, SOFT, words);
    } else {
        copy(canvas, area, art);
    }
    if let Some(words) = photo
        .words
        .as_ref()
        .filter(|_| !canvas.visible(PANEL).is_empty())
    {
        panel(canvas, words);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_fit_in_all_languages() {
        let width = PANEL.width - 2 * INSIDE;
        for lang in language::Language::ALL {
            language::speak(lang, || {
                for hint in [SHOW, RUNS, BROKEN] {
                    let hint = language::say(hint);
                    assert!(SMALL.width(hint) <= width, "{hint}");
                }
                for state in ["Opening…", "Slide show"] {
                    assert!(BODY.width(language::say(state)) < 400);
                }
                assert_eq!(language::check::missing(), Vec::<String>::new());
            });
        }
    }
}
