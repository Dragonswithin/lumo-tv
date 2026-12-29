// SPDX-License-Identifier: GPL-2.0-or-later
//! Closing the input chooser leaves a useful copy below the visible frame.
//! Measure what the caller must write before showing the first row next time.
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
fn idle_clears_only_the_unused_frame_once_and_stops_for_screen_off() {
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
        target.shown = MIDDLE;
        let mut screen = Screen {
            layer: Layer::idle(target),
            canvas,
            graphics: Graphics::new(|| {}),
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
        for frame in 0..=MIDDLE + 1 {
            assert!(pixels(&memory, frame) == blank);
        }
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
        target.shown = MIDDLE;
        for _ in 0..45 {
            target.clear_below(&canvas);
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
        target.clear_below(&Canvas::new());
        assert!(pixels(&memory, lower) == canvas.pixels());
    }
}
