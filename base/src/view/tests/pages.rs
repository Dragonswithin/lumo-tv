// SPDX-License-Identifier: GPL-2.0-or-later
//! The rules of the menu: what it leaves free, what moves when, and that its words fit.
use super::*;
use crate::clock::zones;
use crate::input::Input;
use crate::keys::Key;
use crate::settings::time::{AUTOMATIC_TIME, TIME_ZONE};
use crate::settings::{Settings, calibration};
use crate::text::{LABEL, SMALL};
use crate::tv::Tv as RealTv;

/// The panel and the strip of a row that is alone.
const PANEL: Area = Area::new(96, 64, 672, 956);
const STRIP: Area = Area::new(340, 900, 1240, 120);

pub fn level(value: i16, lowest: i16, highest: i16) -> Value {
    Value::Level {
        value,
        lowest,
        highest,
    }
}

/// A page with rows of every kind.
pub fn page(count: usize, focus: usize) -> Page {
    let row = |i: usize| {
        let name = String::from("Medium");
        let value = match i % 8 {
            0 => level(10 + i as i16, 0, 100),
            1 => Value::Switch(i == 9),
            2 => Value::Choice {
                name,
                place: 2,
                count: 4 + i,
            },
            3 => level(-6, -32, 32),
            4 => Value::Page(name),
            5 => Value::Pick {
                chosen: i < 8,
                note: if i < 16 {
                    String::new()
                } else {
                    "7:25 AM".into()
                },
            },
            6 => Value::Action,
            _ => Value::Fact(name),
        };
        Row {
            title: format!("Row {i}"),
            value,
            works: i % 5 != 3,
        }
    };
    Page {
        depth: 1,
        title: "Picture".into(),
        about: "HDMI-1".into(),
        clock: "7:25 AM".into(),
        rows: (0..count).map(row).collect(),
        focus: Some(focus),
        help: format!("These words are about row {focus}."),
        alone: false,
    }
}

/// The same page with the focus on its title.
pub fn on_title(mut page: Page) -> Page {
    page.focus = None;
    page
}

pub fn alone(page: Page) -> Page {
    let alone = true;
    Page { alone, ..page }
}

pub fn scene(page: Page) -> Scene {
    let page = Some(page);
    Scene {
        page,
        ..Scene::default()
    }
}

pub fn at(clock: &str, page: Page) -> Page {
    let clock = clock.into();
    Page { clock, ..page }
}

/// The same page with another value in the row with the focus.
pub fn with(mut page: Page, value: Value) -> Page {
    page.rows[page.focus.unwrap()].value = value;
    page
}

/// All kinds of pages with words that are much too long.
fn crowded() -> Vec<Page> {
    let long = || String::from(LONG);
    let mut crowded = page(30, 0);
    crowded.title = long();
    crowded.about = long();
    crowded.help = long();
    for row in &mut crowded.rows {
        row.title = long();
        match &mut row.value {
            Value::Page(name)
            | Value::Fact(name)
            | Value::Choice { name, .. }
            | Value::Pick { note: name, .. } => *name = long(),
            _ => {}
        }
    }
    let focus = |focus| {
        let mut page = crowded.clone();
        page.focus = Some(focus);
        page
    };
    (0..8).chain([29]).map(focus).collect()
}

#[test]
fn the_menu_leaves_the_picture_free() {
    let volume = [volume(100, false), notice(LONG)].map(|scene| {
        let mut tv = Tv::new();
        tv.rest(&scene);
        tv.changed()
    });
    for page in crowded() {
        for (page, place) in [(page.clone(), PANEL), (alone(page), STRIP)] {
            let mut tv = Tv::new();
            tv.rest(&scene(page));
            assert_eq!(tv.visible(), place);
            assert_eq!(place.around(SAFE), SAFE);
            // It comes from outside of its place, but not over the volume.
            let coming = tv.changed();
            for other in volume {
                assert!(coming.common(other).is_empty(), "{coming:?} {other:?}");
            }
        }
    }
}

#[test]
fn the_focus_is_always_in_the_list() {
    for count in 0..=30 {
        for focus in 0..count {
            let bar = sheet::Sheet::new(&page(count, focus)).bar();
            assert!(
                bar.y >= 212 && bar.bottom() <= 800,
                "{count} {focus} {bar:?}"
            );
            // In the middle, if there is more on both sides.
            if focus >= 3 && focus + 4 < count {
                assert_eq!(bar.y, 212 + 3 * 84);
            }
        }
    }
    // A page without rows has no bar.
    assert!(sheet::Sheet::new(&page(0, 0)).bar().is_empty());
}

