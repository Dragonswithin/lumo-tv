// SPDX-License-Identifier: GPL-2.0-or-later
//! The picture of a film is behind the layer, or on it below these parts if the TV has to turn the
//! film. Leave it untouched except for the captions and, briefly, the position, the controls, what
//! OK jumps over and, after Info, what the decoder gets.
//! Music has no picture. `song` draws its screen.
use super::{Area, Canvas, INK, MINT, SAFE, SOFT, WHITE, song};
use crate::graphics::{Controls, Overlay};
use crate::language;
use crate::text::{BODY, LABEL, SMALL, TITLE};
use crate::tv::PlayerPicture;
use crate::view::style::{GLASS, QUIET, THICK_GLASS};
use lumo_line::player::format::{Format, Way};
use lumo_line::player::{Film, State, skip::Part};
use std::sync::Arc;
use std::time::Duration;

const BAR: Area = Area::new(SAFE.x, SAFE.bottom() - 196, SAFE.width, 196);
/// So much higher is the bar while it also says what the decoder gets.
const FORMAT: i32 = 170;
const INSIDE: i32 = 36;
const HINT: &str =
    "OK plays, pauses or skips. Left or Right jumps 10 s. Up or Down for tracks. Back stops.";
const FORMAT_HINT: &str = "Info or Back hides this.";
const ROW: i32 = 56;
/// The most that the longest offer needs. It is at the right end, away from most subtitles.
const OFFER: [i32; 2] = [560, 72];

/// Where the bar is, also while it is away.
fn bar(picture: &PlayerPicture) -> Area {
    let has_format = picture
        .bar
        .as_ref()
        .is_some_and(|film| film.format.is_some());
    let more = if has_format { FORMAT } else { 0 };
    Area::new(BAR.x, BAR.y - more, BAR.width, BAR.height + more)
}

fn captions(picture: &PlayerPicture) -> Area {
    if picture.words.is_empty() {
        return Area::default();
    }
    let bottom = if picture.bar.is_some() {
        bar(picture).y - 16
    } else {
        SAFE.bottom()
    };
    Area::new(SAFE.x, bottom - ROW * 3, SAFE.width, ROW * 3)
}

/// Above the bar, also while that is away, so that it does not move under somebody's eyes. Only
/// subtitles over the bar need this place, and then it is above them.
fn offer(picture: &PlayerPicture) -> Area {
    if picture.skip.is_none() {
        return Area::default();
    }
    let below = match picture.bar.is_some() && !picture.words.is_empty() {
        true => captions(picture).y,
        false => bar(picture).y,
    };
    let [width, height] = OFFER;
    Area::new(SAFE.right() - width, below - 16 - height, width, height)
}

fn words(part: Part) -> &'static str {
    match part {
        Part::Intro => "Skip Intro",
        Part::Recap => "Skip Recap",
        Part::Credits => "Skip Credits",
    }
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
        changed = bar(before).around(bar(now));
    }
    if before.words != now.words || captions(before) != captions(now) {
        changed = changed.around(captions(before)).around(captions(now));
    }
    if before.skip != now.skip || offer(before) != offer(now) {
        changed = changed.around(offer(before)).around(offer(now));
    }
    (!changed.is_empty()).then_some(changed)
}

/// A GPU movie occupies the whole layer. Paint the same controls in
/// screen coordinates, never in the rotated video's texture coordinates.
impl Controls {
    /// Set the two extra slots only for a visible local movie. Compare
    /// the Player picture before the Hub takes the new scene. Moving the
    /// pointer alone must not upload all the captions or progress again.
    pub fn plain(
        &mut self,
        picture: Option<&PlayerPicture>,
        changed: bool,
        cursor: Option<Area>,
        draw_cursor: impl FnOnce(&mut Canvas),
    ) {
        let Some(picture) =
            picture.filter(|p| p.visible && p.bar.as_ref().is_none_or(Film::has_pictures))
        else {
            self.0[2..].fill(None);
            return;
        };
        let below = match picture.bar.is_some() {
            true => bar(picture),
            false => Area::default(),
        };
        let strip = below.around(captions(picture)).around(offer(picture));
        paint(&mut self.0[2], strip, changed, |c| draw(c, picture, false));

        // The arrow includes a dark edge that may cross a screen edge.
        let cursor = cursor.filter(|r| r.width <= 64 && r.height <= 64);
        paint(
            &mut self.0[3],
            cursor.unwrap_or_default(),
            false,
            draw_cursor,
        );
    }
}

