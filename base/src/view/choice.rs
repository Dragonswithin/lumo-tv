// SPDX-License-Identifier: GPL-2.0-or-later
//! The choice of the input: a row of cards along the lower edge, one for each socket in
//! the order of their numbers, and a smaller one for the menu behind them. The inputs that
//! are programs, Lumo Hub and Chromecast, have a row of their own above the sockets.
//!
//! The card with the focus is bright. That brightness glides from card to card, also from
//! one row to the other. The card of the picture on the screen has a bright rim.
use super::part::{Element, Step};
use super::style::{self, DIM, GOLD, INK, MINT, SAFE, SOFT, WHITE, moved, panel};
use super::{Choice, Socket, State};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::input::{Card, Input};
use crate::language::say;
use crate::motion::Glide;
use crate::signal::Signal;
use crate::text::{LABEL, SMALL};
use lumo_line::cast::NAME;
use std::time::{Duration, Instant};

const LEFT: i32 = SAFE.x;
const BOTTOM: i32 = SAFE.bottom();
/// The card of a socket, and the one of the menu. Five and one of them fill the width of
/// `SAFE`.
const WIDTH: i32 = 310;
pub(super) const MENU: i32 = 118;
const PITCH: i32 = WIDTH + 12;
/// The height without and with the names of devices.
const HEIGHT: i32 = 148;
const NAMED: i32 = 194;
const RADIUS: i32 = 28;
/// It leaves enough room for names like "Nintendo Switch".
const PADDING: i32 = 22;
pub(super) const ROOM: i32 = WIDTH - 2 * PADDING;
/// A program's name begins so far from the left edge of its card, behind its sign.
const BEHIND_SIGN: i32 = 90;
/// The bright card is this much larger on each side.
const LIFT: i32 = 6;
/// How long the brightness takes to another card.
const MOVE: Duration = Duration::from_millis(160);

pub struct Dock {
    choice: Choice,
    /// How far the bright card is on its way, 0 to 1, and between which places.
    way: Glide,
    ends: [Area; 2],
    /// Where it is now.
    bright: Area,
}

impl Dock {
    /// The card of a socket, counted from 0. The one after the last socket is the menu.
    fn card(&self, card: usize) -> Area {
        let named = self.choice.sockets.iter().any(|s| s.name.is_some());
        let height = if named { NAMED } else { HEIGHT };
        let is_menu = card == self.menu();
        let width = if is_menu { MENU } else { WIDTH };
        Area::new(LEFT + PITCH * card as i32, BOTTOM - height, width, height)
    }

    pub(super) fn targets(&self, out: &mut super::Targets) {
        let mut add = |area, card| out.push((area, super::Target::Input(card)));
        for (i, socket) in self.choice.sockets.iter().enumerate() {
            add(self.card(i), Card::Socket(socket.input));
        }
        add(self.card(self.menu()), Card::Menu);
        if self.choice.hub.is_some() {
            add(self.hub(), Card::Hub);
        }
        if self.choice.has_cast {
            add(self.cast(), Card::Socket(Input::CAST));
        }
    }

    fn menu(&self) -> usize {
        self.choice.sockets.len()
    }

    fn hub(&self) -> Area {
        // The five HDMI cards already fill the safe width. Software
        // sources have a row of their own directly above the sockets.
        Area::new(LEFT, self.card(0).y - 118, WIDTH + 24, 96)
    }

    /// The card of Chromecast, beside that of the Hub.
    fn cast(&self) -> Area {
        let left = match self.choice.hub {
            Some(_) => self.hub().right() + PITCH - WIDTH,
            None => LEFT,
        };
        let width = BEHIND_SIGN + LABEL.width(NAME) + PADDING;
        Area {
            x: left,
            width,
            ..self.hub()
        }
    }

    /// The place of the bright card when it rests.
    fn focus(&self) -> Area {
        let card = match self.choice.focus {
            Card::Hub => self.hub(),
            Card::Socket(Input::CAST) => self.cast(),
            focus => {
                let mut cards = self.choice.sockets.iter();
                let card = cards.position(|socket| Card::Socket(socket.input) == focus);
                self.card(card.unwrap_or(self.menu()))
            }
        };
        grown(card, LIFT)
    }

