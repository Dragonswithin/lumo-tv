// SPDX-License-Identifier: GPL-2.0-or-later
//! A full-screen input in the visual language of the TV. The first screen
//! keeps the current input in reach. Other pages share the Settings sheet.
//! It needs neither a browser nor a second layer.
//!
//! `Hub` is what should be on the screen, and `Stage` is what a person sees of it. The pages
//! are like floors below the picture of the input. Each page comes in from below, over the
//! one that has led to it, and with Back that one comes from above again. This is a movement
//! of the whole screen: `Stage` only says with `turn` that it is due, and `Layer` does it.
//! Inside of a page, `watch` and `list` move what changes. While the menu or the choice of
//! the input stays open over the Hub, the page below changes at once. One that closes
//! together with the Hub goes away on its page.
//!
//! An answer of the Hub mostly comes before the next picture of the panel. So the words that
//! something is opening only come when it takes longer, and until then the old page stays.
mod browse;
pub(crate) use browse::{Layout as PlayerLayout, MOST as GALLERY_SIZE};
mod list;
mod photo;
mod picture;
mod player;
mod poster;
mod soft;
mod song;
mod watch;

use super::menu;
use super::part::Change;
use super::style::{INK, MINT, SAFE, SOFT, WHITE};
use super::welcome;
use crate::area::Area;
use crate::canvas::Canvas;
use crate::color::straighten;
use crate::slide::Side;
use crate::text::{BODY, Font, NAME, SMALL, TITLE};
use list::List;
use lumo_line::hub::{NAME as PRODUCT, ROOT};
use lumo_line::page::{Page as Content, Row as Item, Value as Kind};
use lumo_line::player::art::Art;
use std::sync::Arc;
use std::time::{Duration, Instant};
use watch::{Cards, Watch};

/// How long an answer may take before a person has to know that something is going on.
const PATIENCE: Duration = Duration::from_millis(150);

#[derive(Clone, Debug, PartialEq)]
pub struct Hub {
    pub(crate) web: Option<WebView>,
    pub(crate) player: Option<crate::tv::PlayerPicture>,
    /// A photo that covers the list of Player.
    pub(crate) photo: Option<crate::tv::PlayerPhoto>,
    pub(crate) ticket: u64,
    /// Whether the menu or the choice of the input is over it.
    pub(crate) covered: bool,
    /// Whether the screen shows a film of the app below its page.
    pub(crate) film: bool,
    pub pending: bool,
    pub name: String,
    /// How many pages, with this one, are between the picture of the input and a person.
    pub depth: usize,
    pub page: Content,
    pub focus: Option<usize>,
    pub clock: String,
    /// The picture for the row with the focus, if the row names one and it is here. An empty one
    /// means that there is none.
    pub art: Option<Arc<Art>>,
    /// Only the visible thumbnails. Share the poster cache's pixels.
    pub(crate) covers: Vec<Arc<Art>>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum WebView {
    Opening,
    Ready(lumo_line::web::Frame),
}

const HEADER: Area = Area::new(SAFE.x, SAFE.y, SAFE.width, 108);

fn note(row: &Item) -> &str {
    if let Kind::Page { summary, .. } = &row.value {
        summary
    } else {
        ""
    }
}

fn right(canvas: &mut Canvas, font: &Font, x: i32, y: i32, color: u32, text: &str) {
    canvas.text(font, x - font.width(text), y, color, text);
}

/// Lumo's sign and the name of the Hub.
fn name(canvas: &mut Canvas, x: i32, mark: u32, color: u32) {
    welcome::mark(canvas, x, 135, 52, mark);
    canvas.text(&NAME, x + 82, 134, color, PRODUCT);
}

fn grid(canvas: &mut Canvas, color: u32, size: i32) {
    for x in [-2 * size - 3, 3] {
        for y in [-2 * size - 3, 3] {
            canvas.rim(Area::new(x, y, 2 * size, 2 * size), size / 2, 4, color);
        }
    }
}

impl Hub {
    fn item(&self) -> Option<&Item> {
        self.page.rows.get(self.focus?)
    }

    /// Whether both are states of one page. An app without a browser gives each state of its
    /// screen another name.
    fn is_same_page(&self, other: &Self) -> bool {
        let app = |hub: &Self| {
            let name = hub.name.strip_prefix("run.")?;
            name.split('.').next().map(str::to_owned)
        };
        self.web.is_some() == other.web.is_some()
            && self.player.is_some() == other.player.is_some()
            && self.photo.is_some() == other.photo.is_some()
            && self.depth == other.depth
            && PlayerLayout::of(self) == PlayerLayout::of(other)
            && (self.name == other.name || app(self).is_some_and(|id| app(other) == Some(id)))
    }

