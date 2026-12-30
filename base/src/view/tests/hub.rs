// SPDX-License-Identifier: GPL-2.0-or-later
//! What a person sees of the Hub on the way from one page or focus to another.
//!
//! The pages here are small copies of what the program of the Hub sends. Its own tests draw
//! the real ones.
use super::pages::{alone, page, scene};
use super::*;
use crate::slide::Side;
use crate::view::sheet::PANEL;
use lumo_line::hub::ROOT;
use lumo_line::page::{Page as Content, Row as Item, Value as Kind};

fn item(id: &str, title: &str, target: &str, summary: &str) -> Item {
    Item {
        id: id.into(),
        title: title.into(),
        help: format!("What {title} is good for"),
        obstacle: String::new(),
        value: Kind::Page {
            id: target.into(),
            summary: summary.into(),
        },
        art: String::new(),
        progress: None,
    }
}

fn hub(name: &str, depth: usize, focus: Option<usize>, title: &str, rows: Vec<Item>) -> Hub {
    Hub {
        player: None,
        photo: None,
        covers: Vec::new(),
        web: None,
        ticket: 1,
        covered: false,
        film: false,
        pending: false,
        name: name.into(),
        depth,
        page: Content {
            title: title.into(),
            about: "Blu-ray player".into(),
            summary: String::new(),
            rows,
        },
        focus,
        clock: "8:15 PM".into(),
        source: "HDMI-5".into(),
        signal: None,
        art: None,
    }
}

/// Nothing of the Hub has arrived yet.
fn opening() -> Hub {
    Hub {
        pending: true,
        ..hub("", 1, None, "", Vec::new())
    }
}

/// The first page: two buttons, three pins and four destinations.
fn watch(focus: Option<usize>) -> Hub {
    let rows = vec![
        item("return", "Return to the picture", "tv.return", ""),
        item("details", "Signal", "signal", ""),
        item("hdmi1", "Game console", "tv.hdmi1", "HDMI-1"),
        item("chess", "Chess", "run.chess", ""),
        item("paint", "A drawing board for all", "run.paint", ""),
        item("apps", "Apps", "apps", ""),
        item("devices", "Devices", "devices", ""),
        item("tools", "Tools", "tools", ""),
        item("edit", "Edit", "edit", ""),
    ];
    let signal = Some("1920 x 1080 at 60 Hz  ·  Stereo".into());
    Hub {
        signal,
        ..hub(ROOT, 1, focus, "Watching now", rows)
    }
}

/// The same with two other favorites in the places of the old ones.
fn other_pins() -> Hub {
    let mut hub = watch(Some(3));
    hub.page.rows[2] = item("hdmi3", "Record player", "tv.hdmi3", "HDMI-3");
    hub.page.rows[4].title = "Paint".into();
    hub
}

/// A page with a list.
fn list(name: &str, depth: usize, focus: usize) -> Hub {
    let rows = (0..12).map(|i| item(&format!("row{i}"), &format!("Entry {i}"), "tools", "On"));
    hub(name, depth, Some(focus), "Tools", rows.collect())
}

fn covered(hub: Hub) -> Hub {
    Hub {
        covered: true,
        ..hub
    }
}

fn late(hub: Hub) -> Hub {
    Hub {
        pending: true,
        ..hub
    }
}

/// The menu over a page, or over the picture.
fn below_menu(hub: Option<Hub>) -> Scene {
    Scene {
        hub: hub.map(|hub| Box::new(covered(hub))),
        ..scene(page(5, 1))
    }
}

fn at_scene(hub: &Hub) -> Scene {
    Scene {
        hub: Some(Box::new(hub.clone())),
        ..Scene::default()
    }
}

/// The picture of a Hub that has always been like this.
fn still(scene: &Scene) -> Vec<u32> {
    let mut tv = Tv::new();
    tv.rest(scene);
    // The words that something takes long come later.
    tv.now += Duration::from_millis(400);
    tv.rest(scene);
    tv.canvas.pixels()
}