    /// The words and the drawing of every card. The bright card has its own colors.
    fn contents(&self, canvas: &mut Canvas, bright: bool) {
        let color = |normal| if bright { INK } else { normal };
        if self.choice.hub.is_some() {
            let card = self.hub();
            super::welcome::mark(canvas, card.x + PADDING, card.y + 68, 43, color(MINT));
            canvas.text(
                &LABEL,
                card.x + 90,
                card.y + 62,
                color(WHITE),
                lumo_line::hub::NAME,
            );
        }
        if self.choice.has_cast {
            let card = self.cast();
            let (left, line) = (card.x + BEHIND_SIGN, card.y + 62);
            canvas.moved(card.x + BEHIND_SIGN / 2, card.y + 46, |canvas| {
                style::screen(canvas, color(SOFT));
            });
            canvas.text(&LABEL, left, line, color(WHITE), NAME);
        }
        for (i, socket) in self.choice.sockets.iter().enumerate() {
            let there = socket.state != State::Empty;
            let title = color(if there { WHITE } else { SOFT });
            let detail = color(if there { SOFT } else { DIM });
            let card = self.card(i);
            let left = card.x + PADDING;
            canvas.text(&LABEL, left, card.y + 64, title, &socket.input.to_string());
            if let Some(name) = &socket.name {
                canvas.text(&SMALL, left, card.y + 114, title, &SMALL.fit(name, ROOM));
            }
            let words = words(socket);
            canvas.text(
                &SMALL,
                left,
                card.bottom() - 34,
                detail,
                &SMALL.fit(&words, ROOM),
            );
            canvas.moved(
                card.right() - PADDING - 28,
                card.y + 50,
                |canvas| match socket.state {
                    State::Empty => style::socket(canvas, color(DIM), false),
                    State::Connected => style::socket(canvas, color(SOFT), true),
                    State::Asleep => style::moon(canvas, color(GOLD)),
                    State::Picture(_) => style::screen(canvas, color(MINT)),
                },
            );
        }
        let card = self.card(self.menu());
        let (middle, words) = (card.x + MENU / 2, card.bottom() - 34);
        canvas.moved(middle, (card.y + words - 20) / 2, |canvas| {
            style::lines(canvas, color(SOFT));
        });
        let left = middle - SMALL.width(say("Menu")) / 2;
        canvas.text(&SMALL, left, words, color(WHITE), say("Menu"));
    }
}

pub(super) fn words(socket: &Socket) -> String {
    match socket.state {
        State::Empty => say("Not connected").into(),
        State::Connected if socket.input == Input::CAST => say("From your phone").into(),
        State::Connected => say("Connected").into(),
        State::Asleep => say("Asleep").into(),
        // There is no room for the kind of an HDR picture. The label names it.
        State::Picture(signal) if signal.is_hdr() => {
            format!(
                "{} HDR",
                Signal {
                    hdr: None,
                    ..signal
                }
            )
        }
        State::Picture(signal) => signal.to_string(),
    }
}

/// A box between two others: 0 is the first, 1 the second.
fn between([from, to]: [Area; 2], way: f32) -> Area {
    let edge = |from: i32, to: i32| from + ((to - from) as f32 * way).round() as i32;
    let (x, y) = (edge(from.x, to.x), edge(from.y, to.y));
    let right = edge(from.right(), to.right());
    let bottom = edge(from.bottom(), to.bottom());
    Area::new(x, y, right - x, bottom - y)
}

fn grown(area: Area, by: i32) -> Area {
    let (width, height) = (area.width + 2 * by, area.height + 2 * by);
    Area::new(area.x - by, area.y - by, width, height)
}

impl Element for Dock {
    type State = Choice;

    fn new(choice: &Choice, _: Instant) -> Self {
        let mut dock = Self {
            choice: choice.clone(),
            way: Glide::new(1.0, MOVE),
            ends: [Area::default(); 2],
            bright: Area::default(),
        };
        dock.bright = dock.focus();
        dock.ends = [dock.bright; 2];
        dock
    }

    fn follow(&mut self, choice: Option<&Choice>, now: Instant) -> Step {
        let cards = self.area();
        let mut again = Vec::new();
        if let Some(choice) = choice {
            // For another focus alone, only the bright card has to be drawn again.
            let same = Choice {
                focus: choice.focus,
                ..self.choice.clone()
            } == *choice;
            self.choice.clone_from(choice);
            if !same {
                again.push(cards.around(self.area()));
            }
        }
        let focus = self.focus();
        if focus != self.ends[1] {
            self.ends = [self.bright, focus];
            self.way = Glide::new(0.0, MOVE);
        }
        let bright = between(self.ends, self.way.toward(1.0, now));
        if bright != self.bright {
            again.extend(moved(self.bright, bright, RADIUS + LIFT));
            self.bright = bright;
        }
        Step {
            again,
            next: self.way.moves(now).then_some(now),
        }
    }

    fn area(&self) -> Area {
        let mut cards = self.card(0).around(self.card(self.menu()));
        if self.choice.hub.is_some() {
            cards = cards.around(self.hub());
        }
        if self.choice.has_cast {
            cards = cards.around(self.cast());
        }
        // The bright card can be on its way from one that is gone.
        grown(cards, LIFT).around(self.bright)
    }

    fn way(&self) -> (i32, i32) {
        (0, 40)
    }

    fn draw(&self, canvas: &mut Canvas) {
        if let Some(chosen) = self.choice.hub {
            panel(canvas, self.hub(), RADIUS);
            if chosen {
                canvas.rim(self.hub(), RADIUS, 5, MINT);
            }
        }
        if self.choice.has_cast {
            panel(canvas, self.cast(), RADIUS);
            if self.choice.chosen == Input::CAST && self.choice.hub != Some(true) {
                canvas.rim(self.cast(), RADIUS, 5, MINT);
            }
        }
        for (i, socket) in self.choice.sockets.iter().enumerate() {
            let card = self.card(i);
            panel(canvas, card, RADIUS);
            if socket.input == self.choice.chosen && self.choice.hub != Some(true) {
                canvas.rim(card, RADIUS, 5, MINT);
            }
        }
        panel(canvas, self.card(self.menu()), RADIUS);
        self.contents(canvas, false);
        canvas.rounded(self.bright, RADIUS + LIFT, MINT);
        canvas.within(self.bright, |canvas| self.contents(canvas, true));
    }
}
