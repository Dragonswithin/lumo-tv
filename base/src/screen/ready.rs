// SPDX-License-Identifier: GPL-2.0-or-later
//! Check the frames under the first Settings page and the low chooser.
//! Compare physical rows in an ordinary file, including partial preparations.
use super::*;
use crate::HEIGHT;
use crate::frames::{
    Frames, MIDDLE,
    tests::{frames, written},
};
use crate::keys::Key;
use crate::settings::Settings;
use crate::slide::Side;
use std::sync::atomic::AtomicUsize;

/// A screen with nothing on it. Its driver refuses every exchange of the frames.
fn screen(frames: Frames, canvas: Canvas, view: View) -> Screen {
    Screen {
        layer: Layer::idle(frames),
        canvas,
        graphics: Graphics::new(|| {}),
        local: None,
        wake: std::sync::Arc::new(|| {}),
        view,
        scene: Scene::default(),
        scene_cost: crate::pace::Cost::default(),
        keyboard: None,
        welcome: false,
        failed: false,
    }
}

/// How many pixels a key has to write to open the menu, before its first step and in all.
/// Chromecast is on, and Hub has used all frames before. `rests` is whether nothing was over
/// the film for long enough.
fn menu_after_the_hub(calls: bool, rests: bool) -> (usize, usize) {
    use crate::frames::tests::{paint, pixels};
    use crate::settings::cast::GOOGLE_TERMS;
    let now = Instant::now();
    let mut tv = Tv::new(Settings::read(""), now);
    tv.found(vec![&GOOGLE_TERMS]);
    tv.change(&GOOGLE_TERMS, 1, now);
    tv.press(Key::Socket(Input::CAST), now);
    tv.release();
    assert_eq!(tv.input(), Input::CAST);
    let (memory, mut target) = frames(calls);
    let mut canvas = Canvas::new();
    let ready = AtomicUsize::new(0);
    for (frame, side) in [(MIDDLE + 1, Side::Below), (0, Side::Above)] {
        canvas.clear(crate::area::Area::SCREEN);
        if side == Side::Below {
            paint(&mut canvas, 3);
        }
        let mut writer = target.begin(frame, side, &mut canvas);
        writer.write(HEIGHT, &ready).unwrap();
    }
    assert_eq!(target.prepare(&mut canvas, true), None);
    let mut screen = screen(target, canvas, View::new());
    let mut at = now;
    while rests && let Some(next) = screen.show(at, &mut tv) {
        assert!(next < now + Duration::from_secs(2));
        at = next;
    }
    assert!(!screen.failed);
    tv.press(Key::Menu, at);
    let page = Scene {
        page: scene(&tv, false).page,
        ..Scene::default()
    };
    screen.view.draw(&mut screen.canvas, &page, at);
    assert_eq!(screen.view.turn(), Some(Side::Below));
    let mut target = screen.layer.into_frames();
    assert_eq!(target.can_skip_middle(), rests);
    let first = crate::slide::Slide::new(MIDDLE * HEIGHT, 2 * HEIGHT, HEIGHT, at).needs(at);
    let mut before = 0;
    let all = written(&memory, || {
        let mut writer = target.begin(MIDDLE + 1, Side::Below, &mut screen.canvas);
        writer.write(first, &ready).unwrap();
        let rows = &pixels(&memory, MIDDLE + 1)[..first * crate::WIDTH];
        before = rows.iter().filter(|&&pixel| pixel != 7).count();
        writer.write(HEIGHT, &ready).unwrap();
    });
    (before, all)
}

#[test]
fn the_menu_is_ready_over_a_film_again_after_the_hub_used_its_frame() {
    for calls in [false, true] {
        let [late, ready] = [false, true].map(|rests| menu_after_the_hub(calls, rests));
        println!("menu after the hub, calls={calls}: {late:?} -> {ready:?}");
        assert_eq!(late.1, crate::WIDTH * HEIGHT);
        assert!(ready.0 * 20 < late.0 && ready.1 * 20 < late.1);
    }
}

