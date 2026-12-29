// SPDX-License-Identifier: GPL-2.0-or-later
//! The rules of the keyboard on the screen: everything on it has its place, a person sees
//! every press in the next picture, and most of the picture stays the same meanwhile.
use super::pages::{page, scene};
use super::*;
use crate::keyboard::{Focus, Typed};
use crate::keys::{Button, Key};
use crate::language::{Language, speak};
use crate::slide::Side;
use crate::view::board::Board;
use crate::view::style::{INK, MINT, THICK_GLASS};

const PANEL: Area = Area::new(300, 404, 1320, 616);
const FIELD: Area = Area::new(348, 478, 1224, 84);

pub fn password(count: usize) -> Keyboard {
    let text: String = ('!'..='~').take(count).collect();
    Keyboard::new("Password", true, 8..=63).with(&text)
}

fn nothing() -> Scene {
    Scene::default()
}

impl Tv {
    fn typing(keyboard: Keyboard) -> Self {
        let mut tv = Self::new();
        tv.keyboard = Some(keyboard);
        tv.rest(&nothing());
        tv.changed();
        tv
    }

    fn press(&mut self, key: Key) -> Option<Typed> {
        let now = self.now;
        self.keyboard.as_mut()?.press(key, None, now)
    }
}

/// Keyboards with as much on them as there can be.
fn crowded() -> Vec<Keyboard> {
    let mut all = Vec::new();
    for keyboard in [
        Keyboard::new(LONG, true, 90..=90).with(LONG),
        Keyboard::new(LONG, true, 1..=90).with(LONG),
        Keyboard::new(LONG, false, 1..=90).with(LONG),
        Keyboard::new("", false, 1..=24),
    ] {
        let mut keyboard = keyboard;
        for _ in 0..3 {
            all.push(keyboard.clone());
            keyboard.press(Key::Menu, None, Instant::now());
        }
    }
    all
}

#[test]
fn the_keyboard_comes_and_goes_like_a_page_below_the_menu() {
    let still = |keyboard: Option<&Keyboard>, scene: &Scene| {
        let mut tv = Tv::new();
        tv.keyboard = keyboard.cloned();
        tv.rest(scene);
        tv.canvas.pixels()
    };
    let menu = scene(page(12, 1));
    let mut tv = Tv::new();
    tv.rest(&menu);
    // Nobody has to wait until the menu has come or gone.
    for (keyboard, below, side) in [
        (Some(password(5)), &menu, Side::Below),
        (None, &menu, Side::Above),
        (Some(password(5)), &menu, Side::Below),
        (None, &nothing(), Side::Above),
    ] {
        tv.keyboard = keyboard;
        tv.draw(below);
        assert_eq!(tv.view.turn(), Some(side));
        assert!(tv.canvas.pixels() == still(tv.keyboard.as_ref(), below));
        tv.now += PICTURE;
        tv.draw(below);
        assert_eq!(tv.view.turn(), None, "only once");
        assert!(tv.rest(below) < PICTURE);
    }
}

#[test]
fn the_keyboard_leaves_the_volume_and_a_notice_free() {
    let others = [volume(100, false), notice(LONG)].map(|scene| {
        let mut tv = Tv::new();
        tv.rest(&scene);
        tv.changed()
    });
    assert_eq!(PANEL.around(SAFE), SAFE);
    for keyboard in crowded() {
        let mut tv = Tv::new();
        tv.keyboard = Some(keyboard);
        let came = tv.rest(&nothing());
        assert!(came <= Duration::from_millis(200), "{came:?}");
        assert_eq!(tv.visible(), PANEL);
        let coming = tv.changed();
        for other in others {
            assert!(coming.common(other).is_empty(), "{coming:?} {other:?}");
        }
        tv.keyboard = None;
        tv.rest(&nothing());
        assert!(tv.is_clear());
    }
}

