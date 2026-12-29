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
    }
}
