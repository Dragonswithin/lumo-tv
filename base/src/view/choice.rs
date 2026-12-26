// SPDX-License-Identifier: GPL-2.0-or-later
//! The choice of the input: a row of cards along the lower edge, one for each socket in
//! the order of their numbers, and a smaller one for the menu behind them. The inputs that
//! are programs, such as Chromecast, have a row of their own above the sockets.
//!
//! The card with the focus is bright. That brightness glides from card to card. The card
//! of the picture on the screen has a bright rim.
use super::part::{Element, Step};
use super::style::{self, DIM, GOLD, INK, MINT, SAFE, SOFT, WHITE, moved, panel};
use super::{Choice, Socket, State};
use crate::area::Area;
use crate::canvas::Canvas;
use crate::input::{Card, Input};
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
const MENU: i32 = 118;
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
    focus: Glide,
    /// The left edge of the bright card, without its lift.
    bright: i32,
}

impl Dock {
    /// The card with its left edge at `x`. Between the last socket and the menu it becomes
    /// narrower.
    fn card(&self, x: i32) -> Area {
        let named = self.choice.sockets.iter().any(|s| s.name.is_some());
        let height = if named { NAMED } else { HEIGHT };
        let left = (self.menu() - x).clamp(0, PITCH);
        let width = MENU + (WIDTH - MENU) * left / PITCH;
        Area::new(x, BOTTOM - height, width, height)
    }

    /// The left edge of the card of the menu.
    fn menu(&self) -> i32 {
        place(self.choice.sockets.len())
    }

    /// The card of Chromecast. The five HDMI cards already fill the safe width, so inputs that
    /// are programs have a row of their own directly above the sockets.
    fn cast(&self) -> Area {
        let width = BEHIND_SIGN + LABEL.width(NAME) + PADDING;
        Area::new(LEFT, self.card(LEFT).y - 118, width, 96)
    }
    fn bright(&self) -> Area {
        let area = match self.choice.focus {
            Card::Socket(Input::CAST) => self.cast(),
            _ => self.card(self.bright),
        };
        grown(area, LIFT)
    }

    /// The words and the drawing of every card. The bright card has its own colors.
    fn contents(&self, canvas: &mut Canvas, bright: bool) {
        let color = |normal| if bright { INK } else { normal };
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
            let card = self.card(place(i));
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
        let left = middle - SMALL.width("Menu") / 2;
        canvas.text(&SMALL, left, words, color(WHITE), "Menu");
    }
}

pub(super) fn words(socket: &Socket) -> String {
    match socket.state {
        State::Empty => "Not connected".into(),
        State::Connected if socket.input == Input::CAST => "From your phone".into(),
        State::Connected => "Connected".into(),
        State::Asleep => "Asleep".into(),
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

/// The left edge of a card, counted from 0.
fn place(card: usize) -> i32 {
    LEFT + PITCH * card as i32
}

/// Whether this card is in the row above the sockets.
fn is_above(card: Card) -> bool {
    matches!(card, Card::Socket(Input::CAST))
}

/// The left edge of the card with the focus.
fn focus(choice: &Choice) -> i32 {
    let mut cards = choice.sockets.iter();
    if is_above(choice.focus) {
        return LEFT;
    }
    let card = cards.position(|socket| Card::Socket(socket.input) == choice.focus);
    place(card.unwrap_or(choice.sockets.len()))
}

fn grown(area: Area, by: i32) -> Area {
    let (width, height) = (area.width + 2 * by, area.height + 2 * by);
    Area::new(area.x - by, area.y - by, width, height)
}

impl Element for Dock {
    type State = Choice;

    fn new(choice: &Choice, _: Instant) -> Self {
        let bright = focus(choice);
        Self {
            choice: choice.clone(),
            focus: Glide::new(bright as f32, MOVE),
            bright,
        }
    }

    fn follow(&mut self, choice: Option<&Choice>, now: Instant) -> Step {
        let (cards, before) = (self.area(), self.bright());
        let mut again = Vec::new();
        if let Some(choice) = choice {
            // For another focus alone, only the bright card has to be drawn again.
            let before_focus = self.choice.focus;
            let same = Choice {
                focus: choice.focus,
                ..self.choice.clone()
            } == *choice;
            let jumps =
                choice.focus != before_focus && (is_above(choice.focus) || is_above(before_focus));
            self.choice.clone_from(choice);
            if jumps {
                self.bright = focus(choice);
                self.focus = Glide::new(self.bright as f32, MOVE);
                again.extend([before, self.bright()]);
            }
            if !same {
                again.push(cards.around(self.area()));
            }
        }
        let target = focus(&self.choice) as f32;
        let bright = self.focus.toward(target, now).round() as i32;
        if bright != self.bright {
            self.bright = bright;
            again.extend(moved(before, self.bright(), RADIUS + LIFT));
        }
        Step {
            again,
            next: self.focus.moves(now).then_some(now),
        }
    }

    fn area(&self) -> Area {
        let mut cards = self.card(LEFT).around(self.card(self.menu()));
        if self.choice.has_cast {
            cards = cards.around(self.cast());
        }
        // The bright card can be on its way from one that is gone.
        grown(cards, LIFT).around(self.bright())
    }

    fn way(&self) -> (i32, i32) {
        (0, 40)
    }

    fn draw(&self, canvas: &mut Canvas) {
        if self.choice.has_cast {
            panel(canvas, self.cast(), RADIUS);
            if self.choice.chosen == Input::CAST {
                canvas.rim(self.cast(), RADIUS, 5, MINT);
            }
        }
        for (i, socket) in self.choice.sockets.iter().enumerate() {
            let card = self.card(place(i));
            panel(canvas, card, RADIUS);
            if socket.input == self.choice.chosen {
                canvas.rim(card, RADIUS, 5, MINT);
            }
        }
        panel(canvas, self.card(self.menu()), RADIUS);
        self.contents(canvas, false);
        let bright = self.bright();
        canvas.rounded(bright, RADIUS + LIFT, MINT);
        canvas.within(bright, |canvas| self.contents(canvas, true));
    }
}