#[test]
fn every_picture_of_the_hub_is_complete_at_any_pace() {
    let mut other_signal = watch(Some(3));
    other_signal.signal = Some("No picture  ·  No sound".into());
    other_signal.clock = "8:16 PM".into();
    let mut game = list("run.chess.a1", 3, 4);
    game.page.about = "Your turn".into();
    let mut turn = game.clone();
    turn.name = "run.chess.b2".into();
    turn.page.about = "The TV's turn".into();
    turn.page.title = "Chess, to the end".into();
    let mut elsewhere = list("tools", 2, 11);
    elsewhere.source = "HDMI-1".into();
    let mut later = list("tools", 2, 11);
    later.clock = "8:17 PM".into();
    let mut fewer = watch(Some(1));
    fewer.page.rows.remove(3);
    let states = [
        None,
        Some(opening()),
        Some(watch(Some(0))),
        Some(watch(Some(1))),
        Some(watch(Some(2))),
        Some(watch(Some(4))),
        Some(watch(Some(5))),
        Some(watch(None)),
        Some(other_signal),
        Some(late(watch(Some(6)))),
        Some(covered(watch(Some(3)))),
        Some(watch(Some(8))),
        Some(list("tools", 2, 0)),
        Some(list("tools", 2, 1)),
        Some(list("tools", 2, 11)),
        Some(covered(list("tools", 2, 11))),
        Some(late(list("tools", 2, 5))),
        Some(game),
        Some(turn),
        Some(list("tools", 2, 11)),
        Some(elsewhere),
        Some(later),
        Some(watch(Some(1))),
        Some(other_pins()),
        Some(fewer),
        Some(covered(opening())),
        None,
    ];
    // The menu comes, stays over another page and goes.
    let menus = [
        at_scene(&watch(Some(3))),
        below_menu(Some(watch(Some(3)))),
        below_menu(Some(list("tools", 2, 11))),
        at_scene(&list("tools", 2, 11)),
        below_menu(Some(watch(Some(3)))),
        Scene::default(),
    ];
    let scenes: Vec<_> = states
        .iter()
        .map(|hub| hub.as_ref().map_or_else(Scene::default, at_scene))
        .chain(menus)
        .collect();
    every_picture_is_complete(&scenes);
}

/// From one to the next and back, from nearly nothing of each movement to nearly all of it.
pub(super) fn every_picture_is_complete(scenes: &[Scene]) {
    for (pictures, step) in [(1, 1), (2, 1), (4, 1), (3, 4), (13, 1)] {
        let mut tv = Tv::new();
        for (i, scene) in scenes.iter().chain(scenes.iter().rev()).enumerate() {
            for picture in 0..pictures {
                tv.draw(scene);
                assert!(tv.is_complete(), "{pictures}, scene {i}, picture {picture}");
                tv.now += PICTURE * step;
            }
        }
    }
}

/// Everything that can be over a page, with or without one, in any order and at any pace.
#[test]
fn every_picture_with_something_over_the_hub_is_complete() {
    let hubs = [
        None,
        Some(watch(Some(0))),
        Some(watch(Some(4))),
        Some(list("tools", 2, 1)),
        Some(list("detail.chess", 3, 7)),
    ];
    let mut above = Vec::from(&full()[2..]);
    above.extend([page(5, 1), page(12, 3), page(30, 20), alone(page(12, 2))].map(scene));
    above.extend([1, 2, 3].map(|_| Scene::default()));
    let mut tv = Tv::new();
    let mut random = 7u32;
    let mut next = |below: usize| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (random >> 16) as usize % below
    };
    for _ in 0..90 {
        let above = &above[next(above.len())];
        let keyboard = (next(6) == 0).then(|| super::boards::password(5));
        let covered = keyboard.is_some() || above.page.is_some() || above.choice.is_some();
        let hub = hubs[next(hubs.len())].clone();
        let scene = Scene {
            hub: hub.map(|hub| Box::new(Hub { covered, ..hub })),
            ..above.clone()
        };
        tv.keyboard = keyboard;
        for picture in 0..=next(6) {
            tv.draw(&scene);
            assert!(tv.is_complete(), "picture {picture}, {scene:?}");
            tv.now += PICTURE * (1 + next(3) as u32);
        }
        if next(4) == 0 {
            tv.rest(&scene);
            let mut new = Tv::new();
            new.keyboard.clone_from(&tv.keyboard);
            new.rest(&scene);
            assert!(tv.canvas.pixels() == new.canvas.pixels(), "{scene:?}");
        }
    }
}

