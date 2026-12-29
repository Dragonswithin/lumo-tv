// SPDX-License-Identifier: GPL-2.0-or-later
//! The keyboard on the screen: a panel low in the picture, with the text above the keys.
//!
//! It comes from below the screen and goes back there, and the menu goes up meanwhile. There
//! is a letter in nearly every row of it. To write all of them in every picture would take
//! the TV too long, so the whole screen moves, see `View::turn`. Over a page of the Hub, which
//! has to stay where it is, only the keyboard does.
//!
//! The bright bar of the focus glides from key to key, over the text while the arrows move
//! the cursor, and to the title. The arrow there means the same as on a page of the menu:
//! back. Everything that the bar covers has dark letters. What the keys do is the work of
//! `Keyboard`.
use super::part::{Element, Step};
use super::style::{
    DIM, INK, MINT, QUIET, RIM, SAFE, SOFT, THICK_GLASS, WHITE, back, faded, moved,
};
use crate::HEIGHT;
use crate::area::Area;
use crate::canvas::Canvas;
use crate::keyboard::{COLUMNS, Cap, Focus, Keyboard, Layer, ROWS, Spot};
use crate::language::{say, tell};
use crate::motion::Glide;
use crate::shape::{convex, line, outline};
use crate::text::{BODY, CODE, Font, LABEL, SMALL};
use std::ops::Range;
use std::time::{Duration, Instant};

/// It is wide enough for eleven keys and as low as it can be. The upper third of the
/// picture stays free, also for the number of a phone and a notice below that.
const PANEL: Area = Area::new(300, SAFE.bottom() - 616, 1320, 616);
pub(super) const RADIUS: i32 = 44;
/// The width and height of a key, with the space around it.
const PITCH: (i32, i32) = (112, 84);
const KEYS: Area = Area::new(
    PANEL.x + 44,
    PANEL.bottom() - 18 - PITCH.1 * ROWS as i32,
    PITCH.0 * COLUMNS as i32,
    PITCH.1 * ROWS as i32,
);
/// Between two keys, on each of their sides.
const SPACE: i32 = 4;
const KEY_RADIUS: i32 = 22;
const FIELD: Area = Area::new(KEYS.x + SPACE, PANEL.y + 74, KEYS.width - 2 * SPACE, 84);
/// The title and what the text still needs.
const HEADER: Area = Area::new(FIELD.x, PANEL.y + 14, FIELD.width, 52);
/// From the edge of the field to the text.
const INSET: i32 = 26;
/// What the arrow before the title takes.
const ARROW: i32 = 34;
const MOVE: Duration = Duration::from_millis(130);
const MENU: &str = "MENU";

/// A keyboard with fewer rows has a lower panel, and everything on it is this much further
/// down than in the constants.
fn depth(keyboard: &Keyboard) -> i32 {
    PITCH.1 * (ROWS - keyboard.rows()) as i32
}

pub struct Board {
    shown: Keyboard,
    keys: Vec<Face>,
    text: Text,
    /// The left, upper, right and lower edge of the bar.
    edges: [Glide; 4],
    bar: Area,
}

fn edges(area: Area) -> [i32; 4] {
    [area.x, area.y, area.right(), area.bottom()]
}

/// A key as it looks without the focus.
#[derive(Clone, PartialEq)]
struct Face {
    area: Area,
    sign: Sign,
    color: u32,
    /// It has a ground of its own, unlike the letters.
    is_button: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Letter(char),
    Word(&'static str),
    Space,
    Delete,
    /// Whether the letters are large, and whether they stay so.
    Shift(bool, bool),
}

/// The text with the place of each letter.
#[derive(PartialEq)]
struct Text {
    letters: Vec<char>,
    /// Where each letter begins, and where the last one ends.
    places: Vec<i32>,
    /// The others are dots.
    readable: Range<usize>,
    cursor: usize,
}

/// In a password, no letter may look like another one.
fn font(keyboard: &Keyboard) -> &'static Font {
    if keyboard.is_secret() { &CODE } else { &LABEL }
}

impl Text {
    fn new(keyboard: &Keyboard, now: Instant) -> Self {
        let letters = keyboard.text().to_vec();
        Self {
            places: font(keyboard).places(&letters.iter().collect::<String>()),
            letters,
            readable: keyboard.readable(now),
            cursor: keyboard.cursor(),
        }
    }

