// SPDX-License-Identifier: GPL-2.0-or-later
//! The code for a first pairing over Bluetooth, or the question with its number, beside the
//! page `menu::code`.
//!
//! Like the digits in `radio`, they go straight from the state to the canvas. No `Page`, no
//! `Scene` and nothing that can be printed ever has them. `tv::setup` decides what is there.
use super::sheet::PANEL;
use super::style::{INK, SOFT, WHITE, panel};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::language::say;
use crate::qr::{SIZE, Symbol};
use crate::text::{BODY, NAME, NUMBER, SMALL};
use std::sync::Arc;

/// A phone reads squares of this size from half a meter to three meters away.
const SQUARE: i32 = 16;
/// A camera needs a bright rim as wide as four squares.
const RIM: i32 = 4;
const TILE: i32 = (SIZE as i32 + 2 * RIM) * SQUARE;
const PADDING: i32 = 36;
const RADIUS: i32 = 36;
/// Below the tile is the time that is left. The volume stands to the right of the panel, and
/// a short notice above it.
const LEFT: i32 = PANEL.right() + 160;
const BELOW: i32 = 92;
const CODE: Area = Area::new(LEFT, 176, TILE + 2 * PADDING, PADDING + TILE + BELOW);
const CLOCK: Area = Area::new(
    CODE.x + PADDING,
    CODE.y + PADDING + TILE + 4,
    TILE,
    BELOW - 8,
);
const QUESTION: Area = Area::new(LEFT - 64, 290, 792, 500);
const LINE: i32 = 52;
const SMALL_LINE: i32 = 42;

const ASKS: &str = "Let Lumo Remote control this TV?";
const SHOWS: &str = "Allow only if your phone shows";
const REPLACES: &str = "This replaces that phone’s earlier key.";

/// What is beside the page.
#[derive(Clone)]
pub enum SetupPicture {
    /// The code, and for how many seconds it is good.
    Code(Arc<Symbol>, u16),
    /// The number on the phone, and whether the TV knows this phone already.
    Question([u8; 4], bool),
}

impl SetupPicture {
    fn area(&self) -> Area {
        match self {
            Self::Code(..) => CODE,
            Self::Question(..) => QUESTION,
        }
    }

    /// The part that is another one after `before`. `None` if nothing is.
    fn change(&self, before: &Self) -> Option<Area> {
        match (self, before) {
            (Self::Code(new, left), Self::Code(old, was)) if Arc::ptr_eq(new, old) => {
                (left != was).then_some(CLOCK)
            }
            (Self::Question(new, again), Self::Question(old, was)) => {
                ((new, again) != (old, was)).then_some(QUESTION)
            }
            _ => Some(self.area().around(before.area())),
        }
    }
}

#[derive(Default)]
pub(super) struct Card {
    shown: Option<SetupPicture>,
    /// What the canvas does not show yet.
    changed: Vec<Area>,
}

impl Card {
    pub(super) fn set(&mut self, next: Option<SetupPicture>) {
        let change = match (&next, &self.shown) {
            (Some(next), Some(before)) => next.change(before),
            (Some(one), None) | (None, Some(one)) => Some(one.area()),
            (None, None) => None,
        };
        self.changed.extend(change);
        self.shown = next;
    }

    pub(super) fn visible(&self) -> bool {
        self.shown.is_some() || !self.changed.is_empty()
    }

    /// Whether a person can read the question on the last canvas.
    pub(super) fn asks(&self) -> bool {
        matches!(self.shown, Some(SetupPicture::Question(..))) && self.changed.is_empty()
    }

    pub(super) fn update(&mut self, areas: &mut Vec<Area>) {
        areas.append(&mut self.changed);
    }

    pub(super) fn draw(&self, canvas: &mut Canvas) {
        let Some(shown) = &self.shown else { return };
        if canvas.visible(shown.area()).is_empty() {
            return;
        }
        panel(canvas, shown.area(), RADIUS);
        match shown {
            SetupPicture::Code(symbol, left) => draw_code(canvas, symbol, *left),
            SetupPicture::Question(number, again) => draw_question(canvas, *number, *again),
        }
    }
}

fn draw_code(canvas: &mut Canvas, symbol: &Symbol, left: u16) {
    let tile = Area::new(CODE.x + PADDING, CODE.y + PADDING, TILE, TILE);
    canvas.rounded(tile, 16, WHITE);
    for row in 0..SIZE {
        for column in (0..SIZE).filter(|column| symbol.is_dark(*column, row)) {
            let x = tile.x + (RIM + column as i32) * SQUARE;
            let y = tile.y + (RIM + row as i32) * SQUARE;
            canvas.paint(Area::new(x, y, SQUARE, SQUARE), |_, _| INK);
        }
    }
    let time = format!("{}:{:02}", left / 60, left % 60);
    let x = CLOCK.x + (CLOCK.width - NAME.width(&time)) / 2;
    let y = CLOCK.y + (CLOCK.height + NAME.capital) / 2;
    canvas.text(&NAME, x, y, WHITE, &time);
}

