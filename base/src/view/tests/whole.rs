// SPDX-License-Identifier: GPL-2.0-or-later
//! Only what changes is drawn again. So every picture on the way from one scene to another
//! has to be what all elements together look like at that moment.
use super::boards::password;
use super::pages::{alone, at, level, on_title, page, scene, with};
use super::*;
use crate::keys::Key;

#[test]
fn a_shorter_list_leaves_nothing_of_the_bar_behind() {
    // The bar is at the end of a long list, far below the end of the next one.
    for focus in [15, 29] {
        let mut tv = Tv::new();
        for after in [page(0, 0), page(3, 1)] {
            for after in [on_title(after.clone()), after] {
                tv.rest(&scene(page(30, focus)));
                for _ in 0..16 {
                    tv.draw(&scene(after.clone()));
                    assert!(tv.is_complete(), "{focus}, {after:?}");
                    tv.now += PICTURE;
                }
            }
        }
    }
}

#[test]
fn a_switch_moves_in_the_whole_row() {
    let on = with(page(12, 1), Value::Switch(true));
    let mut back = on.clone();
    back.focus = Some(0);
    // Somebody goes to a switch, presses OK and goes back before the bar has arrived.
    let mut tv = Tv::new();
    tv.rest(&scene(page(12, 0)));
    for (page, pictures) in [(page(12, 1), 3), (on, 3), (back, 16)] {
        for _ in 0..pictures {
            tv.draw(&scene(page.clone()));
            assert!(tv.is_complete(), "{:?}", page.focus);
            tv.now += PICTURE;
        }
    }
}

/// Everything in any order, at any pace.
#[test]
fn every_picture_is_complete_whatever_happens() {
    let mut deeper = page(3, 1);
    deeper.depth = 2;
    let mut above = page(8, 5);
    above.depth = 0;
    let mut other = page(9, 2);
    other.title = "Sound".into();
    let mut scenes: Vec<_> = [
        page(12, 0),
        page(12, 1),
        page(12, 2),
        page(12, 11),
        page(11, 4),
        with(page(12, 0), level(90, 0, 100)),
        with(page(12, 1), Value::Switch(true)),
        with(page(12, 3), level(20, -32, 32)),
        page(0, 0),
        on_title(page(12, 0)),
        on_title(above.clone()),
        on_title(deeper.clone()),
        page(30, 15),
        page(30, 29),
        on_title(page(30, 0)),
        on_title(page(3, 1)),
        above,
        deeper.clone(),
        alone(deeper),
        other,
        alone(page(12, 0)),
        alone(page(12, 2)),
        alone(with(page(12, 0), level(90, 0, 100))),
        alone(page(12, 3)),
        at("12:59 PM", page(12, 1)),
        at("", page(12, 1)),
        alone(at("12:59 PM", page(12, 2))),
    ]
    .map(scene)
    .into();
    let both = Scene {
        volume: Some(Volume {
            level: 40,
            muted: false,
        }),
        notice: Some("Short.".into()),
        ..scenes[2].clone()
    };
    scenes.extend([Scene::default(), Scene::default(), both]);
    scenes.extend([choice(None, 1, 2), choice(Some("Xbox"), 1, 3), welcome()]);
    // From here somebody goes to the menu.
    scenes.extend([choice(None, 1, 6), choice(Some("Xbox"), 1, 6)]);
    scenes.extend([
        label(socket(1, None, State::Connected)),
        trouble(State::Empty),
    ]);
    // The third one has large letters and the focus on another key.
    let mut keyboards = [password(0), password(5), password(9)];
    for key in [Key::Menu, Key::Down] {
        keyboards[2].press(key, None, Instant::now());
    }
    let mut tv = Tv::new();
    let mut random = 1u32;
    let mut next = |below: usize| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (random >> 16) as usize % below
    };
    for _ in 0..60 {
        let scene = &scenes[next(scenes.len())];
        tv.keyboard = keyboards.get(next(12)).cloned();
        for _ in 0..=next(6) {
            tv.draw(scene);
            assert!(tv.is_complete(), "{scene:?}");
            tv.now += PICTURE * (1 + next(3) as u32);
        }
        if next(8) == 0 {
            tv.rest(scene);
            let mut new = Tv::new();
            new.keyboard.clone_from(&tv.keyboard);
            new.rest(scene);
            // The words in the middle are somewhere else at another time.
            let same = tv.canvas.pixels() == new.canvas.pixels();
            assert!(same || scene.trouble.is_some(), "{scene:?}");
        }
    }
    tv.keyboard = None;
    tv.rest(&Scene::default());
    assert!(tv.is_clear());
}