#[test]
fn only_an_arrow_shows_that_there_are_more_rows() {
    for (focus, first) in [(0, 0), (2, 0), (15, 12), (29, 23)] {
        let long = page(30, focus);
        let short = Page {
            rows: long.rows[first..first + 7].to_vec(),
            focus: Some(focus - first),
            ..long.clone()
        };
        let [long, short] = [long, short].map(|page| {
            let mut tv = Tv::new();
            tv.rest(&scene(page));
            tv
        });
        let arrows = |tv: &Tv| {
            let places = [208, 797].map(|y| Area::new(408, y, 48, 18));
            places.map(|place| tv.part(place).contains(&style::SOFT))
        };
        assert_eq!(arrows(&long), [first > 0, first < 23], "{focus}");
        assert_eq!(arrows(&short), [false; 2]);
        // Between the arrows both look the same, so a faint row has no effect now.
        let rows = Area::new(PANEL.x, 226, PANEL.width, 571);
        assert!(long.part(rows) == short.part(rows), "{focus}");
    }
}

#[test]
fn the_title_can_have_the_focus() {
    for (depth, count) in [(0, 0), (0, 5), (1, 0), (1, 30)] {
        for about in ["", "HDMI-1"] {
            let mut page = on_title(page(count, 0));
            page.depth = depth;
            page.about = about.into();
            let bar = sheet::Sheet::new(&page).bar();
            assert!(bar.y > PANEL.y + 14 && bar.bottom() < 212, "{bar:?}");
            // The bar is all around the words.
            let mut tv = Tv::new();
            tv.rest(&scene(page));
            let pixels = tv.canvas.pixels();
            let bright = pixels[bar.y as usize * crate::WIDTH + 400];
            let edges = [bar.y, bar.bottom() - 1].map(|y| {
                let row = &pixels[y as usize * crate::WIDTH..];
                row[bar.x as usize + 30..bar.right() as usize - 30]
                    .iter()
                    .all(|pixel| *pixel == bright)
            });
            assert_eq!(edges, [true; 2]);
            tv.rest(&Scene::default());
            assert!(tv.is_clear());
        }
    }
}

#[test]
fn the_time_is_there_if_the_title_leaves_room() {
    let picture = |page: &Page| {
        let mut tv = Tv::new();
        tv.rest(&scene(page.clone()));
        tv.part(Area::new(PANEL.x, PANEL.y + 30, PANEL.width, 60))
    };
    // The first and the last column in which two pictures differ.
    let columns = |one: &[u32], two: &[u32]| {
        let width = PANEL.width as usize;
        let differ = |x: &usize| {
            (0..one.len())
                .skip(*x)
                .step_by(width)
                .any(|i| one[i] != two[i])
        };
        let first = (0..width).find(differ)?;
        Some((first, (0..width).rfind(differ)?))
    };
    let mut there = Vec::new();
    for letters in 0..30 {
        let mut page = page(3, 0);
        let empty = picture(&at(
            "",
            Page {
                title: String::new(),
                ..page.clone()
            },
        ));
        page.title = "m".repeat(letters);
        let without = picture(&at("", page.clone()));
        let title = columns(&empty, &without).map_or(0, |(_, last)| last);
        let clock = columns(&without, &picture(&at("12:59 PM", page)));
        if let Some((first, last)) = clock {
            assert!(first > title + 30, "{letters}: {first} {title}");
            // It ends where the room for words does. A letter has a little space there.
            assert!((620..628).contains(&last), "{last}");
        }
        there.push(clock.is_some());
    }
    let first_without = there.iter().position(|there| !there).unwrap();
    assert!((5..20).contains(&first_without), "{first_without}");
    assert!(!there[first_without..].contains(&true));
    // On the first page the sign that closes the menu has the same place.
    for (depth, is_there) in [(0, false), (1, true)] {
        let page = on_title(Page {
            depth,
            ..page(3, 0)
        });
        let differ = picture(&at("", page.clone())) != picture(&page);
        assert_eq!(differ, is_there);
    }
}

