// SPDX-License-Identifier: GPL-2.0-or-later
//! Lumo Hub and Player. One description of the visible rows for drawing,
//! requesting pictures and moving the focus with the remote.
mod draw;
mod illustration;
#[cfg(test)]
mod tests;
mod thumbnail;

use super::{Area, Content, Hub, Item, picture::Picture};
use crate::keys::Key;
use crate::tv::services;
use lumo_line::player::{
    ROOT,
    browse::{Section, Source},
};
use std::ops::Range;

/// Six square covers across and two down is the largest gallery.
/// The poster cache must hold that many without cycling forever.
pub(crate) const MOST: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Sources,
    Insert,
    Home(Source),
    Shelf(Section),
    Record(Section),
    Title,
    /// All streaming apps, as tiles with their names.
    Services,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    page: Page,
    hub: bool,
    /// The last cells of a home page are buttons outside the grid.
    cells: usize,
    tools: usize,
    /// Jellyfin shortcuts fill one row above the user's libraries.
    featured: usize,
    across: usize,
    down: usize,
}

impl Layout {
    pub(crate) fn read(name: &str, content: &Content) -> Option<Self> {
        let rows = &content.rows;
        let count = rows.len();
        let section = Section::read(&content.summary);
        let (page, across, down, tools) = if name == ROOT && section == Some(Section::Sources) {
            let tools = usize::from(rows.last()?.id == "settings");
            let n = count.checked_sub(tools)?;
            if n > Source::ALL.len() || rows[..n].iter().any(|row| Source::read(&row.id).is_none())
            {
                return None;
            }
            (Page::Sources, n, 1, tools)
        } else if name == Source::Usb.page() {
            if count == 2 && rows[0].id == "retry" && rows[1].id == "back" {
                (Page::Insert, 2, 1, 0)
            } else if rows.last()?.id == "retry" {
                (Page::Home(Source::Usb), 4, 2, 1)
            } else {
                return None;
            }
        } else if let Some(source) = Source::read(name) {
            // A failed request needs the explanation and retry in the
            // regular list. A successful home ends in Search and Settings.
            let [.., search, settings] = &rows[..] else {
                return None;
            };
            if search.id != "search" || settings.id != "settings" {
                return None;
            }
            (Page::Home(source), 4, 2, 2)
        } else if name.starts_with("title.") {
            (Page::Title, 1, 6, 0)
        } else {
            let section = section?;
            if matches!(section, Section::Sources) || count == 1 && rows[0].id == "back" {
                return None;
            }
            match section {
                Section::Chapters | Section::Tracks => (Page::Record(section), 1, 8, 0),
                Section::Movies | Section::Shows | Section::Seasons | Section::Books => {
                    (Page::Shelf(section), 5, 1, 0)
                }
                Section::Albums | Section::Artists | Section::People | Section::Music => {
                    (Page::Shelf(section), 6, 2, 0)
                }
                _ => (Page::Shelf(section), 4, 2, 0),
            }
        };
        // A library of films or shows has its order above the posters.
        let tools = tools
            + usize::from(
                matches!(page, Page::Shelf(_)) && rows.last().is_some_and(|row| row.id == "sort"),
            );
        let cells = count.checked_sub(tools)?;
        let featured = if page == Page::Home(Source::Jellyfin) {
            rows[..cells]
                .iter()
                .take(across)
                .take_while(|r| matches!(r.id.as_str(), "begun" | "heard" | "next" | "added"))
                .count()
        } else {
            0
        };
        (cells > 0).then_some(Self {
            page,
            hub: false,
            cells,
            tools,
            across,
            down,
            featured,
        })
    }

    pub(super) fn of(hub: &Hub) -> Option<Self> {
        if hub.player.is_some() || hub.photo.is_some() || hub.web.is_some() {
            return None;
        }
        if let Some(name) = hub.name.strip_prefix("player.") {
            return Self::read(name, &hub.page);
        }
        if hub.name.is_empty() {
            return None;
        }
        let rows = &hub.page.rows;
        if matches!(hub.name.as_str(), services::ALL | services::CHOICE) {
            return Self::services(rows);
        }
        let cards = hub.name == lumo_line::hub::ROOT;
        let tools = usize::from(cards && rows.last().is_some_and(|row| row.id == "settings"));
        let cells = rows.len() - tools;
        Some(Self {
            page: if cards { Page::Sources } else { Page::Title },
            hub: true,
            cells,
            tools,
            featured: 0,
            across: if cards { cells.clamp(1, 4) } else { 1 },
            down: if cards { 1 } else { 6 },
        })
    }

    /// The tiles of the streaming apps, and above them the button for the choice, if there is one.
    pub(crate) fn services(rows: &[Item]) -> Option<Self> {
        let tools = usize::from(rows.last()?.id == services::CHOOSE);
        let cells = rows.len() - tools;
        (cells > 0).then_some(Self {
            page: Page::Services,
            hub: true,
            cells,
            tools,
            featured: 0,
            across: 4,
            down: 5,
        })
    }

    fn window(self, focus: usize) -> Range<usize> {
        let size = self.across * self.down;
        let focus = if focus < self.cells { focus } else { 0 };
        if self.page == Page::Services {
            // The focus stays in the middle line, and the tiles move past it by one line at a time.
            let lines = self.cells.div_ceil(self.across);
            let line = (focus / self.across).saturating_sub(self.down / 2);
            let first = line.min(lines.saturating_sub(self.down)) * self.across;
            return first..(first + size).min(self.cells);
        }
        if self.hub && self.page == Page::Sources {
            // With more than four cards, bring one neighbour into view at
            // a time. Keep a full row even at the last card.
            let first = (focus + 1).saturating_sub(size);
            return first..(first + size).min(self.cells);
        }
        if self.featured > 0 {
            let second = self.featured + self.across;
            if focus < second {
                return 0..second.min(self.cells);
            }
            let first = self.featured + ((focus - second) / self.across) * self.across;
            return first..(first + size).min(self.cells);
        }
        let last = self.cells.div_ceil(self.across).saturating_sub(self.down) * self.across;
        let first = (focus / size * size).min(last);
        first..(first + size).min(self.cells)
    }