#[test]
fn nothing_is_wider_than_its_key() {
    let all = Language::ALL.map(|language| crowded().into_iter().map(move |one| (language, one)));
    for (language, keyboard) in all.into_iter().flatten() {
        let keys = keyboard.keys();
        let mut tv = Tv::new();
        let board = speak(language, || {
            let board = Board::new(&keyboard, Instant::now());
            board.draw(&mut tv.canvas);
            board
        });
        assert_eq!(board.area().around(tv.visible()), board.area());
        let pixels = tv.canvas.pixels();
        for key in keys.iter().filter(|key| key.columns.start > 0) {
            // The space between a key and the one on its left.
            let left = 344 + 112 * key.columns.start as i32;
            for y in 582 + 84 * key.row..582 + 84 * (key.row + 1) {
                let row = &pixels[y * crate::WIDTH..];
                let space = &row[left as usize - 4..left as usize + 4];
                assert!(space.iter().all(|pixel| *pixel == THICK_GLASS), "{key:?}");
            }
        }
    }
}

#[test]
fn the_cursor_is_always_in_the_field() {
    for count in [1, 20, 44, 45, 63] {
        let mut keyboard = password(count);
        for _ in 0..3 {
            keyboard.press(Key::Up, None, Instant::now());
        }
        assert_eq!(keyboard.focus(), Focus::Text);
        for _ in 0..=count {
            let board = Board::new(&keyboard, Instant::now());
            let mut canvas = Canvas::new();
            canvas.within(FIELD, |canvas| board.draw(canvas));
            let pixels = canvas.pixels();
            // It is higher than every letter.
            let is_cursor = |x: &i32| {
                let column = FIELD.y + 16..FIELD.bottom() - 16;
                let mut column = column.map(|y| y as usize * crate::WIDTH + *x as usize);
                column.all(|pixel| pixels[pixel] == INK)
            };
            let columns: Vec<_> = (FIELD.x..FIELD.right()).filter(is_cursor).collect();
            let place = keyboard.cursor();
            assert_eq!(columns.len(), 4, "{place} of {count}");
            keyboard.press(Key::Left, None, Instant::now());
        }
    }
}

#[test]
fn the_title_with_the_focus_leaves_the_words_beside_it_free() {
    for keyboard in crowded() {
        let mut tv = Tv::typing(keyboard);
        while tv.keyboard.as_ref().unwrap().focus() != Focus::Title {
            tv.press(Key::Up);
        }
        tv.rest(&nothing());
        // The bar is above the field, and the cursor in the field has the same color.
        let row = tv.part(Area::new(PANEL.x, 444, PANEL.width, 1));
        let is_bar = |pixel: &u32| *pixel == MINT;
        let start = row.iter().position(is_bar).unwrap() as i32;
        let end = row.iter().rposition(is_bar).unwrap() as i32 + 1;
        assert_eq!(PANEL.x + start, FIELD.x);
        let beside = tv.part(Area::new(PANEL.x + end + 1, 418, 12, 52));
        assert!(beside.iter().all(|pixel| *pixel == THICK_GLASS), "{end}");
        assert_eq!(tv.press(Key::Ok), Some(Typed::Left));
    }
}

#[test]
fn a_new_letter_becomes_a_dot_by_itself() {
    let mut tv = Tv::typing(password(10));
    tv.press(Key::Digit(8));
    tv.rest(&nothing());
    tv.changed();
    let until = tv.draw(&nothing()).unwrap();
    assert!(until > tv.now + Duration::from_secs(1) && tv.changed().is_empty());
    tv.now = until;
    assert_eq!(tv.draw(&nothing()), None);
    let changed = tv.changed();
    assert!(!changed.is_empty() && FIELD.around(changed) == FIELD);
    // A dot is the same for every letter.
    let mut others = Tv::typing(password(10));
    others.press(Key::Digit(1));
    others.rest(&nothing());
    assert!(others.canvas.pixels() != tv.canvas.pixels());
    others.now += Duration::from_secs(2);
    others.draw(&nothing());
    assert!(others.canvas.pixels() == tv.canvas.pixels());
}

#[test]
fn most_pixels_stay_the_same_while_the_keyboard_comes_and_goes() {
    let mut tv = Tv::new();
    for keyboard in [Some(password(5)), None] {
        tv.keyboard = keyboard;
        // With a fade, all of the panel would change in each of eleven pictures. In nine of
        // them, a part of it is still there when it goes.
        let written = tv.written(&nothing());
        let panels = written as f32 / (PANEL.width * PANEL.height) as f32;
        assert!(panels < 3.4, "{panels}");
    }
}