#[test]
fn the_chooser_leaves_the_page_of_the_menu_alone() {
    for calls in [false, true] {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::read(""), now);
        tv.press(Key::Input, now);
        let opened = Scene {
            choice: scene(&tv, false).choice,
            ..Scene::default()
        };
        assert!(opened.choice.is_some());
        let (memory, mut frames) = frames(calls);
        let (mut view, mut canvas) = (View::new(), Canvas::new());
        frames.shown = frames.prepare(&mut canvas, false).unwrap();
        frames.shown = frames.resting(true);
        frames.stage(&mut canvas, |canvas| crate::frames::tests::paint(canvas, 3));
        while frames.needs_page() {
            frames.write_page();
        }
        let page = crate::frames::tests::pixels(&memory, MIDDLE + 1);
        for picture in 0..4 {
            let at = now + Duration::from_secs(picture);
            let scene = if picture % 2 == 0 {
                &opened
            } else {
                &Scene::default()
            };
            view.draw(&mut canvas, scene, at);
            let side = view.turn().unwrap();
            let frame = frames.beside(side).unwrap();
            assert_eq!(frame, if picture % 2 == 0 { MIDDLE } else { 0 });
            let mut writer = frames.begin(frame, side, &mut canvas);
            writer.write(HEIGHT, &AtomicUsize::new(0)).unwrap();
            // At rest, the middle one is blank again.
            if frame == 0 {
                assert_eq!(frames.prepare(&mut canvas, true), None);
            }
        }
        assert!(frames.can_skip_middle() && !frames.needs_page());
        assert!(crate::frames::tests::pixels(&memory, MIDDLE + 1) == page);
    }
}

#[test]
fn idle_prepares_only_the_lower_frame_and_stops_for_screen_off() {
    use crate::frames::tests::pixels;
    use crate::refresh::PICTURE;
    for calls in [false, true] {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::read(""), now);
        assert!(tv.input().is_socket());
        let (memory, mut target) = frames(calls);
        let mut canvas = Canvas::new();
        target.shown = target.prepare(&mut canvas, false).unwrap();
        assert_eq!(target.prepare(&mut canvas, false), None);
        target.shown = 0;
        let mut screen = screen(target, canvas, View::new());
        let first = screen.show(now, &mut tv).unwrap();
        assert_eq!(first, now + crate::layer::SETTLE);
        let next = screen.show(first, &mut tv).unwrap();
        let partial = pixels(&memory, MIDDLE + 1);
        assert_eq!(partial[0], 0);
        assert_ne!(*partial.last().unwrap(), 0);
        assert_eq!(screen.show(first, &mut tv), Some(next));
        tv.press(Key::Listen, next);
        assert!(!tv.screen_on());
        assert_eq!(screen.show(next, &mut tv), None);
        assert!(pixels(&memory, MIDDLE + 1) == partial);
        assert_eq!(tv.timing.panel.slide.cleared_rows, 12);
        tv.press(Key::On, next);
        assert!(tv.screen_on());
        let mut at = next;
        while let Some(wake) = screen.show(at, &mut tv) {
            assert!(wake >= at + PICTURE && wake < now + Duration::from_secs(2));
            at = wake;
        }
        assert_eq!(screen.show(at + PICTURE, &mut tv), None);
        assert!(!screen.failed);
        let blank = screen.canvas.pixels();
        for frame in 0..=MIDDLE {
            assert!(pixels(&memory, frame) == blank);
        }
        tv.press(Key::Menu, at);
        let page = Scene {
            page: scene(&tv, false).page,
            ..Scene::default()
        };
        let mut rendered = Canvas::new();
        View::new().draw(&mut rendered, &page, at);
        assert!(pixels(&memory, MIDDLE + 1) == rendered.pixels());
        assert!(blank != rendered.pixels());
        assert_eq!(tv.timing.panel.slide.preview.count, 90);
        assert_eq!(tv.timing.panel.slide.cleared_rows, HEIGHT as i64);
        assert!(!screen.layer.into_frames().needs_page());
    }
}

