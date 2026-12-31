// SPDX-License-Identifier: GPL-2.0-or-later
//! The rules of the menu: what it leaves free, what moves when, and that its words fit.
use super::*;
use crate::clock::zones;
use crate::format::{Format, Heard};
use crate::input::Input;
use crate::keys::Key;
use crate::language::{Language, check, place, speak, tell};
use crate::settings::cast::GOOGLE_TERMS;
use crate::settings::general::{CURRENT_INPUT, FULL_COLOR, NETWORK};
use crate::settings::sound::DIGITAL_AUDIO_OUT;
use crate::settings::time::{AUTOMATIC_TIME, TIME_ZONE};
use crate::settings::{Settings, calibration};
use crate::text::{LABEL, SMALL};
use crate::tv::Tv as RealTv;
use lumo_line::desktop::{Found, Job};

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
        ("it closes", Scene::default(), 1.8),
    ];
    let mut tv = Tv::new();
    for (step, scene, most) in steps {
        let written = tv.written(&scene);
        let panels = written as f32 / (PANEL.width * PANEL.height) as f32;
        assert!(panels < most, "{step}: {panels}");
    }
}

/// Over the picture of an input, no page is painted more than once on its way.
#[cfg(not(feature = "menu-gpu"))]
#[test]
fn each_page_is_a_floor_below_the_one_that_led_to_it() {
    use crate::slide::Side;
    let named = |depth, title: &str| Page {
        depth,
        title: title.into(),
        ..page(12, 1)
    };
    let on = |depth, title| scene(named(depth, title));
    let row_of = |depth, title| scene(alone(named(depth, title)));
    let still = |scene: &Scene| {
        let mut tv = Tv::new();
        tv.rest(scene);
        tv.canvas.pixels()
    };
    let nothing = Scene::default();
    let (below, above) = (Some(Side::Below), Some(Side::Above));
    let mut tv = Tv::new();
    for (scene, side) in [
        (on(0, "Menu"), below),
        (on(1, "Sound"), below),
        (on(0, "Menu"), above),
        (on(1, "Inputs"), below),
        (on(2, "HDMI-1"), below),
        // Another key leads there at once.
        (on(2, "HDMI-2"), below),
        (nothing.clone(), above),
        (on(2, "HDMI-2"), below),
        (choice(None, 1, 6), above),
        // A row that is alone is below its list and above the pages that the list leads to.
        (on(1, "Picture"), below),
        (row_of(1, "Picture"), below),
        (on(1, "Picture"), above),
        (row_of(1, "Picture"), below),
        (on(2, "Picture Mode"), below),
        (row_of(1, "Picture"), above),
        (nothing.clone(), above),
        (on(0, "Menu"), below),
        (volume(20, false), above),
        (nothing, None),
    ] {
        tv.draw(&scene);
        assert_eq!(tv.view.turn(), side, "{scene:?}");
        if side.is_some() {
            assert!(tv.canvas.pixels() == still(&scene), "{scene:?}");
        }
        tv.now += PICTURE;
        tv.draw(&scene);
        assert_eq!(tv.view.turn(), None, "only once");
        let rested = tv.rest(&scene);
        assert!(side.is_none() || rested < PICTURE, "{rested:?} {scene:?}");
    }
}