#[test]
fn the_keyboard_moves_alone_over_a_page_that_stays() {
    let hub = at_scene(&covered(watch(Some(0))));
    let mut tv = Tv::new();
    tv.rest(&hub);
    for keyboard in [Some(super::boards::password(5)), None] {
        tv.keyboard = keyboard;
        tv.draw(&hub);
        assert_eq!(tv.view.turn(), None);
        assert!(tv.rest(&hub) > Duration::from_millis(100));
    }
}

#[test]
fn the_keyboard_covers_letters_from_the_page_below() {
    let mut keyboard = Keyboard::new("Server Address", false, 1..=128).with("films.invalid");
    keyboard.review_address();
    let inside = |page: Hub| {
        let mut tv = Tv::new();
        let original = at_scene(&page);
        tv.rest(&original);
        let before = tv.canvas.pixels();
        tv.keyboard = Some(keyboard.clone());
        tv.rest(&at_scene(&covered(page)));
        // The panel is rounded. Compare the rectangle inside both
        // corners, including the title, text field and all five key rows.
        let panel = tv.view.board.place();
        let inside = tv.part(Area::new(
            panel.x + 48,
            panel.y + 4,
            panel.width - 96,
            panel.height - 8,
        ));
        assert!(inside.len() > 700_000);
        tv.keyboard = None;
        tv.rest(&original);
        assert!(tv.canvas.pixels() == before);
        inside
    };
    let first = inside(watch(Some(0)));
    let other = inside(list("tools", 2, 7));
    assert_eq!(
        first.iter().zip(other).filter(|(a, b)| **a != *b).count(),
        0
    );
}

#[test]
fn it_looks_the_same_whichever_way_a_person_came() {
    let ends = [
        watch(Some(0)),
        watch(Some(3)),
        other_pins(),
        watch(Some(7)),
        watch(None),
        list("tools", 2, 0),
        list("tools", 2, 11),
        covered(watch(Some(3))),
        late(watch(Some(3))),
    ];
    let mut tv = Tv::new();
    for end in ends.iter().chain(ends.iter().rev()) {
        let scene = at_scene(end);
        tv.rest(&scene);
        tv.now += Duration::from_millis(400);
        tv.rest(&scene);
        assert!(
            tv.canvas.pixels() == still(&scene),
            "{} {:?}",
            end.name,
            end.focus
        );
    }
}

#[test]
fn pages_lie_below_each_other() {
    let ways = [
        (None, Some(watch(Some(0))), Some(Side::Below)),
        (
            Some(watch(Some(5))),
            Some(list("apps", 2, 0)),
            Some(Side::Below),
        ),
        (
            Some(list("apps", 2, 0)),
            Some(list("detail.chess", 3, 0)),
            Some(Side::Below),
        ),
        (
            Some(list("detail.chess", 3, 0)),
            Some(list("apps", 2, 0)),
            Some(Side::Above),
        ),
        (
            Some(list("apps", 2, 0)),
            Some(watch(Some(5))),
            Some(Side::Above),
        ),
        (Some(watch(Some(0))), None, Some(Side::Above)),
        // From deep below at once to the picture, with Exit.
        (Some(list("detail.chess", 3, 0)), None, Some(Side::Above)),
        // States of one page, and the pages of an app without a browser.
        (Some(watch(Some(0))), Some(watch(Some(1))), None),
        (
            Some(list("run.chess.a", 3, 0)),
            Some(list("run.chess.b", 3, 4)),
            None,
        ),
    ];
    for (from, to, side) in ways {
        let [from, to] = [from, to].map(|hub| hub.as_ref().map_or_else(Scene::default, at_scene));
        comes_from(&from, &to, side);
    }
}