fn paint(
    slot: &mut Option<Arc<Overlay>>,
    bounds: Area,
    changed: bool,
    draw: impl FnOnce(&mut Canvas),
) {
    let area = bounds.common(Area::SCREEN);
    if area.is_empty() {
        *slot = None;
        return;
    }
    let rect = (
        area.x as usize,
        area.y as usize,
        area.width as usize,
        area.height as usize,
    );
    if !changed && slot.as_ref().is_some_and(|old| old.area == rect) {
        return;
    }
    let mut canvas = Canvas::sized(area);
    canvas.moved(-area.x, -area.y, draw);
    *slot = Some(Arc::new(Overlay {
        area: rect,
        pixels: canvas.pixels(),
    }));
}

fn clock(time: Duration) -> String {
    let s = time.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// What the decoder gets, without its size. A part that nobody knows is not there.
fn details(format: &Format) -> String {
    let rate = format
        .rate
        .map(|rate| language::tell(&format!("{rate} frames per second")));
    let channels = format.channels.map(|count| match count {
        1 => language::say("Mono").to_owned(),
        2 => language::say("Stereo").to_owned(),
        6 | 8 => format!("{}.1", count - 1),
        _ => language::tell(&format!("{count} channels")),
    });
    let sound = format.sound_name().map(|name| match &channels {
        Some(channels) => format!("{name} {channels}"),
        None => name.to_owned(),
    });
    let way = format.way.map(|way| {
        language::say(match way {
            Way::Original => "Plays as it is",
            Way::NewSound => "The server converts the sound",
            Way::Converted => "Converted by the server",
        })
    });
    let all = [
        format.picture_name().map(Into::into),
        rate,
        sound,
        way.map(Into::into),
    ];
    all.into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("   ·   ")
}

fn controls(canvas: &mut Canvas, film: &Film, area: Area) {
    if canvas.visible(area).is_empty() {
        return;
    }
    let left = BAR.x + INSIDE;
    let width = BAR.width - 2 * INSIDE;
    let baseline = BAR.y + 61;
    canvas.rounded(area, 28, GLASS);
    if let Some(format) = &film.format {
        let heading = format.heading().unwrap_or_default();
        canvas.text(
            &TITLE,
            left,
            area.y + 90,
            WHITE,
            &TITLE.fit(&heading, width),
        );
        let details = details(format);
        // Spanish and French need more room for a film that the server changes.
        let font = if BODY.width(&details) <= width {
            &BODY
        } else {
            &SMALL
        };
        canvas.text(font, left, area.y + 146, WHITE, &font.fit(&details, width));
    }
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
    let hint = match film.format {
        Some(_) => FORMAT_HINT,
        None => HINT,
    };
    let words = SMALL.fit(language::say(hint), width);
    canvas.text(&SMALL, left, BAR.y + 156, SOFT, &words);
}

/// The key and what it does. It ends at the right end of its place.
fn invite(canvas: &mut Canvas, place: Area, part: Part) {
    if canvas.visible(place).is_empty() {
        return;
    }
    let words = language::say(words(part));
    let gap = 20;
    let key = BODY.width("OK");
    let width = INSIDE * 2 + key + gap + BODY.width(words);
    let x = place.right() - width;
    let baseline = place.y + 47;
    canvas.rounded(Area { x, width, ..place }, place.height / 2, THICK_GLASS);
    canvas.text(&BODY, x + INSIDE, baseline, MINT, "OK");
    canvas.text(&BODY, x + INSIDE + key + gap, baseline, WHITE, words);
}

pub(super) fn draw(canvas: &mut Canvas, picture: &PlayerPicture, opaque: bool) {
    if let Some(film) = picture.bar.as_ref().filter(|film| !film.has_pictures()) {
        return song::draw(canvas, film, picture.art.as_deref(), clock);
    }
    if picture.visible && !opaque {
        canvas.clear(Area::SCREEN);
    } else {
        // Hide pre-seek frames and the unturned decoder picture.
        canvas.rounded(Area::SCREEN, 0, INK);
    }
    if let Some(film) = &picture.bar {
        controls(canvas, film, bar(picture));
    }
    if let Some(skip) = picture.skip {
        invite(canvas, offer(picture), skip.part);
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
    use lumo_line::cast::{sound, video::Code};

    #[test]
    fn native_strip_matches_the_tv_controls_and_cursor_updates_independently() {
        use lumo_line::player::{Content, skip::Skip};
        let mut controls = Controls::default();
        let mut p = PlayerPicture {
            visible: true,
            first: false,
            words: vec!["A short line.".into()],
            art: None,
            skip: Some(Skip {
                part: Part::Intro,
                from: Duration::ZERO,
                to: Duration::from_secs(27),
            }),
            bar: Some(Film {
                state: State::Paused,
                title: "At the beach".into(),
                about: String::new(),
                position: Duration::from_secs(12),
                length: Some(Duration::from_secs(48)),
                taken: 1,
                item: 1,
                video: true,
                seekable: true,
                captions: Some(true),
                kind: Content::Film,
                next: None,
                art: String::new(),
                skips: vec![],
                format: None,
            }),
        };
        let tip = Area::new(1918, 1079, 42, 50);
        controls.plain(Some(&p), true, Some(tip), |c| c.rounded(tip, 0, WHITE));
        let strip = controls.0[2].as_ref().unwrap();
        let (x, y, w, h) = strip.area;
        assert!(h <= 540 && h > BAR.height as usize);
        let mut full = Canvas::new();
        draw(&mut full, &p, false);
        let reference = full.pixels();
        for (i, row) in strip.pixels.chunks_exact(w).enumerate() {
            let start = (i + y) * crate::WIDTH + x;
            assert_eq!(row, &reference[start..start + w]);
        }
        assert!(strip.pixels.contains(&0));
        let arrow = controls.0[3].as_ref().unwrap();
        assert_eq!(arrow.area, (1918, 1079, 2, 1));
        assert_eq!(arrow.pixels, [WHITE; 2]);
        let first = controls.clone();
        controls.plain(Some(&p), false, Some(tip), |_| panic!("unchanged cursor"));
        assert!(controls == first);
        controls.plain(Some(&p), false, None, |_| panic!("hidden cursor"));
        assert!(Arc::ptr_eq(
            first.0[2].as_ref().unwrap(),
            controls.0[2].as_ref().unwrap()
        ));
        assert!(controls.0[3].is_none());
        p.visible = false;
        controls.plain(Some(&p), true, Some(tip), |_| panic!("hidden movie"));
        assert!(controls == Controls::default());
    }

    #[test]
    fn the_format_says_only_what_somebody_knows() {
        let mut format = Format::default();
        assert_eq!(details(&format), "");
        format.sound = Some(sound::Code::Aac);
        assert_eq!(details(&format), "AAC");
        format.picture = Some(Code::Hevc);
        format.rate = Some(24);
        format.channels = Some(6);
        format.way = Some(Way::Original);
        let words = "HEVC   ·   24 frames per second   ·   AAC 5.1   ·   Plays as it is";
        assert_eq!(details(&format), words);
    }

    #[test]
    fn player_controls_fit_in_all_languages() {
        assert_eq!(clock(Duration::from_secs(9)), "0:09");
        assert_eq!(clock(Duration::from_secs(7405)), "2:03:25");
        for lang in language::Language::ALL {
            language::speak(lang, || {
                assert!(SMALL.width(language::say(HINT)) <= BAR.width - 2 * INSIDE);
                assert!(SMALL.width(language::say(FORMAT_HINT)) <= BAR.width - 2 * INSIDE);
                for way in [Way::Original, Way::NewSound, Way::Converted] {
                    let format = |channels| Format {
                        picture: Some(Code::H264),
                        rate: Some(24),
                        sound: Some(sound::Code::DolbyDigitalPlus),
                        channels: Some(channels),
                        way: Some(way),
                        ..Format::default()
                    };
                    for channels in [1, 2, 5, 6, 8] {
                        let words = details(&format(channels));
                        assert!(SMALL.width(&words) <= BAR.width - 2 * INSIDE, "{words}");
                    }
                }
                for state in ["Opening…", "Paused", "Playing", "Buffering…"] {
                    assert!(BODY.width(language::say(state)) < 400);
                }
                for part in Part::ALL {
                    let width = BODY.width("OK") + BODY.width(language::say(words(part)));
                    assert!(width + 20 + 2 * INSIDE <= OFFER[0], "{lang:?} {part:?}");
                }
                assert_eq!(language::check::missing(), Vec::<String>::new());
            });
        }
    }
}
