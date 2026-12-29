// SPDX-License-Identifier: GPL-2.0-or-later
//! Prepare Settings in the unused lower frame while the input has
//! the screen to itself. Never exchange a frame here. The normal
//! slide compares against the actual page even after a complete pass.
use super::*;
use crate::area::Area;
use crate::menu::Menu;
use crate::refresh::PICTURE;
use crate::view::FirstMenu;
use crate::{HEIGHT, WIDTH};

/// Wait out an entire page movement before doing speculative work.
const IDLE: Duration = Duration::from_millis(350);
/// One small band per refresh. Even at the slowest filmed rate
/// (43 rows per refresh) this asks for less than a third of it.
const BAND: usize = 12;

#[derive(Default)]
pub(super) struct Ready {
    next: Option<Instant>,
    drawing: Option<Box<Drawing>>,
    complete: bool,
}

struct Drawing {
    first: usize,
    page: FirstMenu,
    canvas: Canvas,
}

impl Ready {
    /// A slide from below can reuse the target for something else.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    pub fn follow(
        &mut self,
        tv: &Tv,
        now: Instant,
        idle: bool,
        put: impl FnOnce(usize, &Canvas) -> bool,
    ) -> Option<Instant> {
        if self.complete {
            return None;
        }
        if !idle || !tv.screen_on() || cfg!(feature = "menu-gpu") {
            self.next = None;
            self.drawing = None;
            return None;
        }
        let next = *self.next.get_or_insert(now + IDLE);
        if now < next {
            return Some(next);
        }
        let drawing = self.drawing.get_or_insert_with(|| {
            let page = speak(tv.language(), || Menu::open(now).page(tv));
            Box::new(Drawing {
                first: 0,
                page: FirstMenu::new(&page, now),
                canvas: Canvas::sized(Area::new(0, 0, WIDTH as i32, BAND as i32)),
            })
        });
        drawing.canvas.clear(Area::SCREEN);
        drawing.canvas.moved(0, -(drawing.first as i32), |canvas| {
            drawing.page.draw(canvas)
        });
        let ok = put(drawing.first, &drawing.canvas);
        drawing.first += BAND;
        if !ok || drawing.first >= HEIGHT {
            // Stop on the first failed write. The normal drawing path
            // knows that its copy of the target must be replaced.
            self.drawing = None;
            self.complete = true;
            self.next = None;
        } else {
            self.next = Some(now + PICTURE);
        }
        self.next
    }
}

#[cfg(all(test, not(feature = "menu-gpu")))]
mod tests {
    use super::*;
    use crate::frames::{
        MIDDLE,
        tests::{frames, pixels, refuse, written},
    };
    use crate::settings::Settings;
    use crate::slide::Side;
    use std::sync::atomic::AtomicUsize;

    fn start() -> (Tv, Instant, Canvas) {
        let now = Instant::now();
        let tv = Tv::new(Settings::read(""), now);
        let mut menu = Canvas::new();
        let page = speak(tv.language(), || Menu::open(now).page(&tv));
        let scene = Scene {
            page: Some(page),
            ..Scene::default()
        };
        let mut view = View::new();
        view.draw(&mut menu, &scene, now);
        assert_eq!(view.turn(), Some(Side::Below));
        (tv, now, menu)
    }

    #[test]
    fn the_first_page_is_identical_and_needs_no_writes_when_unchanged() {
        let (tv, now, mut menu) = start();
        for calls in [true, false] {
            let (memory, mut target) = frames(calls);
            let before = pixels(&memory, MIDDLE);
            let above = pixels(&memory, MIDDLE - 1);
            let mut ready = Ready::default();
            let mut rows = 0;
            let mut next = Some(now);
            while let Some(time) = next {
                next = ready.follow(&tv, time, true, |first, picture| {
                    assert_eq!(first, rows);
                    rows += BAND;
                    target.prepare_below(first, picture)
                });
                assert_eq!(target.shown, MIDDLE);
                assert!(rows < HEIGHT + BAND);
            }
            assert!(rows >= HEIGHT);
            assert!(before == pixels(&memory, MIDDLE));
            assert!(above == pixels(&memory, MIDDLE - 1));
            let expected = menu.pixels();
            let actual = pixels(&memory, MIDDLE + 1);
            assert_eq!(actual.iter().zip(&expected).position(|(a, b)| a != b), None);
            let count = written(&memory, || {
                target
                    .begin(MIDDLE + 1, Side::Below, &mut menu)
                    .write(HEIGHT, &AtomicUsize::new(0))
                    .unwrap();
            });
            assert_eq!(count, 0);
        }
    }