/// Go from one scene to another, and look from which side the new page comes.
fn comes_from(from: &Scene, to: &Scene, side: Option<Side>) {
    let mut tv = Tv::new();
    tv.rest(from);
    tv.draw(to);
    assert_eq!(tv.view.turn(), side, "{:?} to {:?}", from.hub, to.hub);
    // What leaves goes with the old page.
    assert!(side.is_none() || tv.canvas.pixels() == still(to));
    tv.now += PICTURE;
    tv.draw(to);
    assert_eq!(tv.view.turn(), None, "only once");
}

#[test]
fn a_page_below_the_menu_moves_only_when_the_menu_goes_with_it() {
    let (first, second) = (watch(Some(0)), list("apps", 2, 0));
    let [on_first, on_second] = [&first, &second].map(|hub| below_menu(Some(hub.clone())));
    let ways = [
        (at_scene(&first), &on_first, None),
        (on_first.clone(), &on_second, None),
        (on_second.clone(), &below_menu(None), None),
        (on_second.clone(), &Scene::default(), Some(Side::Above)),
        (on_first.clone(), &at_scene(&second), Some(Side::Below)),
    ];
    for (from, to, side) in ways {
        comes_from(&from, to, side);
    }
    // The same for the choice of the input.
    let mut choice = choice(None, 5, 3);
    choice.hub = Some(Box::new(covered(second)));
    comes_from(&choice, &Scene::default(), Some(Side::Above));
}

/// What leaves with the old page is not on the new one.
#[test]
fn a_new_page_comes_without_the_leaving_parts_of_the_old_one() {
    let mut tv = Tv::new();
    let choice = choice(None, 5, 3);
    tv.rest(&choice);
    let watch = at_scene(&watch(Some(0)));
    tv.draw(&watch);
    assert_eq!(tv.view.turn(), Some(Side::Below));
    assert!(tv.view.hub_uncovered() && tv.is_complete());
    assert!(tv.canvas.pixels() == still(&watch));
}

#[test]
fn a_quick_answer_needs_no_words() {
    let mut tv = Tv::new();
    let start = tv.now;
    let due = start + Duration::from_millis(150);
    assert_eq!(tv.draw(&at_scene(&opening())), Some(due));
    assert!(tv.is_clear() && tv.view.turn().is_none() && !tv.view.hub_uncovered());
    tv.now += PICTURE;
    tv.draw(&at_scene(&watch(Some(0))));
    assert!(tv.view.turn() == Some(Side::Below) && tv.view.hub_uncovered());

    // It says so if it takes longer. The answer then only takes the place of the words.
    let mut tv = Tv::new();
    let start = tv.now;
    tv.draw(&at_scene(&opening()));
    tv.now = start + Duration::from_millis(149);
    tv.draw(&at_scene(&opening()));
    assert!(tv.is_clear());
    tv.now = start + Duration::from_millis(150);
    tv.draw(&at_scene(&opening()));
    assert!(tv.view.turn() == Some(Side::Below) && !tv.is_clear());
    tv.now += PICTURE;
    tv.draw(&at_scene(&watch(Some(0))));
    assert!(tv.view.turn().is_none() && tv.canvas.pixels() == still(&at_scene(&watch(Some(0)))));

    // The same for a page that leads to another one.
    let foot = Area::new(90, 952, 900, 68);
    let mut tv = Tv::new();
    tv.rest(&at_scene(&watch(Some(5))));
    let before = tv.part(foot);
    let start = tv.now;
    let waits = at_scene(&late(watch(Some(5))));
    let due = start + Duration::from_millis(150);
    assert_eq!(tv.draw(&waits), Some(due));
    tv.now = due - Duration::from_millis(1);
    tv.draw(&waits);
    assert!(tv.part(foot) == before);
    tv.now = due;
    tv.rest(&waits);
    assert!(tv.part(foot) != before);
}