#[test]
fn what_happens_on_a_page_moves_no_other_floor() {
    let changes = [
        page(12, 1),
        on_title(page(12, 1)),
        page(14, 13),
        with(page(12, 1), Value::Switch(true)),
        at("7:26 AM", page(12, 1)),
        with(page(12, 1), level(11, 0, 100)),
    ];
    for looks in [|page| page, alone] {
        let mut tv = Tv::new();
        tv.rest(&scene(looks(page(12, 0))));
        for next in &changes {
            let next = Scene {
                notice: Some("Beside it".into()),
                ..scene(looks(next.clone()))
            };
            for _ in 0..24 {
                tv.draw(&next);
                assert_eq!(tv.view.turn(), None, "{next:?}");
                tv.now += PICTURE;
            }
        }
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
fn fading_help_clears_old_lines_and_repaints_only_the_new_words() {
    let with_help = |help: &str| {
        let mut next = page(6, 2);
        next.help = help.into();
        scene(next)
    };
    let mut tv = Tv::new();
    let short = with_help("jÅg");
    tv.rest(&with_help(
        &"Several lines of help for the current row. ".repeat(5),
    ));
    // Each redraw starts with the pixels left by the previous one.
    for next in [&short, &with_help(""), &short] {
        tv.rest(next);
        let mut fresh = Tv::new();
        fresh.rest(next);
        assert!(tv.canvas.pixels() == fresh.canvas.pixels());
    }
    tv.changed();
    let empty = with_help("");
    tv.draw(&empty);
    tv.now += PICTURE;
    tv.draw(&empty);
    let area = tv.changed();
    assert!(!area.is_empty());
    assert!(area.width < PANEL.width / 4 && area.height < 60, "{area:?}");
}

#[test]
fn nothing_stands_still_between_the_bar_and_the_help() {
    // Two rows without anything that moves for longer than the bar.
    let mut names = page(12, 4);
    names.rows[5] = names.rows[4].clone();
    let mut next = names.clone();
    (next.focus, next.help) = (Some(5), "Other words.".into());
    let mut tv = Tv::new();
    tv.rest(&scene(names));
    tv.changed();
    let next = scene(next);
    let mut pictures = Vec::new();
    for _ in 0..24 {
        tv.draw(&next);
        pictures.push(!tv.changed().is_empty());
        tv.now += PICTURE;
    }
    let moves = pictures.iter().filter(|is_new| **is_new).count();
    assert!((12..18).contains(&moves), "{moves}");
    assert!(
        pictures[..moves].iter().all(|is_new| *is_new),
        "{pictures:?}"
    );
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

/// Somebody who looks at every row of the menu, and all that they found.
#[derive(Default)]
pub struct Walk {
    /// The titles of the pages.
    pub seen: Vec<String>,
    /// What has no room.
    faults: Vec<String>,
}

impl Walk {
    fn expect(&mut self, fits: bool, words: &str) {
        if !fits {
            self.faults.push(words.into());
        }
    }

    /// Look at every row of the open page and at all pages below it.
    pub fn go(&mut self, tv: &mut RealTv, now: Instant) {
        let page = |tv: &RealTv| tv.menu().expect("the menu is open").page(tv);
        let press = |tv: &mut RealTv, key| {
            tv.press(key, now);
            tv.release();
        };
        let here = page(tv);
        if self.seen.contains(&here.title) {
            return;
        }
        self.seen.push(here.title.clone());
        let room = sheet::WIDTH;
        let title = LABEL.width(&here.title) <= room - sheet::SIGN;
        self.expect(title, &here.title);
        self.expect(SMALL.width(&here.about) <= room, &here.about);
        for _ in 0..here.rows.len() {
            let here = page(tv);
            let lines = SMALL.lines(&here.help, room, usize::MAX).len();
            self.expect(lines <= sheet::LINES, &here.help);
            let row = here.row().unwrap();
            self.row(row);
            if row.works && matches!(row.value, Value::Page(_) | Value::Choice { .. }) {
                press(tv, Key::Ok);
                if let Value::Choice { place, count, .. } = row.value {
                    // The page below has the names of all values.
                    for value in page(tv).rows {
                        let mut name = value.title;
                        if row.title == tell("Picture Mode") {
                            // This is what it looks like after a change.
                            name = format!("{}*", name.trim_end_matches('*'));
                        }
                        let value = Value::Choice { name, place, count };
                        self.row(&Row {
                            value,
                            ..row.clone()
                        });
                    }
                }
                self.go(tv, now);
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
    fn row(&mut self, row: &Row) {
        let (_, words) = row::LISTED.fit(row, PANEL.width - 28);
        let is_whole = words.title == row.title && !words.value.contains('…');
        self.expect(is_whole, &format!("{} | {:?}", row.title, row.value));
    }

    pub fn end(self) -> Vec<String> {
        assert!(self.faults.is_empty(), "{}", self.faults.join("\n"));
        self.seen
    }
}

#[test]
fn setup_words_fit_in_all_languages() {
    use crate::settings::general::{NETWORK, PHONE_CONTROL};
    let now = Instant::now();
    for lang in Language::ALL {
        for disabled in [None, Some(&NETWORK), Some(&PHONE_CONTROL)] {
            let mut settings = Settings::default();
            if let Some(part) = disabled {
                settings.set(part, Input::ALL[0], 0);
            }
            let mut tv = RealTv::new(settings, now);
            tv.found(vec![&NETWORK, &PHONE_CONTROL]);
            let press = |tv: &mut RealTv, key| {
                tv.press(key, now);
                tv.release();
            };
            press(&mut tv, Key::Menu);
            // Without Phone Control its page says why there is no phone to add.
            let last = (disabled != Some(&PHONE_CONTROL)).then_some("Add a Phone");
            for title in ["System", "Phones"].into_iter().chain(last) {
                for _ in 0..32 {
                    let page = tv.menu().unwrap().page(&tv);
                    if page.row().unwrap().title == title {
                        break;
                    }
                    press(&mut tv, Key::Down);
                }
                press(&mut tv, Key::Ok);
                tv.pass(now + Duration::from_secs(1));
                assert_eq!(tv.menu().unwrap().page(&tv).title, title);
            }
            let mut walk = Walk::default();
            speak(lang, || {
                for _ in 0..5 {
                    let page = tv.menu().unwrap().page(&tv);
                    let room = sheet::WIDTH;
                    walk.expect(LABEL.width(&page.title) <= room - sheet::SIGN, &page.title);
                    walk.expect(SMALL.width(&page.about) <= room, &page.about);
                    walk.expect(
                        SMALL.lines(&page.help, room, usize::MAX).len() <= sheet::LINES,
                        &page.help,
                    );
                    walk.row(page.row().unwrap());
                    press(&mut tv, Key::Down);
                }
            });
            assert!(check::missing().is_empty());
            walk.end();
        }
    }
}

#[test]
fn all_words_of_the_menu_fit() {
    let mut faults = Vec::new();
    for language in Language::ALL {
        faults.extend(speak(language, words_without_room));
        let missing = check::missing();
        faults.extend(missing.iter().map(|text| format!("missing: {text}")));
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// Go through the whole menu, on several TVs with Chromecast. The other extras bring pages of their
/// own along, and nobody answers for them here.
fn words_without_room() -> Vec<String> {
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
    let mut faults = Vec::new();
    for (number, (settings, time)) in all.into_iter().enumerate() {
        let mut tv = RealTv::new(settings, now);
        tv.tell_time(time, now);
        tv.found_original();
        tv.found(vec![&GOOGLE_TERMS]);
        // As it is before, during and after its installation, and in use.
        tv.desktop_found(Found {
            has_program: true,
            is_installed: number > 1,
            has_files: number > 2,
        });
        if number == 1 {
            tv.begin_desktop_work(Job::Install);
            let (ticket, _) = tv.desktop_job().unwrap();
            tv.desktop_progress(ticket, 100);
        }
        tv.press(Key::Menu, now);
        tv.release();
        let mut walk = Walk::default();
        walk.go(&mut tv, now);
        assert!(walk.seen.len() > 30, "{:?}", walk.seen);
        for title in ["Original System", GOOGLE_TERMS.title, "Desktop"] {
            assert!(walk.seen.contains(&tell(title)), "{title}: {:?}", walk.seen);
        }
        faults.append(&mut walk.faults);
    }
    let mut walk = Walk {
        faults,
        ..Walk::default()
    };
    // The longest pairs that Lumo Remote has names for, all in English.
    let is_english = tell("Picture") == "Picture";
    let pairs = [
        ("Auto Brightness Control", "Medium"),
        ("Reset to Factory Settings", ""),
        ("Reduce Motion Blur", "120 minutes"),
        ("Picture Mode", "Calibrated Dark*"),
        ("Color Temperature", "Computer"),
    ];
    let zones = zones::NAMES.iter().skip(1);
    let zones = zones.map(|name| (TIME_ZONE.title, place(name)));
    for (title, name) in pairs.into_iter().filter(|_| is_english).chain(zones) {
        walk.row(&Row {
            title: tell(title),
            value: Value::Page(name.into()),
            works: true,
        });
    }
    walk.faults.sort();
    walk.faults.dedup();
    walk.faults
}

/// The walk through the whole menu meets no device that could do better.
#[test]
fn the_tips_fit_on_their_page_in_every_language() {
    let now = Instant::now();
    let pictures = [
        (1, "PS5", (1920, 1080), 60),
        (5, "PS5", (3840, 2160), 30),
        (1, "PC", (1920, 1080), 30),
        (1, "PC", (3840, 2160), 60),
        (2, "PC", (3840, 2160), 60),
        (1, "", (1280, 720), 60),
        (1, "", (1920, 1080), 50),
        // The person has followed the tips while they were open.
        (1, "", (3840, 2160), 60),
    ];
    for language in Language::ALL {
        let mut walk = Walk::default();
        let mut tips = Vec::new();
        for (socket, name, (width, height), rate) in pictures {
            let input = Input::hdmi(socket).unwrap();
            let mut tv = RealTv::new(Settings::default(), now);
            tv.show_open(input, now);
            let picture = |tv: &mut RealTv, height| {
                let signal = Signal {
                    width,
                    height,
                    interlaced: rate == 50,
                    rate,
                    hdr: None,
                };
                tv.picture(Some(signal), now);
                tv.pass(now);
            };
            picture(&mut tv, 720);
            speak(language, || {
                for keys in [
                    &[Key::Menu, Key::Down, Key::Down, Key::Ok][..],
                    &[Key::Up, Key::Ok],
                ] {
                    for key in keys {
                        tv.press(*key, now);
                        tv.release();
                    }
                }
                tv.name_input(input, name);
                tv.change_of(&FULL_COLOR, input, 0, now);
                picture(&mut tv, height);
                let page = tv.menu().unwrap().page(&tv);
                assert_eq!(page.title, tell("Better Picture"));
                tips.extend(page.rows.into_iter().map(|row| row.title));
                walk.seen.clear();
                walk.go(&mut tv, now);
            });
        }
        assert_eq!(check::missing(), [""; 0]);
        walk.end();
        tips.sort();
        tips.dedup();
        assert_eq!(tips.len(), 9, "{tips:?}");
    }
}

#[test]
fn the_terms_of_google_fit_on_their_page() {
    let now = Instant::now();
    let mut tv = RealTv::new(Settings::default(), now);
    tv.found(vec![&NETWORK, &GOOGLE_TERMS]);
    tv.change(&CURRENT_INPUT, 5, now);
    let mut walk = Walk::default();
    walk.go(&mut tv, now);
    assert_eq!(walk.end(), ["Use Chromecast?"]);
}

/// A TV that asks whether somebody hears this format, and when it does.
fn asking(format: Format) -> (RealTv, Instant) {
    const BITSTREAM: i16 = 3;
    let mut now = Instant::now();
    let mut tv = RealTv::new(Settings::default(), now);
    tv.change(&DIGITAL_AUDIO_OUT, BITSTREAM, now);
    let leaves = format;
    tv.hears(Some(Heard { format, leaves }));
    tv.pass(now);
    while tv.menu().is_none() {
        now = tv.next().expect("the TV asks");
        tv.pass(now);
    }
    (tv, now)
}

#[test]
fn the_question_about_the_sound_fits_on_its_page_in_every_language() {
    for language in Language::ALL {
        for format in Format::COMPRESSED {
            let (mut tv, now) = asking(format);
            speak(language, || {
                let mut walk = Walk::default();
                walk.go(&mut tv, now);
                assert_eq!(walk.end(), [tell("Do You Hear It?")]);
                // The first row takes the format away, and the TV says what is set now.
                tv.press(Key::Ok, now);
                tell(tv.notice().expect("something has changed"));
            });
            let missing = check::missing();
            assert!(missing.is_empty(), "{missing:#?}");
        }
    }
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