#[test]
fn a_change_is_in_the_next_picture_and_done_soon() {
    let start = || page(12, 0);
    let mut deeper = page(5, 1);
    deeper.depth = 2;
    let mut renamed = start();
    renamed.rows[4].title = "Another name".into();
    let steps = [
        (start(), page(12, 1), 300),
        (start(), page(12, 11), 300),
        (start(), on_title(start()), 170),
        (page(12, 11), on_title(start()), 300),
        (on_title(start()), start(), 300),
        (start(), with(start(), level(11, 0, 100)), 170),
        (start(), with(start(), level(100, 0, 100)), 170),
        (page(12, 1), with(page(12, 1), Value::Switch(true)), 170),
        (start(), renamed, 0),
        (start(), at("12:59 PM", start()), 0),
        (at("", start()), start(), 0),
        (start(), alone(start()), 230),
        (alone(start()), start(), 230),
        // The help goes on behind the scenes.
        (alone(start()), alone(page(12, 1)), 300),
        (start(), deeper.clone(), 250),
        (deeper, start(), 250),
    ];
    for (before, after, longest) in steps {
        let mut tv = Tv::new();
        tv.rest(&scene(before.clone()));
        tv.changed();
        let old = tv.canvas.pixels();
        tv.view.draw(&mut tv.canvas, &scene(after.clone()), tv.now);
        let new = tv.canvas.pixels();
        let first = new.iter().zip(&old).filter(|(a, b)| a != b);
        assert!(first.count() > 200, "{before:?} {after:?}");
        let took = tv.rest(&scene(after.clone())).as_millis();
        assert!(took <= longest, "{took} ms, {before:?} {after:?}");
        // A resting page is not drawn again.
        tv.changed();
        assert_eq!(tv.view.draw(&mut tv.canvas, &scene(after), tv.now), None);
        assert!(tv.changed().is_empty());
    }
}

#[test]
fn most_pixels_stay_the_same_while_the_menu_moves() {
    let mut deeper = page(9, 1);
    deeper.depth = 2;
    // If it faded, all of the panel would change in each of eleven pictures.
    let steps = [
        ("it opens", scene(page(12, 0)), 2.0),
        ("a page below", scene(deeper), 1.8),
        ("and back", scene(page(12, 0)), 2.8),
        ("a row alone", scene(alone(page(12, 0))), 4.8),
        ("and back", scene(page(12, 0)), 4.3),
        ("it closes", Scene::default(), 1.7),
    ];
    let mut tv = Tv::new();
    for (step, scene, most) in steps {
        let written = tv.written(&scene);
        let panels = written as f32 / (PANEL.width * PANEL.height) as f32;
        assert!(panels < most, "{step}: {panels}");
    }
}

#[test]
fn the_help_waits_until_the_focus_rests() {
    let mut tv = Tv::new();
    tv.rest(&scene(page(20, 0)));
    // Everything below the arrow of the list and inside of the rim.
    let has_words = |tv: &Tv| {
        let pixels = tv.canvas.pixels();
        let mut rows = pixels
            .chunks(crate::WIDTH)
            .skip(816)
            .take(156)
            .map(|row| &row[100..760]);
        let ground = pixels[816 * crate::WIDTH + 100];
        rows.any(|row| row.iter().any(|pixel| *pixel != ground))
    };
    assert!(has_words(&tv));
    // Somebody holds Down: a new row every 90 ms.
    let start = tv.now;
    for focus in 1..12 {
        for _ in 0..5 {
            tv.view
                .draw(&mut tv.canvas, &scene(page(20, focus)), tv.now);
            // The old words need a moment to go.
            let passed = (tv.now - start).as_millis();
            assert!(if passed == 0 {
                has_words(&tv)
            } else {
                passed < 90 || !has_words(&tv)
            });
            tv.now += Duration::from_millis(18);
        }
    }
    tv.rest(&scene(page(20, 11)));
    assert!(has_words(&tv));
}

#[test]
fn a_row_that_is_alone_is_drawn_only_while_it_moves() {
    let mut tv = Tv::new();
    let next = scene(alone(page(12, 2)));
    tv.rest(&scene(alone(page(12, 0))));
    tv.changed();
    for _ in 0..11 {
        tv.view.draw(&mut tv.canvas, &next, tv.now);
        tv.now += PICTURE;
    }
    assert_eq!(tv.changed(), STRIP);
    tv.rest(&next);
    assert!(tv.changed().is_empty());
}

/// Look at every row of the open page and at all pages below it.
fn walk(tv: &mut RealTv, now: Instant, seen: &mut Vec<String>) {
    let page = |tv: &RealTv| tv.menu().expect("the menu is open").page(tv);
    let press = |tv: &mut RealTv, key| {
        tv.press(key, now);
        tv.release();
    };
    let here = page(tv);
    if seen.contains(&here.title) {
        return;
    }
    seen.push(here.title.clone());
    let room = sheet::WIDTH;
    assert!(
        LABEL.width(&here.title) <= room - sheet::SIGN,
        "{}",
        here.title
    );
    assert!(SMALL.width(&here.about) <= room, "{}", here.about);
    for _ in 0..here.rows.len() {
        let here = page(tv);
        let lines = SMALL.lines(&here.help, room, usize::MAX).len();
        assert!(lines <= sheet::LINES, "{lines} lines: {}", here.help);
        let row = here.row().unwrap();
        assert_fits(row);
        if row.works && matches!(row.value, Value::Page(_) | Value::Choice { .. }) {
            press(tv, Key::Ok);
            if let Value::Choice { place, count, .. } = row.value {
                // The page below has the names of all values.
                for value in page(tv).rows {
                    let mut name = value.title;
                    if row.title == "Picture Mode" {
                        // This is what it looks like after a change.
                        name = format!("{}*", name.trim_end_matches('*'));
                    }
                    let value = Value::Choice { name, place, count };
                    assert_fits(&Row {
                        value,
                        ..row.clone()
                    });
                }
            }
            walk(tv, now, seen);
            press(tv, Key::Back);
            // Where somebody can type, this takes a letter away as long as there is one.
            while tv.menu().is_some_and(|menu| menu.keyboard().is_some()) {
                press(tv, Key::Back);
            }
        }
        press(tv, Key::Down);
    }
}