/// The panel takes a new picture every 16.7 ms, and about one megapixel can be written into
/// the screen memory in that time. Half of that leaves time for drawing.
#[test]
fn a_step_of_the_focus_fits_between_two_pictures_of_the_panel() {
    let ways = [
        (watch(Some(0)), watch(Some(1))),
        (watch(Some(1)), watch(Some(2))),
        (watch(Some(2)), watch(Some(3))),
        (watch(Some(3)), watch(Some(5))),
        (watch(Some(5)), watch(Some(8))),
        (watch(Some(0)), watch(None)),
        (list("tools", 2, 0), list("tools", 2, 1)),
    ];
    for (from, to) in ways {
        let mut tv = Tv::new();
        tv.rest(&at_scene(&from));
        let mut before = tv.canvas.pixels();
        let mut pictures = 0;
        loop {
            let next = tv.draw(&at_scene(&to));
            let after = tv.canvas.pixels();
            let written = before.iter().zip(&after).filter(|(a, b)| a != b).count();
            assert!(
                written < 500_000,
                "{:?} to {:?}: {written}",
                from.focus,
                to.focus
            );
            pictures += usize::from(written > 0);
            before = after;
            if next.is_none() {
                break;
            }
            tv.now += PICTURE;
        }
        // The bar takes 160 ms, and then the help comes in 110 ms.
        assert!((14..=19).contains(&pictures), "{:?}: {pictures}", to.focus);
    }
}

/// The bar stops a little before its time is over. The words that follow do not wait for that.
#[test]
fn a_step_in_a_list_has_no_pause() {
    let mut tv = Tv::new();
    tv.rest(&at_scene(&list("tools", 2, 0)));
    let next = at_scene(&list("tools", 2, 1));
    let mut before = tv.canvas.pixels();
    let mut pictures = 0;
    while tv.draw(&next).is_some() {
        let after = tv.canvas.pixels();
        assert!(before != after, "picture {pictures}");
        before = after;
        pictures += 1;
        tv.now += PICTURE;
    }
    assert!((12..=15).contains(&pictures), "{pictures}");
}

/// Nothing flickers beside the list while a person goes down with a key held.
#[test]
fn the_words_wait_until_the_bar_has_arrived() {
    let mut tv = Tv::new();
    tv.rest(&at_scene(&list("tools", 2, 0)));
    let words = Area::new(PANEL.right(), 230, 1920 - PANEL.right(), 660);
    let are_there = |tv: &Tv| tv.part(words).iter().any(|pixel| *pixel != style::INK);
    let mut seen = vec![are_there(&tv)];
    for row in 1..=6 {
        for _ in 0..4 {
            tv.draw(&at_scene(&list("tools", 2, row)));
            seen.push(are_there(&tv));
            tv.now += PICTURE;
        }
    }
    // The old ones go once, and no others come.
    let gone = seen.iter().position(|there| !there).unwrap();
    assert!(gone <= 8 && !seen[gone..].contains(&true), "{seen:?}");
    tv.rest(&at_scene(&list("tools", 2, 6)));
    assert!(are_there(&tv));
}

