// SPDX-License-Identifier: GPL-2.0-or-later
//! The elements that are only words: the label at the upper left, the notice at the upper
//! right or below the number for a new phone, and what to do about a missing picture in
//! the middle.
use super::part::{Element, Step};
use super::style::{GOLD, MINT, SAFE, SOFT, WHITE, panel};
use super::{Socket, State, pin};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::language::{say, tell};
use crate::signal::Purpose;
use crate::text::{BODY, LABEL, NAME, TITLE};
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

const LEFT: i32 = SAFE.x;
const RIGHT: i32 = SAFE.right();
const TOP: i32 = SAFE.y;
const HEIGHT: i32 = 96;
const RADIUS: i32 = 30;
const PADDING: i32 = 36;

/// The name of a socket or its device, and the picture that it sends. If Lumo has chosen a picture
/// mode for it, it says what for.
pub struct Label {
    title: String,
    detail: String,
}

/// The most room for the name, and for the name and the picture together. No label is so
/// wide that it reaches a notice or the longest number for a phone.
const TITLE_WIDTH: i32 = 480;
const BOTH_WIDTH: i32 = 736;
/// The space between them.
const SPACE: i32 = 28;

impl Label {
    fn read(socket: &Socket) -> Self {
        let title = socket
            .name
            .clone()
            .unwrap_or_else(|| socket.input.to_string());
        let detail = match socket.state {
            State::Empty => say("Not connected").into(),
            // The TV is still looking for the picture.
            State::Connected => String::new(),
            State::Asleep => say("Asleep").into(),
            State::Picture(signal) => signal.to_string(),
        };
        // The purpose is only there beside the whole name, because the menu says it, too.
        let detail = purpose(socket)
            .map(|word| format!("{detail} \u{b7} {word}"))
            .filter(|both| NAME.width(&title) + BODY.width(both) <= BOTH_WIDTH)
            .unwrap_or(detail);
        // A long name makes room for a picture with long words, such as one in Dolby Vision.
        let room = TITLE_WIDTH.min(BOTH_WIDTH - BODY.width(&detail));
        Self {
            title: NAME.fit(&title, room).into(),
            detail,
        }
    }
}

/// The word for what Lumo has chosen the picture mode for.
fn purpose(socket: &Socket) -> Option<&'static str> {
    match (socket.state, socket.purpose?) {
        (State::Picture(_), Purpose::Film) => Some(say("Film")),
        (State::Picture(_), Purpose::Game) => Some(say("Game")),
        (State::Picture(_), Purpose::Computer) => Some(say("Computer")),
        _ => None,
    }
}

impl Element for Label {
    type State = Socket;

    fn new(socket: &Socket, _: Instant) -> Self {
        Self::read(socket)
    }

    fn follow(&mut self, socket: Option<&Socket>, _: Instant) -> Step {
        let Some(new) = socket.map(Self::read) else {
            return Step::default();
        };
        if (&new.title, &new.detail) == (&self.title, &self.detail) {
            return Step::default();
        }
        let before = self.area();
        *self = new;
        Step {
            again: vec![before.around(self.area())],
            next: None,
        }
    }

    fn area(&self) -> Area {
        let mut width = 2 * PADDING + NAME.width(&self.title);
        if !self.detail.is_empty() {
            width += SPACE + BODY.width(&self.detail);
        }
        Area::new(LEFT, TOP, width, HEIGHT)
    }

    fn way(&self) -> (i32, i32) {
        (0, -32)
    }

    fn draw(&self, canvas: &mut Canvas) {
        panel(canvas, self.area(), RADIUS);
        let (x, y) = (LEFT + PADDING, TOP + (HEIGHT + NAME.capital) / 2);
        canvas.text(&NAME, x, y, WHITE, &self.title);
        let x = x + NAME.width(&self.title) + SPACE;
        canvas.text(&BODY, x, y, SOFT, &self.detail);
    }
}

/// What the notice says, and whether the number for a phone has its place now.
#[derive(Clone, PartialEq)]
pub struct Note {
    pub sentence: String,
    pub is_below: bool,
}

/// One sentence, in up to three lines.
pub struct Notice {
    note: Note,
    lines: Vec<String>,
}

/// With this, no notice at the upper right reaches the middle of the picture.
pub const LINE_WIDTH: i32 = 720;
const LINE: i32 = 52;
/// The bright mark before the sentence, and the space that it takes.
const MARK: i32 = 8;
const MARK_SPACE: i32 = 32;
/// The right and the upper edge of a notice below the number. It is beside the volume there.
const BELOW: (i32, i32) = (1660, pin::BOTTOM + 16);

impl Element for Notice {
    type State = Note;

    fn new(note: &Note, _: Instant) -> Self {
        let lines = BODY.lines(&note.sentence, LINE_WIDTH, 3).into_iter();
        Self {
            note: note.clone(),
            lines: lines.map(Into::into).collect(),
        }
    }

