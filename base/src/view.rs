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
mod hub;
mod menu;
mod page;
mod part;
mod pin;
mod pointer;
pub(crate) use pointer::{Target, Targets};
mod radio;
mod row;
#[cfg(feature = "bluetooth-setup")]
mod setup;
mod sheet;
mod style;
mod terms;
mod volume;
mod welcome;
mod words;

use crate::HEIGHT;
use crate::area::Area;
use crate::canvas::Canvas;
use crate::graphics::{Controls, Overlay};
use crate::input::Input;
use crate::keyboard::Keyboard;
use crate::refresh::PICTURE;
use crate::signal::{Purpose, Signal};
use crate::slide::Side;
pub use hub::Hub;
use hub::Stage;
pub(crate) use hub::WebView;
pub(crate) use hub::{GALLERY_SIZE, PlayerLayout};
pub use page::{Page, Row, Value};
use part::{Change, Element, Part};
#[cfg(feature = "bluetooth-setup")]
pub(crate) use setup::SetupPicture;
use std::cmp::{Ordering, Reverse};
use std::sync::Arc;
use std::time::Instant;

/// Everything that should be on the screen. The default is nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub hub: Option<Box<Hub>>,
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
    /// When present, whether the Hub is the selected source.
    pub hub: Option<bool>,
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
    /// What Lumo has chosen the picture mode for, if it has.
    pub purpose: Option<Purpose>,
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
    hub: Stage,
    local: bool,
    repaint_local: bool,
    cursor: pointer::Cursor,
    prompt: radio::Prompt,
    #[cfg(feature = "bluetooth-setup")]
    setup: setup::Card,
    /// From where the last picture comes, if it pushes the one before off the screen, and
    /// how many rows of the screen move for that.
    turn: Option<(Side, usize)>,
    /// Keep only the transparent portions that must sit over video.
    /// Static TV controls are shared across frames and redraws.
    pub(crate) controls: Controls,
    controls_at: Option<Instant>,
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
    pub(crate) fn radio_code(&mut self, number: Option<u32>) {
        self.prompt.set(number);
    }

    /// The code or the question of a first pairing over Bluetooth.
    #[cfg(feature = "bluetooth-setup")]
    pub(crate) fn setup(&mut self, picture: Option<SetupPicture>) {
        self.setup.set(picture);
    }

    /// Whether a person can read that question.
    #[cfg(feature = "bluetooth-setup")]
    pub(crate) fn setup_asks(&self) -> bool {
        self.setup.asks() && !self.board.is_visible()
    }

    /// Whether something is on the canvas that nothing else may keep or move.
    pub(crate) fn radio_prompt(&self) -> bool {
        #[cfg(feature = "bluetooth-setup")]
        if self.setup.visible() {
            return true;
        }
        self.prompt.visible()
    }

    /// A closing panel still belongs to the menu until its last step.
    pub(crate) fn menu_visible(&self) -> bool {
        self.menu.is_visible()
    }

    /// The entire moving Settings panel, only when it is alone over the
    /// input. A part leaving its old place can still need the canvas.
    pub(crate) fn menu_slide(&mut self) -> Option<(Arc<Overlay>, i32, i32)> {
        if self.hub.shown().is_some()
            || self.radio_prompt()
            || self.welcome.is_visible()
            || self.trouble.is_visible()
            || self.label.is_visible()
            || self.choice.is_visible()
            || self.terms.is_visible()
            || self.board.is_visible()
            || self.pin.is_visible()
            || self.notice.is_visible()
            || self.volume.is_visible()
        {
            return None;
        }
        self.menu.slide(sheet::PANEL)
    }

    /// The side from which the last picture has to push the one before off the screen, see
    /// `Layer::turn`. Other pictures take the place of the one before at once.
    pub fn turn(&self) -> Option<Side> {
        self.turn.map(|(side, _)| side)
    }

    /// How many rows of the screen move for that. All of them, unless only the choice of the
    /// input comes or goes.
    pub fn rows(&self) -> usize {
        self.turn.map_or(HEIGHT, |(_, rows)| rows)
    }

    /// The choice of the input is low on the screen. If there is nothing else, it comes from
    /// below the screen and goes back there. Something else would move with it, so then it
    /// moves by itself.
    fn next_choice(&self, scene: &Scene, now: Instant) -> Option<(Side, usize)> {
        let (side, area) = match (self.choice.shown(), &scene.choice) {
            (None, Some(choice)) => (Side::Below, choice::Dock::new(choice, now).area()),
            (Some(dock), None) => (Side::Above, dock.area()),
            _ => return None,
        };
        let others = Scene {
            choice: None,
            ..scene.clone()
        };
        let mut places = self.places().into_iter();
        let is_alone = others == Scene::default()
            && places.all(|place| place.is_empty() || place == self.choice.place());
        is_alone.then_some((side, HEIGHT - area.y as usize))
    }

    /// The side from which the menu and the keyboard of the next picture push the last one off
    /// the screen. They are floors below the picture of the input, as the pages of the Hub are:
    /// first those of the menu, see `Page::floor`, and the keyboard is the lowest. `None` is for
    /// the same floor. A page of the Hub has to stay where it is, so over one they move by
    /// themselves.
    fn next_floor(&self, scene: &Scene, keyboard: Option<&Keyboard>) -> Option<Side> {
        if scene.hub.is_some() || self.hub.shown().is_some() {
            return None;
        }
        let types = self.board.is_visible() || keyboard.is_some();
        if cfg!(feature = "menu-gpu") && !types {
            // The renderer moves the panel, see `menu_slide`.
            return None;
        }
        const LOWEST: usize = usize::MAX;
        let (menu, page) = (self.menu.shown(), scene.page.as_ref());
        let from = match menu {
            _ if self.board.is_visible() => LOWEST,
            menu => menu.map_or(0, menu::Menu::floor),
        };
        let to = match page {
            _ if keyboard.is_some() => LOWEST,
            page => page.map_or(0, Page::floor),
        };
        match to.cmp(&from) {
            Ordering::Less => Some(Side::Above),
            Ordering::Greater => Some(Side::Below),
            // A key can lead to another page without the one between them.
            Ordering::Equal if from == LOWEST => None,
            Ordering::Equal => {
                let is_other = |(menu, page): (&menu::Menu, &Page)| !menu.shows(page);
                menu.zip(page).is_some_and(is_other).then_some(Side::Below)
            }
        }
    }

    /// While the GPU presents Player, even the fallback canvas must
    /// cover the raw decoder picture beneath it (for example in Settings).
    pub(crate) fn local(&mut self, active: bool) {
        self.repaint_local |= self.local != active;
        self.local = active;
    }

    pub(crate) fn sees_local(&self) -> bool {
        self.local
            && self.hub_uncovered()
            && !self.welcome.is_visible()
            && !self.trouble.is_visible()
            && !self.label.is_visible()
            && self
                .hub
                .shown()
                .and_then(|h| h.player.as_ref())
                .is_some_and(|p| p.visible)
    }

    pub(crate) fn has_video(&self) -> bool {
        matches!(self.hub.shown().and_then(|h| h.web.as_ref()),
            Some(WebView::Ready(f)) if f.video().is_some())
    }

    /// A GPU picture fills the menu layer. Video can carry the TV's
    /// volume and notice artwork. Menus, PINs and text entry stay on
    /// the TV's own canvas and always preempt it. So does a page over a
    /// film of the TV's decoder, because a GPU picture has no holes.
    pub(crate) fn graphics(&self) -> Option<&lumo_line::web::Frame> {
        if self.hub_uncovered()
            && !self.welcome.is_visible()
            && !self.trouble.is_visible()
            && !self.label.is_visible()
            && let hub = self.hub.shown()?
            && let Some(WebView::Ready(frame)) = &hub.web
            && !hub.film
            && (frame.video().is_some() || !self.notice.is_visible() && !self.volume.is_visible())
        {
            Some(frame)
        } else {
            None
        }
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// The new scene can already be clear while an old panel is fading
    /// out above the Hub. Do not acknowledge a selection through it.
    pub fn hub_uncovered(&self) -> bool {
        !self.board.is_visible() && self.hub_clear_of_panels()
    }

    /// The address can be read when the keyboard has finished sliding
    /// into place. The page underneath it is still covered.
    pub(crate) fn hub_keyboard_shown(&self) -> bool {
        self.board
            .shown()
            .is_some_and(|b| b.area() == self.board.place())
            && self.hub_clear_of_panels()
    }

    fn hub_clear_of_panels(&self) -> bool {
        self.hub.shown().is_some_and(|hub| !hub.covered)
            && !self.choice.is_visible()
            && !self.menu.is_visible()
            && !self.terms.is_visible()
            && !self.pin.is_visible()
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
        let floor = self.next_floor(scene, keyboard);
        let floor = floor.map(|side| (side, HEIGHT));
        let turn = floor.or_else(|| self.next_choice(scene, now));
        let mut change = Change {
            screen: canvas,
            places: self.places().into(),
            areas: Vec::new(),
            turns: turn.is_some(),
            spare: std::mem::take(&mut self.spare),
        };
        // What the menu and the keyboard leave room for, and what they do not.
        let alone = Scene::default();
        let page = scene.page.as_ref().filter(|_| keyboard.is_none());
        let is_free = page.is_none() && keyboard.is_none();
        let open = if is_free { scene } else { &alone };
        let stays = !is_free || open.choice.is_some();
        if std::mem::take(&mut self.repaint_local) {
            change.areas.push(Area::SCREEN);
        }
        let changed = self.local
            && self.hub.shown().and_then(|h| h.player.as_ref())
                != scene.hub.as_deref().and_then(|h| h.player.as_ref());
        let hub = self
            .hub
            .follow(scene.hub.as_deref(), stays, now, &mut change);
        let hub_turn = self.hub.turn().map(|side| (side, HEIGHT));
        // Never animate a previous picture containing pairing digits.
        self.turn = hub_turn.or(turn).filter(|_| !self.radio_prompt());
        // The middle has room for one of the two. The other one has to be gone first.
        let welcome = open.welcome.then_some(&());
        let welcome = welcome.filter(|_| !self.trouble.is_visible());
        let welcome = self.welcome.follow(welcome, now, &mut change);
        let trouble = open.trouble.as_ref().filter(|_| !open.welcome);
        let trouble = trouble.filter(|_| !self.welcome.is_visible());
        let trouble = self.trouble.follow(trouble, now, &mut change);
        if turn.is_some() {
            // The page before goes with the last picture.
            self.menu.follow(None, now, &mut change);
        }
        let waits = open.welcome && !self.welcome.is_visible();
        let note = scene.notice.clone().map(|sentence| words::Note {
            sentence,
            is_below: scene.pin.is_some(),
        });
        // The ordinary menu exchange waits for the panel. While a
        // GPU frame is pending a report can wake us earlier.
        // Redraw TV controls at most once per refresh, even while
        // accepting intervening keys and frame completions.
        let local = self
            .hub
            .shown()
            .filter(|_| self.local)
            .and_then(|h| h.player.as_ref());
        self.controls.plain(
            local,
            changed,
            self.cursor.position.map(pointer::Cursor::bounds),
            |c| self.cursor.draw(c),
        );
        let movie = self.has_video() || local.is_some_and(|p| p.visible);
        let controls_at = if movie {
            self.controls_at
                .filter(|at| now < *at + PICTURE)
                .unwrap_or(now)
        } else {
            now
        };
        self.controls_at = movie.then_some(controls_at);
        let next = [
            hub,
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
            {
                let before = change.areas.len();
                let next = self.notice.follow(note.as_ref(), controls_at, &mut change);
                self.controls.0[0] = control(
                    &self.notice,
                    movie,
                    change.areas.len() != before,
                    self.controls.0[0].take(),
                );
                next
            },
            {
                let before = change.areas.len();
                let next = self
                    .volume
                    .follow(scene.volume.as_ref(), controls_at, &mut change);
                self.controls.0[1] = control(
                    &self.volume,
                    movie,
                    change.areas.len() != before,
                    self.controls.0[1].take(),
                );
                next
            },
        ];
        // The panel does not take a picture that is the same as before, so there is nothing
        // to wait for.
        let Change {
            mut areas, spare, ..
        } = change;
        self.spare = spare;
        self.cursor.update(&mut areas);
        self.prompt.update(&mut areas);
        #[cfg(feature = "bluetooth-setup")]
        self.setup.update(&mut areas);
        areas.retain(|area| !canvas.visible(*area).is_empty());
        let earliest = if movie {
            controls_at + PICTURE
        } else if areas.is_empty() {
            now + PICTURE
        } else {
            now
        };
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
                    // The Hub leaves nothing of the last picture.
                    if self.hub.shown().is_none() {
                        canvas.clear(area);
                    }
                    self.draw_elements(canvas);
                });
            }
        }
        let next = next.into_iter().flatten().min();
        next.map(|next| next.max(earliest))
    }

    /// Where all elements are now.
    fn places(&self) -> [Area; 11] {
        [
            if self.hub.shown().is_some() {
                Area::SCREEN
            } else {
                Area::default()
            },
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
        let below = |canvas: &mut Canvas| {
            self.hub.draw(canvas, self.menu.panel(), self.local);
            self.choice.draw(canvas);
            self.menu.draw(canvas);
            self.terms.draw(canvas);
        };
        // A keyboard can slide over a Hub page or a Web app. Keep
        // its usual translucent background over the TV picture alone.
        if self.hub.shown().is_some() && self.board.is_visible() {
            style::behind_panel(canvas, self.board.place(), board::RADIUS, below);
        } else {
            below(canvas);
        }
        self.board.draw(canvas);
        self.label.draw(canvas);
        self.prompt.draw(canvas);
        #[cfg(feature = "bluetooth-setup")]
        self.setup.draw(canvas);
        self.pin.draw(canvas);
        self.notice.draw(canvas);
        self.volume.draw(canvas);
        self.cursor.draw(canvas);
    }
}

fn control<T: part::Element>(
    part: &Part<T>,
    movie: bool,
    changed: bool,
    cached: Option<Arc<Overlay>>,
) -> Option<Arc<Overlay>> {
    let area = part.place().common(Area::SCREEN);
    if !movie || area.is_empty() {
        return None;
    }
    if !changed && cached.is_some() {
        return cached;
    }
    let mut picture = Canvas::sized(area);
    picture.moved(-area.x, -area.y, |c| part.draw(c));
    Some(Arc::new(Overlay {
        area: (
            area.x as usize,
            area.y as usize,
            area.width as usize,
            area.height as usize,
        ),
        pixels: picture.pixels(),
    }))
}

#[cfg(test)]
mod tests;