    /// Title and track lists have one large picture. Only a gallery
    /// needs artwork for every visible item.
    pub(crate) fn gallery(self, focus: usize) -> Option<Range<usize>> {
        match self.page {
            Page::Home(_) | Page::Shelf(_) => Some(self.window(focus)),
            _ => None,
        }
    }

    /// The ordinary linear remote uses the page's original order.
    /// All four arrows here have the same geometry as the cards.
    pub(crate) fn moved(self, at: usize, key: Key) -> usize {
        let last = self.cells - 1;
        let final_button = last + self.tools;
        if at >= self.cells {
            return match key {
                Key::Left => at.saturating_sub(1).max(self.cells),
                Key::Right => (at + 1).min(final_button),
                Key::Up if self.page == Page::Sources => 0,
                Key::Down if self.page != Page::Sources => (at - self.cells).min(last),
                _ => at,
            };
        }
        if matches!(self.page, Page::Record(_) | Page::Title) {
            return match key {
                Key::Left => at.saturating_sub(self.down),
                Key::Right => (at + self.down).min(last),
                Key::Up => at.saturating_sub(1),
                Key::Down => (at + 1).min(last),
                _ => at,
            };
        }
        match key {
            Key::Left => at.saturating_sub(1),
            Key::Right => (at + 1).min(last),
            Key::Up if at < self.featured => self.cells + at.min(self.tools - 1),
            Key::Up if self.featured > 0 && at < self.featured + self.across => {
                (at - self.featured).min(self.featured - 1)
            }
            Key::Down if at < self.featured && self.cells > self.featured => {
                (self.featured + at).min(last)
            }
            Key::Up if at >= self.across => at - self.across,
            Key::Up
                if matches!(self.page, Page::Home(_) | Page::Shelf(_) | Page::Services)
                    && self.tools > 0 =>
            {
                self.cells + at.min(self.tools - 1)
            }
            Key::Down
                if at >= self.featured
                    && ((at - self.featured) / self.across + 1) * self.across + self.featured
                        < self.cells =>
            {
                (at + self.across).min(last)
            }
            // A held Down stops at the end of a long list.
            Key::Down
                if self.tools > 0 && !matches!(self.page, Page::Shelf(_) | Page::Services) =>
            {
                self.cells
            }
            _ => at,
        }
    }
}

/// There is no animation or timer for a still collection. Only the
/// selected tile, a newly arrived picture and their labels can change.
pub(super) struct Browse {
    layout: Layout,
    late: bool,
    // Down to Settings leaves the app row where it was.
    last_card: usize,
    // Lists in the Hub keep one illustration across menu repaints.
    panel: Option<Box<Picture>>,
}

impl Browse {
    pub(super) fn new(layout: Layout, hub: &Hub, late: bool) -> Self {
        Self {
            layout,
            late,
            last_card: 0,
            panel: (layout.hub && layout.page == Page::Title).then(|| draw::panel(hub)),
        }
    }

    fn visible(&self, at: usize) -> Range<usize> {
        let card = if self.layout.hub && at >= self.layout.cells {
            self.last_card
        } else {
            at
        };
        self.layout.window(card)
    }

    pub(super) fn follow(&mut self, late: bool, areas: &mut Vec<Area>) {
        if self.late != late {
            areas.push(draw::FOOT);
            self.late = late;
        }
    }

    pub(super) fn turn_to(&mut self, before: &Hub, hub: &Hub, areas: &mut Vec<Area>) {
        let layout = self.layout;
        let old = before.focus.unwrap_or(0);
        let new = hub.focus.unwrap_or(0);
        let previous = self.visible(old);
        if layout.hub && old < layout.cells {
            self.last_card = old;
        }
        let visible = self.visible(new);
        if layout.hub {
            let start = areas.len();
            self.hub_changes(before, hub, previous != visible, areas);
            if areas.len() == start
                && !hub.pending
                && (before.pending || before.ticket != hub.ticket)
            {
                // The same card or a score at its limit can have a new
                // ticket but identical pixels. The layer acknowledges
                // the reply only after a successful presentation.
                areas.push(Area {
                    height: 1,
                    ..draw::FOOT
                });
            }
            return;
        }
        if previous != visible || before.page != hub.page {
            areas.push(Area::SCREEN);
            return;
        }
        if before.clock != hub.clock {
            areas.push(draw::HEAD);
        }
        if before.focus != hub.focus {
            areas.push(draw::FOOT);
            for at in [old, new] {
                areas.push(layout.damage(at, visible.start));
            }
        }
        if layout.gallery(new).is_some() {
            for at in visible {
                let row = &hub.page.rows[at];
                if picture(before, row) != picture(hub, row) {
                    areas.push(layout.damage(at, layout.window(new).start));
                }
            }
        } else if before.art != hub.art
            || before.focus != hub.focus && matches!(layout.page, Page::Record(_) | Page::Title)
        {
            areas.push(draw::FEATURE);
        }
    }
}

fn picture<'a>(hub: &'a Hub, row: &Item) -> Option<&'a std::sync::Arc<super::Art>> {
    hub.covers
        .iter()
        .find(|art| row.art == art.name && !art.is_none())
}