fn draw_question(canvas: &mut Canvas, number: [u8; 4], again: bool) {
    let width = QUESTION.width - 2 * PADDING;
    let middle = |width: i32| QUESTION.x + (QUESTION.width - width) / 2;
    for (line, y) in BODY.lines(say(ASKS), width, 2).iter().zip(0..) {
        let y = QUESTION.y + 78 + LINE * y;
        canvas.text(&BODY, middle(BODY.width(line)), y, WHITE, line);
    }
    let shows = say(SHOWS);
    let y = QUESTION.y + 204;
    canvas.text(&SMALL, middle(SMALL.width(shows)), y, SOFT, shows);
    let digits = number.map(char::from).iter().collect::<String>();
    let y = QUESTION.y + 344;
    canvas.text(&NUMBER, middle(NUMBER.width(&digits)), y, WHITE, &digits);
    if again {
        for (line, y) in SMALL.lines(say(REPLACES), width, 2).iter().zip(0..) {
            let y = QUESTION.y + 416 + SMALL_LINE * y;
            canvas.text(&SMALL, middle(SMALL.width(line)), y, SOFT, line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::{Language, speak};
    use crate::qr::{BYTES, tests::read};
    use crate::view::{Scene, View};
    use crate::{HEIGHT, WIDTH};
    use std::time::Instant;

    fn code(content: &[u8; BYTES]) -> SetupPicture {
        SetupPicture::Code(Arc::new(Symbol::new(content)), 120)
    }

    /// As a camera sees it: the squares, from the middle of each one.
    fn seen(canvas: &Canvas) -> Vec<u8> {
        let pixels = canvas.pixels();
        let at = |square: usize| (4 * square + 2) * 4;
        let first = (CODE.x + PADDING + 64, CODE.y + PADDING + 64);
        read(|column, row| {
            let (x, y) = (first.0 as usize + at(column), first.1 as usize + at(row));
            pixels[y * WIDTH + x] & 0xff < 0x80
        })
    }

    #[test]
    fn a_camera_reads_the_code_and_nothing_stays_of_it() {
        let now = Instant::now();
        let (mut view, mut canvas) = (View::new(), Canvas::new());
        let scene = Scene::default();
        let clear = canvas.pixels();
        for content in [[7; BYTES], [0xa5; BYTES]] {
            view.setup(Some(code(&content)));
            view.draw(&mut canvas, &scene, now);
            assert_eq!(seen(&canvas), content);
            assert!(view.radio_prompt() && !view.setup_asks());
        }
        view.setup(Some(SetupPicture::Question(*b"0042", true)));
        assert!(!view.setup_asks(), "nobody has seen it yet");
        view.draw(&mut canvas, &scene, now);
        assert!(view.setup_asks());
        let asks = canvas.pixels();
        view.setup(Some(SetupPicture::Question(*b"0043", true)));
        view.draw(&mut canvas, &scene, now);
        assert!(canvas.pixels() != asks);
        view.setup(None);
        view.draw(&mut canvas, &scene, now);
        assert!(canvas.pixels() == clear && !view.radio_prompt() && !view.setup_asks());
    }

    #[test]
    fn only_the_time_is_drawn_again_each_second() {
        let symbol = Arc::new(Symbol::new(&[1; BYTES]));
        let mut card = Card::default();
        let mut set = |left| {
            card.set(Some(SetupPicture::Code(symbol.clone(), left)));
            let mut areas = Vec::new();
            card.update(&mut areas);
            areas
        };
        assert_eq!(set(120), [CODE]);
        assert_eq!(set(120), []);
        assert_eq!(set(119), [CLOCK]);
    }

    #[test]
    fn everything_has_room_in_each_language() {
        assert_eq!(TILE, 656, "the size in the contract");
        let screen = Area::new(0, 0, WIDTH as i32, HEIGHT as i32);
        for area in [CODE, QUESTION] {
            assert_eq!(area.common(screen), area);
            assert!(area.x > PANEL.right() && area.right() <= 1684, "the volume");
        }
        let width = QUESTION.width - 2 * PADDING;
        for language in Language::ALL {
            speak(language, || {
                for (font, text) in [(&BODY, say(ASKS)), (&SMALL, say(REPLACES))] {
                    let lines = font.lines(text, width, 9);
                    assert!(lines.len() <= 2, "{text}");
                }
                assert!(SMALL.width(say(SHOWS)) <= width);
            });
        }
    }
}