    /// Draw it in this field, with the cursor. If it is too long for the field, the cursor is in the
    /// middle, or closer to the end that it is near.
    fn draw(&self, canvas: &mut Canvas, field: Area, font: &Font, color: u32, cursor: u32) {
        let inside = Area::new(
            field.x + INSET,
            field.y,
            field.width - 2 * INSET,
            field.height,
        );
        let (place, end) = (self.places[self.cursor], self.places[self.letters.len()]);
        let beyond = (end - inside.width).max(0);
        let start = inside.x - (place - inside.width / 2).clamp(0, beyond);
        let middle = inside.y + inside.height / 2;
        let bar = Area::new(start + place, middle - 28, 4, 56);
        canvas.rounded(bar, 2, cursor);
        // Room for the edges of the first and of the last letter.
        let around = Area::new(inside.x - 6, inside.y, inside.width + 12, inside.height);
        canvas.within(around, |canvas| {
            for (i, letter) in self.letters.iter().enumerate() {
                let (left, right) = (start + self.places[i], start + self.places[i + 1]);
                if self.readable.contains(&i) {
                    let line = middle + font.capital / 2;
                    canvas.text(font, left, line, color, letter.encode_utf8(&mut [0; 4]));
                } else {
                    let dot = Area::new((left + right) / 2 - 7, middle - 7, 14, 14);
                    canvas.rounded(dot, 7, color);
                }
            }
        });
    }
}

/// What the text needs or has, in words.
fn note(keyboard: &Keyboard) -> String {
    let (count, length) = (keyboard.text().len(), keyboard.length());
    let what = if keyboard.is_pin() {
        "digits"
    } else {
        "characters"
    };
    if count < *length.start() && *length.start() > 1 {
        tell(&format!("At least {} {what}", length.start()))
    } else if count == *length.end() {
        tell(&format!("No more than {count} {what}"))
    } else if keyboard.is_secret() {
        tell(&format!("{count} {what}"))
    } else {
        String::new()
    }
}

/// How the keys look now.
fn faces(keyboard: &Keyboard) -> Vec<Face> {
    let (layer, depth) = (keyboard.layer(), depth(keyboard));
    let face = |spot: Spot| {
        let (left, top) = (spot.columns.start as i32, spot.row as i32);
        let area = Area::new(
            KEYS.x + PITCH.0 * left + SPACE,
            KEYS.y + depth + PITCH.1 * top + SPACE,
            PITCH.0 * spot.columns.len() as i32 - 2 * SPACE,
            PITCH.1 - 2 * SPACE,
        );
        let is_wide = spot.columns.len() > 1;
        let (sign, color) = match spot.cap {
            Cap::Letter(' ') => (Sign::Space, if is_wide { WHITE } else { SOFT }),
            Cap::Letter(letter) if letter.is_ascii_alphabetic() => (Sign::Letter(letter), WHITE),
            Cap::Letter(letter) => (Sign::Letter(letter), SOFT),
            Cap::Delete if keyboard.text().is_empty() => (Sign::Delete, DIM),
            Cap::Delete => (Sign::Delete, WHITE),
            Cap::Clear if keyboard.text().is_empty() => (Sign::Word(say("Clear")), DIM),
            Cap::Clear => (Sign::Word(say("Clear")), WHITE),
            Cap::Shift => {
                let stays = layer == Layer::Capitals;
                (Sign::Shift(stays || layer == Layer::Large, stays), WHITE)
            }
            Cap::Signs if layer == Layer::Signs => (Sign::Word("abc"), WHITE),
            Cap::Signs => (Sign::Word("#+="), WHITE),
            Cap::Show if keyboard.is_hidden() => (Sign::Word(say("Show")), WHITE),
            Cap::Show => (Sign::Word(say("Hide")), WHITE),
            Cap::Done if keyboard.is_enough() => (Sign::Word(say("Done")), MINT),
            Cap::Done => (Sign::Word(say("Done")), DIM),
        };
        Face {
            area,
            sign,
            color,
            is_button: is_wide || spot.cap == Cap::Delete,
        }
    };
    keyboard.keys().into_iter().map(face).collect()
}