/// A row shows its title and its value in full.
fn assert_fits(row: &Row) {
    let (_, words) = row::LISTED.fit(row, PANEL.width - 28);
    assert_eq!(words.title, row.title);
    assert!(!words.value.contains('…'), "{words:?}");
}

#[test]
fn all_words_of_the_menu_fit() {
    let now = Instant::now();
    // The rows of a page with changes say so.
    let mut tuned = Settings::default();
    for setting in calibration::all() {
        let input = Input::ALL[0];
        let changed = i16::from(tuned.value(setting, input) == 0);
        tuned.set(setting, input, changed);
    }
    // The longest day, and the longest time.
    let late = Duration::from_secs(1_790_812_740);
    let zone = |part: usize| {
        let mut settings = Settings::default();
        let zone = zones::PARTS[part].values().end - 1;
        settings.set(&TIME_ZONE, Input::ALL[0], zone);
        // With the pages that set the clock by hand.
        settings.set(&AUTOMATIC_TIME, Input::ALL[0], 1);
        (settings, Some(late))
    };
    let mut all = vec![(tuned, None), (Settings::default(), None)];
    all.extend((0..zones::PARTS.len()).map(zone));
    for (settings, time) in all {
        let mut tv = RealTv::new(settings, now);
        tv.tell_time(time, now);
        tv.found_original();
        tv.press(Key::Menu, now);
        tv.release();
        let mut seen = Vec::new();
        walk(&mut tv, now, &mut seen);
        assert!(seen.len() > 30, "{seen:?}");
        assert!(
            seen.iter().any(|title| title == "Original System"),
            "{seen:?}"
        );
    }
    // The longest pairs that Lumo Remote has names for.
    for (title, name) in [
        ("Auto Brightness Control", "Medium"),
        ("Reset to Factory Settings", ""),
        ("Reduce Motion Blur", "120 minutes"),
        ("Picture Mode", "Calibrated Dark*"),
        ("Color Temperature", "Computer"),
    ]
    .into_iter()
    .chain(zones::NAMES.map(|name| (TIME_ZONE.title, name)))
    {
        assert_fits(&Row {
            title: title.into(),
            value: Value::Page(name.into()),
            works: true,
        });
    }
}

#[test]
fn the_terms_of_google_fit_on_their_page() {
    use crate::settings::cast::GOOGLE_TERMS;
    use crate::settings::general::{CURRENT_INPUT, NETWORK};
    let now = Instant::now();
    let mut tv = RealTv::new(Settings::default(), now);
    tv.found(vec![&NETWORK, &GOOGLE_TERMS]);
    tv.change(&CURRENT_INPUT, 5, now);
    let mut seen = Vec::new();
    walk(&mut tv, now, &mut seen);
    assert_eq!(seen, ["Use Chromecast?"]);
}

#[test]
fn only_volume_and_notice_are_beside_the_menu() {
    let full = || Scene {
        volume: volume(100, false).volume,
        notice: notice(LONG).notice,
        label: label(socket(1, None, State::Connected)).label,
        choice: choice(None, 1, 2).choice,
        trouble: trouble(State::Empty).trouble,
        ..Scene::default()
    };
    let menu = Scene {
        page: Some(page(12, 0)),
        ..full()
    };
    let mut tv = Tv::new();
    for scene in [&full(), &menu, &full(), &menu] {
        let is_open = scene.page.is_some();
        // The menu does not wait until the others are gone.
        tv.view.draw(&mut tv.canvas, scene, tv.now);
        assert!(!is_open || tv.view.menu.is_visible());
        tv.rest(scene);
        let view = &tv.view;
        assert_eq!(view.menu.is_visible(), is_open);
        assert!(view.volume.is_visible() && view.notice.is_visible());
        let others = [
            view.label.is_visible(),
            view.choice.is_visible(),
            view.trouble.is_visible(),
        ];
        assert_eq!(others, [!is_open; 3]);
    }
}
