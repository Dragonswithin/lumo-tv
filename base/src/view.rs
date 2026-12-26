// SPDX-License-Identifier: GPL-2.0-or-later
//! What Lumo TV shows before there is any app.
//!
//! A `Scene` says what should be on the screen. `View::draw` brings a canvas from what it
//! shows to that, as far as it should be by now, and says when the next picture is due.
//! A main loop needs no more than this:
//!
//! ```ignore
//! let next = view.draw(&mut canvas, &scene, Instant::now());
//! layer.update(&mut canvas)?;
//! // Wait for news, but no longer than until `next`.
//! ```
//!
//! `Layer::update` waits for the panel, so a movement goes at the panel's pace. When
//! something has to go is not decided here: it goes when the scene has it no more.
//!
//! Every element has a place of its own, away from the middle of the picture. Only
//! Lumo's name and the words about a missing picture are in the middle, one after the
//! other, because then there is no picture. They do not cover what is behind them. That
//! is the work of the converter's black cover. The menu and the keyboard need much room.
//! Everything that would be in their way waits until they are closed. Nothing ever covers
//! the number for a new phone, and a notice goes below it meanwhile.
mod board;
mod choice;
mod menu;
mod page;
mod part;
mod pin;
mod row;
mod sheet;
mod style;
mod terms;
mod volume;
mod welcome;
mod words;

use crate::area::Area;
use crate::canvas::Canvas;
use crate::input::Input;
use crate::keyboard::Keyboard;
use crate::signal::Signal;
pub use page::{Page, Row, Value};
use part::{Change, Part};
use std::cmp::Reverse;
use std::time::{Duration, Instant};

/// The time from one picture of the panel to the next.
const PICTURE: Duration = Duration::from_micros(16_683);

/// Everything that should be on the screen. The default is nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    /// Lumo's name, for the time until the first picture.
    pub welcome: bool,
    pub volume: Option<Volume>,
    pub choice: Option<Choice>,
    /// What is on the screen, for a moment after a change.
    pub label: Option<Socket>,
    /// The chosen socket, if it has no picture for longer than a change takes.
    pub trouble: Option<Socket>,
    /// One sentence.
    pub notice: Option<String>,
    /// The number that a person has to type into a new phone. It is visible whatever else
    /// there is.
    pub pin: Option<String>,
    /// The menu. While it is open, only the volume, the number, a notice and `terms` are
    /// beside it.
    pub page: Option<Page>,
    /// Where to read Google's terms, beside a page that asks for them.
    pub terms: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    /// 0 to 100.
    pub level: u8,
    pub muted: bool,
}

/// The choice of the input.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// In the order of their numbers. Some can be missing.
    pub sockets: Vec<Socket>,
    /// The input whose picture is on the screen.
    pub chosen: Input,
    pub focus: crate::input::Card,
    /// Whether Chromecast is there, too.
    pub has_cast: bool,
}

/// An HDMI socket, as far as a person has to know it.
#[derive(Clone, Debug, PartialEq)]
pub struct Socket {
    pub input: Input,
    /// The name of the device, if somebody gave it one.
    pub name: Option<String>,
    pub state: State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Nothing is connected.
    Empty,
    /// A device is connected. The TV measures only the picture of the chosen socket, so
    /// this is all that it knows about the others.
    Connected,
    /// A device is connected but sends no picture.
    Asleep,
    Picture(Signal),
}

/// The elements on a canvas, on their way to a scene.
#[derive(Default)]
pub struct View {
    welcome: Part<welcome::Logo>,
    trouble: Part<words::Trouble>,
    label: Part<words::Label>,
    pin: Part<pin::Pin>,
    notice: Part<words::Notice>,
    volume: Part<volume::Pill>,
    choice: Part<choice::Dock>,
    menu: Part<menu::Menu>,
    terms: Part<terms::Terms>,
    board: Part<board::Board>,
    /// For the next element that comes or goes.
    spare: Vec<Canvas>,
}