impl Face {
    fn draw(&self, canvas: &mut Canvas, color: u32) {
        let area = self.area;
        if canvas.visible(area).is_empty() {
            return;
        }
        let (x, y) = (area.x + area.width / 2, area.y + area.height / 2);
        let mut write = |font: &Font, text: &str| {
            let left = x - font.width(text) / 2;
            canvas.text(font, left, y + font.capital / 2, color, text);
        };
        match self.sign {
            Sign::Letter(letter) => write(&LABEL, letter.encode_utf8(&mut [0; 4])),
            Sign::Word(word) => write(&BODY, word),
            Sign::Shift(..) => {
                // Beside the arrow the key of a remote control that does the same from
                // everywhere.
                let (arrow, space, width) = (44, 14, SMALL.width(MENU) + 24);
                let left = x - (arrow + space + width) / 2;
                canvas.moved(left + arrow / 2, y, |canvas| self.sign.draw(canvas, color));
                let key = Area::new(left + arrow + space, y - 22, width, 44);
                canvas.rim(key, 12, 2, faded(color, 0.5));
                let line = y + SMALL.capital / 2;
                canvas.text(&SMALL, key.x + 12, line, faded(color, 0.6), MENU);
            }
            sign => canvas.moved(x, y, |canvas| sign.draw(canvas, color)),
        }
    }
}

impl Sign {
    /// Draw a sign that is no letter, around 0, 0.
    fn draw(self, canvas: &mut Canvas, color: u32) {
        let area = Area::new(-40, -30, 80, 60);
        let mut stroke = |from, to| canvas.draw(area, color, line(from, to, 5.0));
        match self {
            Self::Space => {
                stroke((-28.0, 2.0), (-28.0, 12.0));
                stroke((-28.0, 12.0), (28.0, 12.0));
                stroke((28.0, 12.0), (28.0, 2.0));
            }
            Self::Delete => {
                stroke((-3.0, -7.0), (11.0, 7.0));
                stroke((-3.0, 7.0), (11.0, -7.0));
                let form = [
                    (-28.0, 0.0),
                    (-12.0, -18.0),
                    (24.0, -18.0),
                    (24.0, 18.0),
                    (-12.0, 18.0),
                ];
                canvas.draw(area, color, outline(convex(form), 5.0));
            }
            Self::Shift(is_large, stays) => {
                let up = if stays { 4.0 } else { 0.0 };
                let point = convex([(0.0, -21.0 - up), (22.0, 2.0 - up), (-22.0, 2.0 - up)]);
                let stem = [
                    (-9.0, -4.0 - up),
                    (9.0, -4.0 - up),
                    (9.0, 18.0 - up),
                    (-9.0, 18.0 - up),
                ];
                let stem = convex(stem);
                let arrow = move |x: f32, y: f32| point(x, y).min(stem(x, y));
                if is_large {
                    canvas.draw(area, color, arrow);
                } else {
                    canvas.draw(area, color, outline(arrow, 4.5));
                }
                if stays {
                    canvas.draw(area, color, line((-8.0, 22.0), (8.0, 22.0), 5.0));
                }
            }
            Self::Letter(_) | Self::Word(_) => {}
        }
    }
}

impl Board {
    fn header(&self) -> Area {
        HEADER.moved(0, depth(&self.shown))
    }

    fn field(&self) -> Area {
        FIELD.moved(0, depth(&self.shown))
    }

    fn panel(&self) -> Area {
        let depth = depth(&self.shown);
        Area::new(PANEL.x, PANEL.y + depth, PANEL.width, PANEL.height - depth)
    }

    /// The area of what has the focus.
    fn target(&self) -> Area {
        match self.shown.focus() {
            Focus::Title => {
                let width = 2 * INSET + ARROW + LABEL.width(&self.title());
                let header = self.header();
                Area::new(header.x, header.y, width, header.height)
            }
            Focus::Text => self.field(),
            Focus::Key(key) => self.keys[key].area,
        }
    }

    /// The title, as much of it as there is room for beside the note.
    fn title(&self) -> String {
        let note = SMALL.width(&note(&self.shown));
        let room = HEADER.width - 3 * INSET - ARROW - note - 14;
        LABEL.fit(&tell(self.shown.title()), room).into_owned()
    }

    fn write_title(&self, canvas: &mut Canvas, color: u32, sign: u32) {
        let header = self.header();
        let (left, middle) = (header.x + INSET, header.y + header.height / 2);
        back(canvas, left, middle, sign);
        let line = middle + LABEL.capital / 2;
        canvas.text(&LABEL, left + ARROW, line, color, &self.title());
    }

