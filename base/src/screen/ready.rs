// SPDX-License-Identifier: GPL-2.0-or-later
//! Check the frames under the first Settings page and the low chooser.
//! Compare physical rows in an ordinary file, including partial preparations.
use super::*;
use crate::HEIGHT;
use crate::frames::{
    MIDDLE,
    tests::{frames, written},
};
use crate::keys::Key;
use crate::settings::Settings;
use crate::slide::Side;
use std::sync::atomic::AtomicUsize;

#[test]
fn reopening_the_chooser_after_idle_does_not_erase_settings() {
    for calls in [false, true] {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::read(""), now);
        tv.press(Key::Input, now);
        let opened = Scene {
            choice: scene(&tv, false).choice,
            ..Scene::default()
        };
        assert!(opened.choice.is_some());
        tv.press(Key::Exit, now);

        let (memory, mut target) = frames(calls);
        let mut view = View::new();
        let mut canvas = Canvas::new();
        target.shown = target.prepare(&mut canvas).unwrap();
        assert_eq!(target.prepare(&mut canvas), None);
        target.shown = MIDDLE;
        let ready = AtomicUsize::new(0);
        let closed = Scene::default();
        for (at, picture, side, frame) in [
            (now, &opened, Side::Below, MIDDLE + 1),
            (now + Duration::from_secs(1), &closed, Side::Above, MIDDLE),
        ] {
            view.draw(&mut canvas, picture, at);
            assert_eq!(view.turn(), Some(side));
            assert!(view.rows() < HEIGHT);
            target
                .begin(frame, side, &mut canvas)
                .write(HEIGHT, &ready)
                .unwrap();
        }

        let mut screen = Screen {
            layer: Layer::idle(target),
            canvas,
            graphics: Graphics::new(|| {}),
            local: None,
            wake: std::sync::Arc::new(|| {}),
            view,
            scene: closed,
            scene_cost: crate::pace::Cost::default(),
            keyboard: None,
            welcome: false,
            failed: false,
        };
        let mut next = Some(now + Duration::from_secs(2));
        let again = now + Duration::from_secs(5);
        while let Some(at) = next {
            assert!(at < again);
            next = screen.show(at, &mut tv);
            assert!(!screen.failed);
        }
        screen.view.draw(&mut screen.canvas, &opened, again);
        assert_eq!(screen.view.turn(), Some(Side::Below));
        let blank = HEIGHT - screen.view.rows();
        assert!(blank > 0);
        let mut target = screen.layer.into_frames();
        assert_eq!(target.shown, MIDDLE);
        let count = written(&memory, || {
            target
                .begin(MIDDLE + 1, Side::Below, &mut screen.canvas)
                .write(blank, &ready)
                .unwrap();
        });
        assert_eq!(count, 0, "pixel writes above the chooser");
        assert_eq!(tv.timing.panel.slide.preview.count, 0);
        assert_eq!(tv.timing.panel.slide.cleared_rows, 0);
    }
}

#[test]
fn idle_stages_only_the_unused_frame_once_and_stops_for_screen_off() {
    use crate::frames::tests::pixels;
    use crate::refresh::PICTURE;
    for calls in [false, true] {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::read(""), now);
        assert!(tv.input().is_socket());
        let (memory, mut target) = frames(calls);
        let mut canvas = Canvas::new();
        target.shown = target.prepare(&mut canvas).unwrap();
        assert_eq!(target.prepare(&mut canvas), None);
        target.shown = 0;
        let mut screen = Screen {
            layer: Layer::idle(target),
            canvas,
            graphics: Graphics::new(|| {}),
            local: None,
            wake: std::sync::Arc::new(|| {}),
            view: View::new(),
            scene: Scene::default(),
            scene_cost: crate::pace::Cost::default(),
            keyboard: None,
            welcome: false,
            failed: false,
        };
        let first = screen.show(now, &mut tv).unwrap();
        assert_eq!(first, now + PICTURE);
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
        assert!(!screen.layer.into_frames().needs_clear());
    }
}

#[test]
fn opening_input_halfway_finishes_the_picture_and_retires_the_clear() {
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
        target.shown = target.prepare(&mut canvas).unwrap();
        assert_eq!(target.prepare(&mut canvas), None);
        target.shown = 0;
        target.stage(&mut canvas, |canvas| crate::frames::tests::paint(canvas, 3));
        for _ in 0..45 {
            target.clear_below();
        }
        assert!(target.needs_clear());
        let mut view = View::new();
        view.draw(&mut canvas, &opened, now);
        assert_eq!(view.turn(), Some(Side::Below));
        let lower = MIDDLE + 1;
        target
            .begin(lower, Side::Below, &mut canvas)
            .write(HEIGHT, &AtomicUsize::new(0))
            .unwrap();
        assert!(!target.needs_clear());
        assert!(pixels(&memory, lower) == canvas.pixels());
        target.shown = MIDDLE;
        target.clear_below();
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
    frames.shown = frames.prepare(&mut canvas).unwrap();
    assert_eq!(frames.prepare(&mut canvas), None);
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
        assert_eq!(frames.clear_below(), 12);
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
    assert_eq!(frames.needs_clear(), chooser && bands < 90);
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
    frames.shown = frames.prepare(&mut canvas).unwrap();
    frames.prepare(&mut canvas);
    frames.shown = 0;
    frames.stage(&mut canvas, |_| ());
    assert!(frames.can_skip_middle());
    let strip = crate::area::Area::new(0, 1050, 240, 30);
    canvas.paint(strip, |_, _| 0xff00_ffff);
    frames.shown = frames.prepare(&mut canvas).unwrap();
    assert_eq!(frames.shown, MIDDLE);
    canvas.clear(strip);
    frames.shown = frames.prepare(&mut canvas).unwrap();
    assert_eq!(frames.shown, 0);
    assert!(!frames.can_skip_middle());
    assert!(frames.needs_another(true));
    assert_eq!(frames.prepare(&mut canvas), None);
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
                frames.shown = frames.prepare(&mut canvas).unwrap();
                frames.prepare(&mut canvas);
                frames.shown = 0;
                frames.stage(&mut canvas, |canvas| {
                    if prepare {
                        View::new().draw(canvas, &page, now);
                    }
                });
                while frames.needs_clear() {
                    assert!(frames.clear_below() > 0);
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