/// The bar fills and empties while it goes over a button. So the words in it have to be at
/// the same place in the finished picture and in the bar.
#[test]
fn the_words_of_a_button_stand_still_below_the_bar() {
    let row = Area::new(0, 790, 1920, 150);
    let button = |focus| {
        let mut tv = Tv::new();
        tv.rest(&at_scene(&watch(Some(focus))));
        tv.part(row)
    };
    let without = button(0);
    for focus in 5..=8 {
        let with = button(focus);
        // Only the button with the bar is different in its row.
        let at = |i: usize| (i % crate::WIDTH, i / crate::WIDTH);
        let differ = (0..with.len()).filter(|i| with[*i] != without[*i]).map(at);
        let columns: Vec<_> = differ.map(|(x, _)| x).collect();
        let (left, right) = (columns.iter().min(), columns.iter().max());
        let inside = left.unwrap() + 30..right.unwrap() - 30;
        assert!((300..450).contains(&inside.len()), "{inside:?}");
        // The color of the button is the one between its rim and the drawing.
        let ground = without[60 * crate::WIDTH + left.unwrap() + 12];
        let (mut letters, mut others) = (0, 0);
        for i in 0..with.len() {
            let (x, y) = at(i);
            if inside.contains(&x) && (40..120).contains(&y) {
                let is_letter = [with[i] != style::MINT, without[i] != ground];
                letters += usize::from(is_letter == [true; 2]);
                others += usize::from(is_letter[0] != is_letter[1]);
            }
        }
        assert!(
            letters > 400 && others * 50 < letters,
            "{focus}: {letters} {others}"
        );
    }
}

#[test]
fn no_page_shines_through_the_menu() {
    let mut tv = Tv::new();
    let menu = |page| still(&below_menu(Some(page)));
    let [on_watch, on_list] = [watch(Some(0)), list("tools", 2, 3)].map(menu);
    let page = still(&at_scene(&covered(watch(Some(0)))));
    let at = |x: i32, y: i32| y as usize * crate::WIDTH + x as usize;
    // Everything up to the round corners is the same over both.
    for y in PANEL.y + 40..PANEL.bottom() - 40 {
        let row = at(PANEL.x, y)..at(PANEL.right(), y);
        assert!(on_watch[row.clone()] == on_list[row], "row {y}");
    }
    // Beside the panel and outside of its corners there is the page as it was.
    let mut others = 0;
    for y in 0..crate::HEIGHT as i32 {
        let end = if (PANEL.y..PANEL.bottom()).contains(&y) {
            PANEL.right()
        } else {
            0
        };
        let row = at(end, y)..at(crate::WIDTH as i32 - 1, y);
        assert!(on_watch[row.clone()] == page[row], "row {y}");
        let corner = at(PANEL.right() - 1, y);
        others += usize::from(end > 0 && on_watch[corner] == page[corner]);
    }
    assert!(others > 4, "{others}");
    // On the way it is the same page, though the panel is somewhere else.
    tv.rest(&at_scene(&covered(watch(Some(0)))));
    tv.draw(&below_menu(Some(watch(Some(0)))));
    tv.now += PICTURE * 3;
    tv.draw(&below_menu(Some(watch(Some(0)))));
    let end = tv.view.menu.panel().right();
    assert!((100..PANEL.right() - 100).contains(&end), "{end}");
    let now = tv.canvas.pixels();
    for y in 0..crate::HEIGHT as i32 {
        let row = at(end, y)..at(crate::WIDTH as i32 - 1, y);
        assert!(now[row.clone()] == page[row], "row {y}");
    }
}

/// A list lies exactly below the menu. It stays there, only its bar goes.
#[test]
fn the_menu_slides_over_a_list() {
    let mut tv = Tv::new();
    let page = list("tools", 2, 3);
    tv.rest(&at_scene(&page));
    let before = tv.canvas.pixels();
    let mut without_bar = Vec::new();
    for picture in 0..12 {
        tv.draw(&below_menu(Some(page.clone())));
        tv.now += PICTURE;
        let end = tv.view.menu.panel().right().max(0) as usize;
        let now = tv.canvas.pixels();
        let differ = (0..crate::HEIGHT).filter(|y| {
            let row = y * crate::WIDTH + end..(y + 1) * crate::WIDTH;
            now[row.clone()] != before[row]
        });
        without_bar.push(differ.count());
        assert!(without_bar[picture] <= 84, "{picture}: {without_bar:?}");
    }
    assert!(without_bar.iter().any(|rows| *rows > 60));
}