#[test]
fn a_picture_for_the_lower_frame_ends_the_page_halfway() {
    use crate::frames::tests::pixels;
    for calls in [false, true] {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::read(""), now);
        tv.press(Key::Input, now);
        let opened = Scene {
            choice: scene(&tv, false).choice,
            ..Scene::default()
        };
        let (memory, mut target) = frames(calls);
        let mut canvas = Canvas::new();
        target.shown = target.prepare(&mut canvas, false).unwrap();
        assert_eq!(target.prepare(&mut canvas, false), None);
        target.shown = 0;
        target.stage(&mut canvas, |canvas| crate::frames::tests::paint(canvas, 3));
        for _ in 0..45 {
            target.write_page();
        }
        assert!(target.needs_page());
        let mut view = View::new();
        view.draw(&mut canvas, &opened, now);
        assert_eq!(view.turn(), Some(Side::Below));
        let lower = MIDDLE + 1;
        target
            .begin(lower, Side::Below, &mut canvas)
            .write(HEIGHT, &AtomicUsize::new(0))
            .unwrap();
        assert!(pixels(&memory, lower) == canvas.pixels());
        assert_eq!(target.write_page(), 0);
        target.shown = 0;
        // The rest of the old page doesn't come any more.
        assert!(target.needs_page());
        assert_eq!(target.write_page(), 0);
        assert!(pixels(&memory, lower) == canvas.pixels());
    }
}

struct Display<'a> {
    memory: &'a std::fs::File,
    at: Instant,
    /// First physical row of the frame being filled.
    target: usize,
    wanted: Vec<u32>,
    shown: usize,
}

impl crate::slide::Panel for Display<'_> {
    fn free(&mut self) {}

    fn next(&mut self) -> Instant {
        self.at += crate::refresh::PICTURE;
        self.at
    }

    fn show(&mut self, row: usize, _: bool) -> Result<()> {
        let shift = self.target.checked_sub(row).unwrap();
        assert!(shift <= HEIGHT);
        let from = crate::frames::tests::rows_from(self.memory, row);
        let (empty, incoming) = from.split_at(shift * crate::WIDTH);
        assert!(empty.iter().all(|pixel| *pixel == 0));
        assert!(incoming == &self.wanted[..incoming.len()]);
        self.shown += 1;
        Ok(())
    }
}

fn first_turn(calls: bool, chooser: bool, changed: bool, bands: usize) {
    use crate::slide::{Panel, go_on, turn};
    let (memory, mut frames) = frames(calls);
    let mut canvas = Canvas::new();
    frames.shown = frames.prepare(&mut canvas, false).unwrap();
    assert_eq!(frames.prepare(&mut canvas, false), None);
    frames.shown = frames.resting(true);
    assert_eq!(frames.shown, 0);
    let now = Instant::now();
    let mut tv = Tv::new(Settings::read(""), now);
    let mut settings = Scene {
        page: Some(crate::menu::Menu::open(now).page(&tv)),
        ..Scene::default()
    };
    frames.stage(&mut canvas, |page| {
        View::new().draw(page, &settings, now);
    });
    for _ in 0..bands {
        assert_eq!(frames.write_page(), 12);
    }
    assert!(frames.can_skip_middle());
    if changed {
        let page = settings.page.as_mut().unwrap();
        page.clock = "16:08".into();
        page.title = "Different title".into();
        page.help = "Different help at the bottom".into();
    }
    let wanted = if chooser {
        tv.press(Key::Input, now);
        Scene {
            choice: scene(&tv, false).choice,
            ..Scene::default()
        }
    } else {
        settings
    };
    let mut view = View::new();
    view.draw(&mut canvas, &wanted, now);
    let side = view.turn().unwrap();
    assert_eq!(side, Side::Below);
    let target = if chooser { MIDDLE } else { MIDDLE + 1 };
    let mut display = Display {
        memory: &memory,
        at: now,
        target: target * HEIGHT,
        wanted: canvas.pixels(),
        shown: 0,
    };
    let mut active = None;
    turn(
        &mut active,
        (side, view.rows()),
        &mut canvas,
        &mut frames,
        &mut display,
    )
    .unwrap();
    while active.is_some() {
        assert!(display.shown < 32);
        go_on(
            &mut active,
            display.next(),
            &mut canvas,
            &mut frames,
            &mut display,
        )
        .unwrap();
    }
    assert!(display.shown > 1);
    assert_eq!(frames.shown, target);
    assert!(crate::frames::tests::pixels(&memory, target) == display.wanted);
    assert_eq!(frames.needs_page(), !chooser || bands < 90);
}

