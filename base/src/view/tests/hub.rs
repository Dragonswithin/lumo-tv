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
            about: "Lumo Hub".into(),
            summary: String::new(),
            rows,
        },
        focus,
        clock: "8:15 PM".into(),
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

/// More cards than fit across one row and a fixed Settings button.
fn watch(focus: Option<usize>) -> Hub {
    let rows = vec![
        item("tv.player", "Lumo Player", "tv.player", "Ready"),
        item("web.weather", "Weather", "tv.web", "Ready"),
        item("app.count", "Quick Count", "run.count", "Ready"),
        item("app.scores", "Scoreboard", "run.scores", "Ready"),
        item("app.lantern", "Lantern Bay", "run.lantern", "Ready"),
        item("web.check", "Screen check", "tv.web", ""),
        item("store", "App Store", "store", "2 updates"),
        item("inputs", "Inputs", "devices", "3 connected"),
        item("settings", "Settings", "tools", ""),
    ];
    let mut home = hub(ROOT, 1, focus, "Apps and inputs", rows);
    home.page.about.clear();
    home
}

/// A different selection of apps in the same places.
fn other_apps() -> Hub {
    let mut hub = watch(Some(3));
    hub.page.rows[2] = item("web.test", "New app", "tv.web", "Ready");
    hub.page.rows[4].title = "A very long application title with a final word".into();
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
fn pointer_follows_the_scrolled_cards_and_the_rows_actually_drawn() {
    let mut tv = Tv::new();
    let mut out = Targets::new();
    for hub in [watch(Some(7)), watch(Some(8)), list("tools", 2, 11)] {
        let scene = at_scene(&hub);
        tv.draw(&scene);
        if tv.view.turn().is_some() {
            tv.view.targets(&scene, &mut out);
            assert!(out.is_empty());
        }
        tv.now += Duration::from_millis(300);
        tv.rest(&scene);
        tv.view.targets(&scene, &mut out);
        let actual = out.iter().map(|(_, hit)| *hit).collect::<Vec<_>>();
        let rows = if hub.name == ROOT { 4..9 } else { 6..12 };
        let expected = rows
            .map(|row| Target::Row(hub.ticket, row))
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
    }
}

#[test]
fn every_picture_of_the_hub_is_complete_at_any_pace() {
    let mut next_minute = watch(Some(3));
    next_minute.clock = "8:16 PM".into();
    let mut game = list("run.chess.a1", 3, 4);
    game.page.about = "Your turn".into();
    let mut turn = game.clone();
    turn.name = "run.chess.b2".into();
    turn.page.about = "The TV's turn".into();
    turn.page.title = "Chess, to the end".into();
    let mut elsewhere = list("tools", 2, 11);
    elsewhere.clock.clear();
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
        Some(next_minute),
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
        Some(other_apps()),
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
        other_apps(),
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

#[test]
fn a_score_change_does_not_repaint_the_controls_or_the_picture() {
    let scoreboard = |score: usize, focus| {
        let mut page = hub(
            &format!("run.scoreboard.0.{score}.0"),
            2,
            Some(focus),
            "Scoreboard",
            vec![
                item(
                    "button0",
                    "Blue +1",
                    &format!("run.scoreboard.0.{}.0", score + 1),
                    "",
                ),
                item(
                    "button1",
                    "Gold +1",
                    &format!("run.scoreboard.0.{score}.1"),
                    "",
                ),
            ],
        );
        page.page.about = format!("Blue {score}   ·   0 Gold");
        for row in &mut page.page.rows {
            row.help = "Give either side a point.".into();
        }
        at_scene(&page)
    };
    let mut tv = Tv::new();
    tv.rest(&scoreboard(9, 0));
    tv.changed();
    tv.draw(&scoreboard(10, 0));
    let score = tv.changed();
    assert!(score.right() < 772 && score.y >= 765 && !score.is_empty());
    assert!(tv.is_complete());
    tv.draw(&scoreboard(10, 1));
    let rows = tv.changed();
    assert!(rows.x >= 772 && rows.height <= 188 && !rows.is_empty());
    assert!(tv.is_complete());
}

#[test]
fn identical_hub_replies_present_once_before_ok_can_work_again() {
    for pending in [false, true] {
        let mut tv = Tv::new();
        let mut page = watch(Some(1));
        tv.rest(&at_scene(&page));
        let pixels = tv.canvas.pixels();
        tv.changed();
        page.ticket += 1;
        if pending {
            tv.draw(&at_scene(&late(page.clone())));
            assert!(tv.changed().is_empty());
        }
        let reply = at_scene(&page);
        tv.draw(&reply);
        assert_eq!(tv.changed().height, 1);
        assert!(tv.canvas.pixels() == pixels);
        tv.draw(&reply);
        assert!(tv.changed().is_empty());
    }
}

/// In the shared browser a focus change takes one picture. It costs
/// less than half the pixels writable between two refreshes of the TV.
#[test]
fn a_step_of_the_focus_fits_between_two_pictures_of_the_panel() {
    for (from, to) in [
        (watch(Some(0)), watch(Some(1))),
        (watch(Some(1)), watch(Some(2))),
        (watch(Some(2)), watch(Some(3))),
        (watch(Some(5)), watch(Some(8))),
        (watch(Some(0)), watch(None)),
        (list("tools", 2, 0), list("tools", 2, 1)),
    ] {
        let mut tv = Tv::new();
        tv.rest(&at_scene(&from));
        let before = tv.canvas.pixels();
        assert_eq!(tv.draw(&at_scene(&to)), None);
        let after = tv.canvas.pixels();
        let written = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        assert!(
            (1..500_000).contains(&written),
            "{:?} to {:?}: {written}",
            from.focus,
            to.focus
        );
        assert!(tv.is_complete());
    }
}

#[test]
fn settings_leaves_the_scrolled_cards_in_place_and_up_restores_the_frame() {
    let mut tv = Tv::new();
    let home = at_scene(&watch(Some(7)));
    tv.rest(&home);
    let selected = tv.canvas.pixels();
    let row = Area::new(96, 312, 1288, 516);
    let cards = tv.part(row);
    let button = Area::new(1560, 923, 264, 80);
    let inactive = tv.part(button);
    tv.draw(&at_scene(&watch(Some(8))));
    assert!(cards == tv.part(row) && tv.is_complete());
    assert!(!inactive.contains(&style::MINT));
    assert!(tv.part(button).contains(&style::MINT));
    tv.draw(&home);
    assert!(tv.canvas.pixels() == selected);
}

#[test]
fn the_list_and_its_explanation_change_together() {
    let mut tv = Tv::new();
    let mut page = list("tools", 2, 0);
    let explanation = Area::new(96, 765, 626, 134);
    let rows = Area::new(772, 273, 1052, 600);
    tv.rest(&at_scene(&page));
    for row in 1..12 {
        let before = [explanation, rows].map(|area| tv.part(area));
        page.focus = Some(row);
        let scene = at_scene(&page);
        assert_eq!(tv.draw(&scene), None);
        for (area, old) in [explanation, rows].into_iter().zip(before) {
            assert!(tv.part(area) != old);
        }
        assert!(tv.canvas.pixels() == still(&scene), "row {row}");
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

/// As in Player, the new list stays still while the TV menu slides over it.
#[test]
fn the_menu_slides_over_a_list() {
    let mut tv = Tv::new();
    let page = list("tools", 2, 3);
    tv.rest(&at_scene(&page));
    let before = tv.canvas.pixels();
    for picture in 0..12 {
        tv.draw(&below_menu(Some(page.clone())));
        tv.now += PICTURE;
        let end = tv.view.menu.panel().right().max(0) as usize;
        let now = tv.canvas.pixels();
        for y in 0..crate::HEIGHT {
            let row = y * crate::WIDTH + end..(y + 1) * crate::WIDTH;
            assert!(
                now[row.clone()] == before[row],
                "picture {picture}, row {y}"
            );
        }
    }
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
                format: None,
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
    let mut after_info = frame(true, Some(124), &words);
    let player = after_info.hub.as_mut().unwrap().player.as_mut().unwrap();
    player.bar.as_mut().unwrap().format = Some(lumo_line::player::format::Format {
        size: Some([3840, 2160]),
        ..Default::default()
    });
    let before = tv.visible();
    tv.draw(&after_info);
    assert!(tv.is_complete());
    assert!(tv.visible().y < before.y && tv.visible().y > 400);
    tv.draw(&frame(true, Some(124), &words));
    assert!(tv.is_complete());
    assert_eq!(tv.visible(), before);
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
    // The CPU canvas behind a local movie must be opaque when the GPU
    // yields to Settings. Its own controls remain separate and unturned.
    tv.view.local(true);
    tv.view.cursor(Some((111, 90)));
    tv.draw(&frame(true, Some(124), &words));
    assert!(tv.view.sees_local());
    assert!(tv.view.controls.0[2..].iter().all(Option::is_some));
    assert_eq!(tv.part(Area::new(0, 0, 1, 1)), [crate::view::style::INK]);
    let caption = tv.view.controls.0[2].clone().unwrap();
    tv.view.cursor(Some((220, 90)));
    tv.draw(&frame(true, Some(124), &words));
    assert!(std::sync::Arc::ptr_eq(
        &caption,
        tv.view.controls.0[2].as_ref().unwrap()
    ));
    tv.view.cursor(None);
    tv.view.local(false);
    tv.draw(&frame(true, Some(124), &words));
    assert!(tv.view.controls.0[2..].iter().all(Option::is_none));
    assert_eq!(tv.part(Area::new(0, 0, 1, 1)), [0]);
    tv.draw(&offer(frame(true, None, &[LONG])));
    tv.draw(&frame(true, None, &[]));
    assert!(tv.is_clear());
    tv.changed();
    tv.draw(&frame(true, None, &[]));
    assert!(tv.changed().is_empty());
}
