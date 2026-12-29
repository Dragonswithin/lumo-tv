// SPDX-License-Identifier: GPL-2.0-or-later
//! The hardware picture is behind the layer. Leave it untouched
//! except for the captions and, briefly, the position and controls.
//! Music has no picture. `song` draws its screen.
use super::{Area, Canvas, INK, MINT, SAFE, SOFT, WHITE, song};
use crate::language;
use crate::text::{BODY, LABEL, SMALL};
use crate::tv::PlayerPicture;
use crate::view::style::{GLASS, QUIET, THICK_GLASS};
use lumo_line::player::{Film, State};
use std::time::Duration;

const BAR: Area = Area::new(SAFE.x, SAFE.bottom() - 196, SAFE.width, 196);
const INSIDE: i32 = 36;
const HINT: &str =
    "OK plays or pauses. Left or Right skips 10 s. Up or Down selects tracks. Back stops.";
const ROW: i32 = 56;

fn captions(picture: &PlayerPicture) -> Area {
    if picture.words.is_empty() {
        return Area::default();
    }
    let bottom = if picture.bar.is_some() {
        BAR.y - 16
    } else {
        SAFE.bottom()
    };
    Area::new(SAFE.x, bottom - ROW * 3, SAFE.width, ROW * 3)
}

/// A clock change can never cost a whole screen. Moving subtitles up
/// for the bar must also erase their old position.
pub(super) fn changes(before: &PlayerPicture, now: &PlayerPicture) -> Option<Area> {
    if before.visible != now.visible {
        return Some(Area::SCREEN);
    }
    let arts = [before, now].map(|picture| picture.art.as_deref());
    if let (Some(before), Some(now)) = (&before.bar, &now.bar)
        && !(before.has_pictures() && now.has_pictures())
    {
        return (before != now || arts[0] != arts[1]).then(|| song::changes(before, now, arts));
    }
    let mut changed = Area::default();
    if before.bar != now.bar {
        changed = BAR;
    }
    if before.words != now.words || before.bar.is_some() != now.bar.is_some() {
        changed = changed.around(captions(before)).around(captions(now));
    }
    (!changed.is_empty()).then_some(changed)
}

fn clock(time: Duration) -> String {
    let s = time.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn controls(canvas: &mut Canvas, film: &Film) {
    if canvas.visible(BAR).is_empty() {
        return;
    }
    let left = BAR.x + INSIDE;
    let width = BAR.width - 2 * INSIDE;
    let baseline = BAR.y + 61;
    canvas.rounded(BAR, 28, GLASS);
    let state = language::say(match film.state {
        State::Opening => "Opening…",
        State::Plays => "Playing",
        State::Waits => "Buffering…",
        State::Paused => "Paused",
    });
    let mut time = clock(film.position);
    if let Some(end) = film.length {
        time.push_str(&format!(" / {}", clock(end)));
    }
    let time = BODY.fit(&time, width / 3);
    let start = left + BODY.width(state) + 38;
    let finish = left + width - BODY.width(&time);
    canvas.text(&BODY, left, baseline, MINT, state);
    canvas.text(
        &LABEL,
        start,
        baseline,
        WHITE,
        &LABEL.fit(&film.title, finish - start - 36),
    );
    canvas.text(&BODY, finish, baseline, WHITE, &time);
    let track = Area::new(left, BAR.y + 93, width, 10);
    canvas.rounded(track, 5, QUIET);
    if let Some(length) = film.length.filter(|t| !t.is_zero()) {
        let part = film.position.min(length).as_millis();
        let extent = (part * width as u128 / length.as_millis().max(1)) as i32;
        if extent > 0 {
            canvas.rounded(
                Area {
                    width: extent,
                    ..track
                },
                5.min(extent / 2),
                MINT,
            );
        }
    }
    let words = SMALL.fit(language::say(HINT), width);
    canvas.text(&SMALL, left, BAR.y + 156, SOFT, &words);
}

pub(super) fn draw(canvas: &mut Canvas, picture: &PlayerPicture) {
    if let Some(film) = picture.bar.as_ref().filter(|film| !film.has_pictures()) {
        return song::draw(canvas, film, picture.art.as_deref(), clock);
    }
    if picture.visible {
        canvas.clear(Area::SCREEN);
    } else {
        // A seek has not produced its own first picture yet.
        canvas.rounded(Area::SCREEN, 0, INK);
    }
    if let Some(film) = &picture.bar {
        controls(canvas, film);
    }
    let area = captions(picture);
    if canvas.visible(area).is_empty() {
        return;
    }
    let width = area.width - 2 * INSIDE;
    let words = &picture.words;
    let font = if words.iter().all(|line| BODY.width(line) <= width) {
        &BODY
    } else {
        &SMALL
    };
    let mut rows = Vec::new();
    // Respect line breaks. Leave one line for each remaining cue line.
    for (i, line) in words.iter().take(3).enumerate() {
        let reserve = words.len().min(3) - i - 1;
        rows.extend(font.lines(line, width, 3 - rows.len() - reserve));
    }
    let first = area.bottom() - ROW * rows.len() as i32;
    for (i, line) in rows.iter().enumerate() {
        let x = area.x + (area.width - font.width(line)) / 2;
        let y = first + i as i32 * ROW;
        canvas.rounded(
            Area::new(x - 18, y, font.width(line) + 36, ROW - 3),
            10,
            THICK_GLASS,
        );
        canvas.text(font, x, y + 39, WHITE, line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_controls_fit_in_all_languages() {
        assert_eq!(clock(Duration::from_secs(9)), "0:09");
        assert_eq!(clock(Duration::from_secs(7405)), "2:03:25");
        for lang in language::Language::ALL {
            language::speak(lang, || {
                assert!(SMALL.width(language::say(HINT)) <= BAR.width - 2 * INSIDE);
                for state in ["Opening…", "Paused", "Playing", "Buffering…"] {
                    assert!(BODY.width(language::say(state)) < 400);
                }
                assert_eq!(language::check::missing(), Vec::<String>::new());
            });
        }
    }
}