#[test]
fn the_menu_over_the_hub_still_moves() {
    let mut tv = Tv::new();
    tv.rest(&at_scene(&watch(Some(0))));
    let length = tv.rest(&below_menu(Some(watch(Some(0)))));
    assert!(tv.view.menu_visible() && !tv.view.hub_uncovered());
    assert!(length > Duration::from_millis(100));
    tv.draw(&at_scene(&watch(Some(0))));
    assert!(tv.view.turn().is_none() && tv.view.menu_visible());
    tv.rest(&at_scene(&watch(Some(0))));
    assert!(tv.view.hub_uncovered());
}

#[test]
fn player_captions_and_bar_clear_without_a_trace() {
    use crate::tv::PlayerPicture;
    use lumo_line::player::{Film, State};
    let frame = |visible: bool, at: Option<u64>, words: &[&str]| {
        let player = PlayerPicture {
            visible,
            first: false,
            words: words.iter().map(|w| w.to_string()).collect(),
            bar: at.map(|s| Film {
                state: if visible {
                    State::Plays
                } else {
                    State::Opening
                },
                title: "A Night in the Mountains".into(),
                about: String::new(),
                position: Duration::from_secs(s),
                length: Some(Duration::from_secs(6789)),
                taken: 2,
                item: 1,
                video: false,
                seekable: true,
                captions: None,
                kind: Default::default(),
                next: None,
                art: String::new(),
                skips: Vec::new(),
            }),
            art: None,
            skip: None,
        };
        let mut h = hub(
            "player.title.0",
            4,
            Some(0),
            "Player",
            vec![item("play", "Play", "start", "")],
        );
        h.film = true;
        h.player = Some(player);
        Scene {
            hub: Some(Box::new(h)),
            ..Scene::default()
        }
    };
    let mut tv = Tv::new();
    tv.draw(&frame(false, Some(123), &[]));
    assert_eq!(tv.part(Area::new(0, 0, 1, 1)), [crate::view::style::INK]);
    let words = [
        "Look across the valley.",
        "A light just came on.",
        "Can you see it?",
    ];
    tv.draw(&frame(true, Some(123), &words));
    assert!(tv.is_complete());
    assert_eq!(tv.part(Area::new(0, 0, 1, 1)), [0]);
    assert_eq!(tv.visible().common(SAFE), tv.visible());
    assert!(tv.visible().height > 330);
    tv.changed();
    tv.draw(&frame(true, Some(124), &words));
    let written = tv.changed();
    assert!(written.height > 0 && written.height <= 196, "{written:?}");
    assert!(tv.is_complete());
    tv.draw(&frame(true, None, &words));
    assert!(tv.is_complete());
    assert!(tv.visible().y > 800);
    tv.draw(&frame(true, None, &[LONG, LONG, LONG]));
    assert!(tv.is_complete());
    assert_eq!(tv.visible().common(SAFE), tv.visible());
    let offer = |mut scene: Scene| {
        let player = scene.hub.as_mut().unwrap().player.as_mut().unwrap();
        player.skip = Some(lumo_line::player::skip::Skip {
            part: lumo_line::player::skip::Part::Credits,
            from: Duration::from_secs(120),
            to: Duration::from_secs(170),
        });
        scene
    };
    // Away from the words, beside the bar as well as alone.
    for at in [Some(123), None] {
        for words in [&[LONG, LONG, LONG][..], &[]] {
            tv.draw(&frame(true, at, words));
            tv.changed();
            tv.draw(&offer(frame(true, at, words)));
            assert!(tv.is_complete());
            let place = tv.changed();
            assert_eq!(place.common(SAFE), place);
            assert!(place.width <= 560 && place.height < 80, "{place:?}");
            tv.draw(&frame(true, at, words));
            assert!(tv.is_complete());
        }
    }
    tv.draw(&offer(frame(true, None, &[LONG])));
    tv.draw(&frame(true, None, &[]));
    assert!(tv.is_clear());
    tv.changed();
    tv.draw(&frame(true, None, &[]));
    assert!(tv.changed().is_empty());
}