#[test]
fn nothing_is_drawn_in_vain_on_the_way() {
    let page = Scene {
        page: Some(Page::default()),
        ..nothing()
    };
    let steps = [
        (nothing(), Some(password(5))),
        (nothing(), None),
        (page.clone(), None),
        (page.clone(), Some(password(5))),
        (page, None),
        (nothing(), None),
    ];
    let mut tv = Tv::new();
    for (scene, keyboard) in steps {
        tv.keyboard = keyboard;
        let mut in_vain = 0;
        let mut before = tv.canvas.pixels();
        while let Some(next) = tv.draw(&scene) {
            // The panel only waits for a picture that is new.
            let is_same = tv.canvas.pixels() == before;
            in_vain += u32::from(is_same && next == tv.now);
            before = tv.canvas.pixels();
            tv.now += PICTURE;
            if next > tv.now {
                break;
            }
        }
        // Only the last one, which is drawn without the copy.
        assert!(in_vain <= 1, "{in_vain}");
    }
}

#[test]
fn the_page_that_asks_waits_behind_the_keyboard() {
    let page = Some(Page {
        title: "Wi-Fi".into(),
        ..Page::default()
    });
    let menu = Scene { page, ..nothing() };
    let mut tv = Tv::new();
    tv.rest(&menu);
    let before = tv.canvas.pixels();
    tv.keyboard = Some(password(5));
    tv.rest(&menu);
    assert_eq!(tv.visible(), PANEL);
    tv.keyboard = None;
    tv.rest(&menu);
    assert!(tv.canvas.pixels() == before);
}

#[test]
fn another_keyboard_can_take_the_place_at_once() {
    let name = || Keyboard::new("Name", false, 1..=24);
    let pin = |new| Keyboard::pin("PIN", new).with("471");
    let all = [
        password(3),
        password(9),
        name(),
        name().with("Xbox"),
        pin(false),
        pin(true),
    ];
    for before in &all {
        for after in &all {
            let mut tv = Tv::typing(before.clone());
            tv.keyboard = Some(after.clone());
            tv.draw(&nothing());
            assert!(tv.is_complete());
        }
    }
}

#[test]
fn a_pin_leaves_more_of_the_picture_free() {
    for new in [false, true] {
        let mut tv = Tv::typing(Keyboard::pin(LONG, new));
        let panel = tv.visible();
        assert_eq!((panel.x, panel.width), (PANEL.x, PANEL.width));
        assert_eq!((panel.y, panel.bottom()), (PANEL.y + 252, PANEL.bottom()));
        for key in [Key::Digit(4), Key::Digit(7), Key::Up, Key::Up, Key::Up] {
            tv.press(key);
            tv.draw(&nothing());
            assert!(tv.is_complete(), "{key:?}");
            assert_eq!(tv.visible(), panel);
        }
    }
}

#[test]
fn every_press_shows_in_the_next_picture() {
    let mut random = 7u32;
    let mut next = |below: usize| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (random >> 16) as usize % below
    };
    let keys = [
        Key::Up,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::Ok,
        Key::Ok,
        Key::Menu,
        Key::Digit(3),
        Key::Button(Button::Louder),
        Key::Button(Button::Quieter),
        Key::Back,
    ];
    let mut tv = Tv::typing(password(9));
    let mut scene = nothing();
    for _ in 0..250 {
        let look = |keyboard: &Keyboard| {
            let text = (keyboard.text().to_vec(), keyboard.cursor());
            (
                text,
                keyboard.keys(),
                keyboard.focus(),
                keyboard.is_hidden(),
            )
        };
        let before = tv.keyboard.as_ref().map(look);
        if tv.press(keys[next(keys.len())]).is_some() {
            tv.keyboard = Some(password(next(60)));
        }
        if next(10) == 0 {
            scene = volume(next(100) as u8, false);
        }
        for i in 0..=next(4) {
            tv.changed();
            tv.draw(&scene);
            assert!(tv.is_complete());
            let is_other = tv.keyboard.as_ref().map(look) != before;
            assert!(i > 0 || !is_other || !tv.changed().is_empty());
            tv.now += PICTURE;
        }
    }
    tv.now += Duration::from_secs(2);
    let mut new = Tv::new();
    (new.keyboard, new.now) = (tv.keyboard.clone(), tv.now);
    for tv in [&mut tv, &mut new] {
        tv.rest(&nothing());
    }
    assert!(tv.canvas.pixels() == new.canvas.pixels());
    assert!(tv.canvas.pixels().contains(&MINT));
}