    fn follow(&mut self, note: Option<&Note>, now: Instant) -> Step {
        let Some(note) = note.filter(|note| **note != self.note) else {
            return Step::default();
        };
        let before = self.area();
        *self = Self::new(note, now);
        Step {
            again: vec![before.around(self.area())],
            next: None,
        }
    }

    fn area(&self) -> Area {
        let widest = self.lines.iter().map(|line| BODY.width(line)).max();
        let width = 2 * PADDING + MARK_SPACE + widest.unwrap_or(0);
        let height = HEIGHT + LINE * (self.lines.len() as i32 - 1).max(0);
        let (right, top) = if self.note.is_below {
            BELOW
        } else {
            (RIGHT, TOP)
        };
        Area::new(right - width, top, width, height)
    }

    fn way(&self) -> (i32, i32) {
        (0, -32)
    }

    fn draw(&self, canvas: &mut Canvas) {
        let area = self.area();
        panel(canvas, area, RADIUS);
        let mark = Area::new(area.x + PADDING, area.y + 28, MARK, area.height - 56);
        canvas.rounded(mark, 4, MINT);
        let first = area.y + (HEIGHT + BODY.capital) / 2;
        for (line, y) in self.lines.iter().zip((first..).step_by(LINE as usize)) {
            canvas.text(&BODY, area.x + PADDING + MARK_SPACE, y, WHITE, line);
        }
    }
}

/// Why there is no picture and what helps. It wanders slowly, so that nothing stays in
/// the same place for hours.
pub struct Trouble {
    socket: Socket,
    since: Instant,
    middle: (i32, i32),
}

/// From one of its places to the next.
const WANDER: Duration = Duration::from_millis(100);
/// The way to each side and up and down, in pixels, and the seconds for a round trip.
/// Both together are slower than one pixel in `WANDER`.
const ACROSS: (f32, f32) = (200.0, 240.0);
const DOWN: (f32, f32) = (104.0, 170.0);
const MIDDLE: (i32, i32) = (960, 542);
const TROUBLE_SIZE: (i32, i32) = (1040, 316);

impl Trouble {
    pub fn words(&self) -> (&'static str, [String; 2]) {
        let (title, lines) = match self.socket.state {
            State::Empty => (
                "No signal",
                [
                    "Nothing is connected here.".into(),
                    "Plug in a device, or press Input to choose another.".into(),
                ],
            ),
            State::Connected | State::Asleep => (
                "No signal",
                [
                    "The device is connected but sends no picture.".into(),
                    "Turn it on, or press Input to choose another.".into(),
                ],
            ),
            State::Picture(signal) => (
                "No picture",
                [
                    format!("The TV cannot show {signal}."),
                    "Choose a lower resolution on the device.".into(),
                ],
            ),
        };
        (say(title), lines.map(|line: String| tell(&line)))
    }
}

impl Element for Trouble {
    type State = Socket;

    fn new(socket: &Socket, now: Instant) -> Self {
        Self {
            socket: socket.clone(),
            since: now,
            middle: MIDDLE,
        }
    }

    fn follow(&mut self, socket: Option<&Socket>, now: Instant) -> Step {
        let before = self.area();
        let passed = (now - self.since).as_secs_f32();
        let swing = |(way, round): (f32, f32)| (way * (TAU * passed / round).sin()) as i32;
        let middle = (MIDDLE.0 + swing(ACROSS), MIDDLE.1 + swing(DOWN));
        let new = socket.filter(|socket| **socket != self.socket);
        let same = middle == self.middle && new.is_none();
        self.middle = middle;
        if let Some(socket) = new {
            self.socket.clone_from(socket);
        }
        Step {
            again: if same {
                vec![]
            } else {
                vec![before.around(self.area())]
            },
            next: Some(now + WANDER),
        }
    }

    fn area(&self) -> Area {
        let (width, height) = TROUBLE_SIZE;
        Area::new(
            self.middle.0 - width / 2,
            self.middle.1 - height / 2,
            width,
            height,
        )
    }

    fn way(&self) -> (i32, i32) {
        (0, 0)
    }

    fn draw(&self, canvas: &mut Canvas) {
        let (x, top) = (self.middle.0, self.area().y);
        let (title, lines) = self.words();
        let socket = &self.socket;
        let tag = socket
            .name
            .clone()
            .unwrap_or_else(|| socket.input.to_string());
        let tag = LABEL.fit(&tag, 480);
        let width = LABEL.width(&tag) + 56;
        let around = Area::new(x - width / 2, top, width, 64);
        canvas.rim(around, 32, 3, GOLD);
        let y = top + (64 + LABEL.capital) / 2;
        canvas.text(&LABEL, x - width / 2 + 28, y, GOLD, &tag);
        canvas.text(&TITLE, x - TITLE.width(title) / 2, top + 158, WHITE, title);
        for (line, y) in lines.iter().zip([top + 238, top + 292]) {
            canvas.text(&BODY, x - BODY.width(line) / 2, y, SOFT, line);
        }
    }
}