    #[test]
    fn a_change_or_failure_can_interrupt_any_preparation() {
        let (tv, now, mut real) = start();
        let blank = Canvas::sized(Area::new(0, 0, WIDTH as i32, BAND as i32));
        for fail in [true, false] {
            let (memory, mut target) = frames(true);
            target.shown = MIDDLE + 1;
            assert!(!target.prepare_below(0, &blank));
            target.shown = MIDDLE;
            let mut ready = Ready::default();
            let mut next = Some(now);
            let mut count = 0;
            while count < 22 {
                next = ready.follow(&tv, next.unwrap(), true, |first, band| {
                    count += 1;
                    if count == 22 && fail {
                        refuse(&mut target);
                    }
                    target.prepare_below(first, band)
                });
            }
            assert_eq!(next.is_none(), fail);
            // Discard the preview and ask for a different picture.
            real.clear(Area::SCREEN);
            real.rounded(Area::new(10, 170, 600, 73), 7, 0xff37_3a70);
            target
                .begin(MIDDLE + 1, Side::Below, &mut real)
                .write(HEIGHT, &AtomicUsize::new(0))
                .unwrap();
            assert!(pixels(&memory, MIDDLE + 1) == real.pixels());
        }
    }

    #[test]
    fn the_ordinary_idle_cpu_canvas_can_finish_without_one_exchange() {
        let (mut tv, now, menu) = start();
        let (memory, mut target) = frames(true);
        let mut canvas = Canvas::new();
        target.shown = target.prepare(&mut canvas).unwrap();
        assert_eq!(target.prepare(&mut canvas), None);
        target.shown = MIDDLE;
        let mut screen = Screen {
            layer: Layer::idle(target),
            canvas,
            graphics: Graphics::new(|| {}),
            view: View::new(),
            ready: Ready::default(),
            scene: Scene::default(),
            scene_cost: crate::pace::Cost::default(),
            keyboard: None,
            welcome: false,
            failed: false,
        };
        let mut time = now;
        for bands in 0..=HEIGHT.div_ceil(BAND) {
            let next = screen.show(time, &mut tv);
            assert!(!screen.failed);
            assert_eq!(tv.timing.panel.slide.preview.count, bands as i64);
            if bands == HEIGHT.div_ceil(BAND) {
                assert!(next.is_none());
                break;
            }
            time = next.unwrap();
            if bands == 0 {
                assert_eq!(time, now + IDLE);
            }
        }
        assert!(menu.pixels() == pixels(&memory, MIDDLE + 1));
        assert!(screen.canvas.pixels() == pixels(&memory, MIDDLE));
        assert_eq!(screen.show(time + IDLE, &mut tv), None);
    }

    #[test]
    fn a_busy_or_dark_screen_does_no_speculative_work() {
        let (mut tv, now, _) = start();
        let mut ready = Ready::default();
        let never = |_: usize, _: &Canvas| panic!("unexpected write");
        assert_eq!(ready.follow(&tv, now, false, never), None);
        assert_eq!(ready.follow(&tv, now, true, never), Some(now + IDLE));
        tv.listen();
        assert_eq!(ready.follow(&tv, now + IDLE, true, never), None);
        tv.listen();
        let start = now + IDLE + PICTURE;
        assert_eq!(ready.follow(&tv, start, true, never), Some(start + IDLE));
        let first = start + IDLE;
        assert_eq!(
            ready.follow(&tv, first, true, |row, _| row == 0),
            Some(first + PICTURE)
        );
        assert_eq!(ready.follow(&tv, first + PICTURE, false, never), None);
        assert!(ready.drawing.is_none());
    }
}