    /// Where the bar is now on its way there.
    fn move_bar(&mut self, now: Instant) -> Area {
        let ends = edges(self.target());
        let mut go = |i: usize| self.edges[i].toward(ends[i] as f32, now).round() as i32;
        let (left, top) = (go(0), go(1));
        Area::new(left, top, go(2) - left, go(3) - top)
    }
}

impl Element for Board {
    type State = Keyboard;
    const FADES: bool = false;

    fn new(keyboard: &Keyboard, now: Instant) -> Self {
        let mut board = Self {
            shown: keyboard.clone(),
            keys: faces(keyboard),
            text: Text::new(keyboard, now),
            edges: [Glide::new(0.0, MOVE); 4],
            bar: Area::default(),
        };
        board.bar = board.target();
        board.edges = edges(board.bar).map(|edge| Glide::new(edge as f32, MOVE));
        board
    }

    fn follow(&mut self, keyboard: Option<&Keyboard>, now: Instant) -> Step {
        // What goes away stays as it is.
        let Some(keyboard) = keyboard else {
            return Step::default();
        };
        let mut again = Vec::new();
        let text = Text::new(keyboard, now);
        if text != self.text {
            self.text = text;
            again.push(self.field());
        }
        if *keyboard != self.shown {
            let keys = faces(keyboard);
            if keyboard.title() != self.shown.title() || keys.len() != self.keys.len() {
                // It asks for another text, maybe on a panel with another height.
                again.push(PANEL);
            } else if note(keyboard) != note(&self.shown) {
                again.push(self.header());
            }
            let others = keys.iter().zip(&self.keys).filter(|(new, old)| new != old);
            again.push(others.fold(Area::default(), |all, (new, _)| all.around(new.area)));
            self.keys = keys;
            self.shown = keyboard.clone();
        }
        let bar = self.move_bar(now);
        if bar != self.bar {
            again.extend(moved(self.bar, bar, KEY_RADIUS));
            self.bar = bar;
        }
        let moves = self.edges.iter().any(|edge| edge.moves(now));
        let until = keyboard.readable_until().filter(|until| *until > now);
        Step {
            again,
            next: if moves { Some(now) } else { until },
        }
    }

    fn area(&self) -> Area {
        self.panel()
    }

    fn way(&self) -> (i32, i32) {
        // Further than out of the screen, so that it is still fast at the edge.
        (0, HEIGHT as i32 - PANEL.y + 120)
    }

    fn draw(&self, canvas: &mut Canvas) {
        let (panel, header, field) = (self.panel(), self.header(), self.field());
        canvas.rounded(panel, RADIUS, THICK_GLASS);
        canvas.rim(panel, RADIUS, 2, RIM);
        self.write_title(canvas, WHITE, SOFT);
        let note = note(&self.shown);
        let left = header.right() - INSET - SMALL.width(&note);
        let line = header.y + (header.height + LABEL.capital) / 2;
        canvas.text(&SMALL, left, line, SOFT, &note);
        canvas.rounded(field, KEY_RADIUS, faded(QUIET, 0.5));
        let font = font(&self.shown);
        self.text.draw(canvas, field, font, WHITE, MINT);
        for key in &self.keys {
            if key.is_button {
                canvas.rounded(key.area, KEY_RADIUS, faded(QUIET, 0.5));
            }
            key.draw(canvas, key.color);
        }
        canvas.rounded(self.bar, KEY_RADIUS, MINT);
        canvas.within(self.bar, |canvas| {
            self.write_title(canvas, INK, INK);
            self.text.draw(canvas, field, font, INK, INK);
            for key in &self.keys {
                key.draw(canvas, INK);
            }
        });
    }
}

#[test]
fn clear_fits_beside_done_in_every_language() {
    use crate::language::{Language, speak};
    let mut address = Keyboard::new("Address", false, 1..=128).with("films.invalid");
    address.review_address();
    for (language, label) in [
        (Language::English, "Clear"),
        (Language::Spanish, "Borrar"),
        (Language::French, "Effacer"),
    ] {
        let caps = speak(language, || faces(&address));
        let clear = &caps[caps.len() - 2];
        assert!(matches!(clear.sign, Sign::Word(text) if text == label));
        assert!(BODY.width(label) + 2 * SPACE <= clear.area.width);
        assert!(clear.area.right() < caps.last().unwrap().area.x);
    }
}