    /// The time at the right of the first line.
    fn draw_corner(&self, canvas: &mut Canvas) {
        if !self.clock.is_empty() {
            right(canvas, &BODY, SAFE.right(), 128, WHITE, &self.clock);
        }
    }

    /// Neither a page of the Hub nor the picture of an app is there yet.
    fn draw_opening(&self, canvas: &mut Canvas) {
        let (y, title, words) = if self.web.is_some() {
            let title = self.item().map(|row| row.title.as_str());
            let title = title.unwrap_or("Lumo Web Engine");
            (462, title, "Opening…   Back returns to Apps.")
        } else {
            (504, PRODUCT, "Opening…")
        };
        welcome::mark(canvas, SAFE.x, y, 68, MINT);
        canvas.text(&TITLE, SAFE.x + 110, y, WHITE, title);
        canvas.text(
            &BODY,
            SAFE.x,
            y + if y == 462 { 88 } else { 82 },
            SOFT,
            words,
        );
    }

    /// Whether an app's picture can be seen. A menu comes over a film, and not over a picture
    /// that would hide it.
    fn shows_app(&self) -> bool {
        self.film || !self.covered
    }

    /// The part of an app's picture that is not the same as before.
    fn app_changes(&self, before: &Self) -> Option<Area> {
        if let (Some(old), Some(new)) = (&before.player, &self.player) {
            return player::changes(old, new);
        }
        if let (Some(old), Some(new)) = (&before.photo, &self.photo) {
            return photo::changes(old, new);
        }
        let seen = [before, self].map(Self::shows_app);
        if seen == [false; 2] {
            // Only the landscape can be seen.
            return None;
        }
        match (&before.web, &self.web) {
            _ if seen != [true; 2] || self.film != before.film => Some(Area::SCREEN),
            (Some(WebView::Ready(old)), Some(WebView::Ready(new))) => {
                // Video is a separate surface over the retained page.
                // No CPU repaint is needed until the page itself changes.
                (old != new && !old.same_clip(new) && !old.same_page(new)).then(|| {
                    let (x, y, w, h) = new.damage_since(old);
                    Area::new(x as i32, y as i32, w as i32, h as i32)
                })
            }
            (old, new) => (old != new || self.item() != before.item()).then_some(Area::SCREEN),
        }
    }
}

/// What moves on a page.
#[derive(Default)]
enum Body {
    /// Nothing. The Hub is still opening, or an app has the screen.
    #[default]
    Still,
    Watch(Box<Watch>),
    List(Box<List>),
    Browse(browse::Browse),
}

/// The Hub on the screen, on its way to the one of the scene.
#[derive(Default)]
pub(super) struct Stage {
    hub: Option<Box<Hub>>,
    body: Body,
    turn: Option<Side>,
    /// Since when an answer is missing, and whether that is too long.
    asked: Option<Instant>,
    is_late: bool,
    cards: Cards,
    is_prepared: bool,
}

impl Stage {
    /// What the last picture shows.
    pub fn shown(&self) -> Option<&Hub> {
        self.hub.as_deref()
    }

    /// Whether the last picture is another page that comes in from this side.
    pub fn turn(&self) -> Option<Side> {
        self.turn
    }

    /// Draw what takes longest on a thread of its own, once, so that nobody has to wait for
    /// it on the first visit.
    pub fn prepare(&mut self) {
        if !std::mem::replace(&mut self.is_prepared, true) {
            let thread = std::thread::Builder::new().name("landscape".into());
            // Without a thread, the first visit does it.
            _ = thread.spawn(watch::prepare);
        }
    }

    /// Go on to this time. What looks different now is added to `change`. `stays` is whether
    /// something stays open over the screen without the Hub. Returns when the next picture is
    /// due.
    pub fn follow(
        &mut self,
        hub: Option<&Hub>,
        stays: bool,
        now: Instant,
        change: &mut Change,
    ) -> Option<Instant> {
        self.turn = None;
        self.asked = hub
            .filter(|hub| hub.pending)
            .map(|_| self.asked.unwrap_or(now));
        let late = self.asked.map(|asked| asked + PATIENCE);
        self.is_late = late.is_some_and(|late| now >= late);
        let late = late.filter(|_| !self.is_late);
        let waits = late.is_some() && hub.is_some_and(|hub| hub.name.is_empty());
        if self.hub.as_deref() != hub && !waits {
            self.go_to(hub, stays, change);
        }
        let next = self.hub.as_ref().and_then(|hub| match &mut self.body {
            Body::Still => None,
            Body::Browse(shelf) => {
                shelf.follow(self.is_late, &mut change.areas);
                None
            }
            Body::Watch(watch) => watch.follow(hub, self.is_late, now, &mut change.areas),
            Body::List(list) => list.follow(hub, self.is_late, now, &mut change.areas),
        });
        next.into_iter().chain(late).min()
    }