#[test]
fn the_chooser_and_settings_use_different_frames_from_idle() {
    for calls in [false, true] {
        first_turn(calls, true, false, 90);
        first_turn(calls, false, true, 90);
    }
}

#[test]
fn the_unwritten_tail_of_an_identical_page_still_needs_a_write() {
    for calls in [false, true] {
        first_turn(calls, false, false, 45);
    }
}

#[test]
fn a_changed_middle_frame_cannot_be_used_as_a_blank() {
    let (_memory, mut frames) = frames(true);
    let mut canvas = Canvas::new();
    frames.shown = frames.prepare(&mut canvas, false).unwrap();
    frames.prepare(&mut canvas, false);
    frames.shown = 0;
    frames.stage(&mut canvas, |_| ());
    assert!(frames.can_skip_middle());
    let strip = crate::area::Area::new(0, 1050, 240, 30);
    canvas.paint(strip, |_, _| 0xff00_ffff);
    frames.shown = frames.prepare(&mut canvas, false).unwrap();
    assert_eq!(frames.shown, MIDDLE);
    canvas.clear(strip);
    frames.shown = frames.prepare(&mut canvas, false).unwrap();
    assert_eq!(frames.shown, 0);
    assert!(!frames.can_skip_middle());
    assert!(frames.needs_another(true));
    assert_eq!(frames.prepare(&mut canvas, false), None);
    assert!(frames.can_skip_middle());
    assert!(!frames.needs_another(true));
}

#[test]
fn an_idle_page_saves_writes_without_moving_the_chooser_cost() {
    use crate::frames::tests::pixels;
    use crate::settings::cast::GOOGLE_TERMS;
    for calls in [false, true] {
        for chooser in [false, true] {
            let measure = |prepare: bool| {
                let now = Instant::now();
                let mut tv = Tv::new(Settings::read(""), now);
                tv.found(vec![&GOOGLE_TERMS]);
                tv.change(&GOOGLE_TERMS, 1, now);
                let mut page = Scene {
                    page: Some(crate::menu::Menu::open(now).page(&tv)),
                    ..Scene::default()
                };
                page.page.as_mut().unwrap().clock = "16:08".into();
                let (memory, mut frames) = frames(calls);
                let mut canvas = Canvas::new();
                frames.shown = frames.prepare(&mut canvas, false).unwrap();
                frames.prepare(&mut canvas, false);
                frames.shown = 0;
                frames.stage(&mut canvas, |canvas| {
                    if prepare {
                        View::new().draw(canvas, &page, now);
                    }
                });
                while frames.needs_page() {
                    assert!(frames.write_page() > 0);
                }
                let target = if chooser {
                    tv.press(Key::Input, now);
                    page = Scene {
                        choice: scene(&tv, false).choice,
                        ..Scene::default()
                    };
                    MIDDLE
                } else {
                    tv.press(Key::Socket(Input::CAST), now);
                    tv.release();
                    assert_eq!(tv.input(), Input::CAST);
                    let mut actual = crate::menu::Menu::open(now).page(&tv);
                    actual.clock = "16:09".into();
                    page.page = Some(actual);
                    MIDDLE + 1
                };
                let mut view = View::new();
                view.draw(&mut canvas, &page, now);
                let mut motion = crate::slide::Slide::new(
                    target * HEIGHT - view.rows(),
                    target * HEIGHT,
                    view.rows(),
                    now,
                );
                let prefix = motion.needs(now) * crate::WIDTH;
                let count = written(&memory, || {
                    frames
                        .begin(target, Side::Below, &mut canvas)
                        .write(HEIGHT, &AtomicUsize::new(0))
                        .unwrap();
                });
                let all = pixels(&memory, target);
                let first = all[..prefix].iter().filter(|&&pixel| pixel != 7).count();
                (first, count)
            };
            let before = measure(false);
            let after = measure(true);
            println!("first calls={calls} chooser={chooser} {before:?} -> {after:?}");
            if chooser {
                assert_eq!(before, after);
            } else {
                assert!(after.0 < before.0 && after.1 < before.1);
            }
        }
    }
}