impl View {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draw what has changed since the last call, always on the same canvas. Returns when
    /// the next picture is due if the scene stays as it is, and `None` means never. A
    /// time that has come already means as soon as the panel has taken this picture.
    pub fn draw(&mut self, canvas: &mut Canvas, scene: &Scene, now: Instant) -> Option<Instant> {
        self.draw_with(canvas, scene, None, now)
    }

    /// The same with a `keyboard`. The page that asks for a text waits behind it.
    pub fn draw_with(
        &mut self,
        canvas: &mut Canvas,
        scene: &Scene,
        keyboard: Option<&Keyboard>,
        now: Instant,
    ) -> Option<Instant> {
        let mut change = Change {
            screen: canvas,
            places: self.places().into(),
            areas: Vec::new(),
            spare: std::mem::take(&mut self.spare),
        };
        // What the menu and the keyboard leave room for, and what they do not.
        let alone = Scene::default();
        let page = scene.page.as_ref().filter(|_| keyboard.is_none());
        let is_free = page.is_none() && keyboard.is_none();
        let open = if is_free { scene } else { &alone };
        // The middle has room for one of the two. The other one has to be gone first.
        let welcome = open.welcome.then_some(&());
        let welcome = welcome.filter(|_| !self.trouble.is_visible());
        let welcome = self.welcome.follow(welcome, now, &mut change);
        let trouble = open.trouble.as_ref().filter(|_| !open.welcome);
        let trouble = trouble.filter(|_| !self.welcome.is_visible());
        let trouble = self.trouble.follow(trouble, now, &mut change);
        let waits = open.welcome && !self.welcome.is_visible();
        let note = scene.notice.clone().map(|sentence| words::Note {
            sentence,
            is_below: scene.pin.is_some(),
        });
        let next = [
            waits.then_some(now),
            welcome,
            trouble,
            self.choice.follow(open.choice.as_ref(), now, &mut change),
            self.label.follow(open.label.as_ref(), now, &mut change),
            self.menu.follow(page, now, &mut change),
            self.terms
                .follow(page.filter(|_| scene.terms).map(|_| &()), now, &mut change),
            self.board.follow(keyboard, now, &mut change),
            self.pin.follow(scene.pin.as_ref(), now, &mut change),
            self.notice.follow(note.as_ref(), now, &mut change),
            self.volume.follow(scene.volume.as_ref(), now, &mut change),
        ];
        // The panel does not take a picture that is the same as before, so there is nothing
        // to wait for.
        let Change {
            mut areas, spare, ..
        } = change;
        self.spare = spare;
        areas.retain(|area| !canvas.visible(*area).is_empty());
        let earliest = if areas.is_empty() { now + PICTURE } else { now };
        // Nothing is drawn twice. The largest area comes first, and the others only add what
        // they have beside it.
        areas.sort_by_key(|area| Reverse(area.width * area.height));
        for (i, area) in areas.iter().enumerate() {
            let mut rest = vec![*area];
            for done in &areas[..i] {
                rest = rest.iter().flat_map(|area| area.without(*done)).collect();
            }
            for area in rest {
                canvas.within(area, |canvas| {
                    canvas.clear(area);
                    self.draw_elements(canvas);
                });
            }
        }
        let next = next.into_iter().flatten().min();
        next.map(|next| next.max(earliest))
    }

    /// Where all elements are now.
    fn places(&self) -> [Area; 10] {
        [
            self.welcome.place(),
            self.trouble.place(),
            self.choice.place(),
            self.menu.place(),
            self.terms.place(),
            self.board.place(),
            self.label.place(),
            self.pin.place(),
            self.notice.place(),
            self.volume.place(),
        ]
    }

    /// Draw all elements as they are now, from the lowest to the uppermost.
    fn draw_elements(&self, canvas: &mut Canvas) {
        self.welcome.draw(canvas);
        self.trouble.draw(canvas);
        self.choice.draw(canvas);
        self.menu.draw(canvas);
        self.terms.draw(canvas);
        self.board.draw(canvas);
        self.label.draw(canvas);
        self.pin.draw(canvas);
        self.notice.draw(canvas);
        self.volume.draw(canvas);
    }
}

#[cfg(test)]
mod tests;