    fn go_to(&mut self, hub: Option<&Hub>, stays: bool, change: &mut Change) {
        let before = std::mem::replace(&mut self.hub, hub.cloned().map(Box::new));
        if let (Some(before), Some(hub)) = (&before, hub)
            && before.is_same_page(hub)
        {
            match &mut self.body {
                Body::Still => change.areas.extend(hub.app_changes(before)),
                Body::Browse(shelf) => shelf.turn_to(before, hub, &mut change.areas),
                Body::Watch(watch) => {
                    self.cards.prepare(hub);
                    watch.turn_to(before, hub, &mut change.areas);
                }
                Body::List(list) => list.turn_to(before, hub, self.is_late, &mut change.areas),
            }
            return;
        }
        let hubs = [before.as_deref(), hub];
        let [from, to] = hubs.map(|hub| hub.map_or(0, |hub| hub.depth));
        // The menu stays where it is, so the page below it does as well.
        let is_covered = hub.map_or(stays, |hub| hub.covered);
        if from != to && !is_covered {
            let side = if to > from { Side::Below } else { Side::Above };
            self.turn = Some(side);
            change.turns = true;
        }
        self.body = match hub {
            Some(hub) if hub.player.is_some() || hub.photo.is_some() => Body::Still,
            Some(hub) if hub.web.is_none() && hub.name == ROOT => {
                self.cards.prepare(hub);
                Body::Watch(Box::new(Watch::new(hub)))
            }
            Some(hub) if let Some(layout) = PlayerLayout::of(hub) => {
                Body::Browse(browse::Browse::new(layout, self.is_late))
            }
            Some(hub) if hub.web.is_none() && !hub.name.is_empty() => {
                Body::List(Box::new(List::new(hub, self.is_late)))
            }
            _ => Body::Still,
        };
        change.areas.push(Area::SCREEN);
    }

    /// `menu` is where the panel of the menu is, if there is one.
    pub fn draw(&self, canvas: &mut Canvas, menu: Area) {
        if let Some(hub) = &self.hub {
            menu::over(canvas, menu, |canvas| self.draw_page(hub, canvas));
        }
    }

    pub(super) fn targets(&self, out: &mut super::Targets) {
        let Some(hub) = self.shown() else { return };
        if hub.covered || hub.pending || hub.web.is_some() {
            return;
        }
        let add = |area, i| out.push((area, super::Target::Row(hub.ticket, i)));
        match &self.body {
            Body::Browse(_) => {
                if let Some(layout) = PlayerLayout::of(hub) {
                    layout.targets(hub.focus.unwrap_or_default(), add);
                }
            }
            Body::List(list) => list.targets(add),
            Body::Watch(_) => {
                let n = hub.page.rows.len();
                for i in 0..n {
                    out.push((watch::place(i, n), super::Target::Row(hub.ticket, i)));
                }
            }
            Body::Still if hub.player.is_some() || hub.photo.is_some() => {
                out.push((Area::SCREEN, super::Target::Media(hub.ticket)))
            }
            Body::Still => {}
        }
    }

    fn draw_page(&self, hub: &Hub, canvas: &mut Canvas) {
        if let Some(picture) = &hub.player {
            player::draw(canvas, picture);
            return;
        }
        if let Some(photo) = &hub.photo {
            photo::draw(canvas, photo);
            return;
        }
        if hub.shows_app()
            && let Some(WebView::Ready(frame)) = &hub.web
        {
            canvas.paint_rows(Area::SCREEN, |x, y, row| {
                let (x, y) = (x as usize, y as usize);
                match frame.open_row(x, y, row.len()).filter(|_| hub.film) {
                    Some(page) => straighten(row, page),
                    None => row.copy_from_slice(frame.row(x, y, row.len())),
                }
            });
            return;
        }
        canvas.rounded(Area::SCREEN, 0, INK);
        match &self.body {
            Body::Watch(watch) => watch.draw(hub, &self.cards, canvas),
            Body::List(list) => list.draw(hub, canvas),
            Body::Browse(shelf) => shelf.draw(hub, canvas),
            Body::Still if hub.covered => watch::landscape(canvas),
            Body::Still => hub.draw_opening(canvas),
        }
    }
}
