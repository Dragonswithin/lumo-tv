// SPDX-License-Identifier: GPL-2.0-or-later
//! One list kept through a visit to a title, with the names of those
//! before it. Bound the row count on the wire even for a full
//! 5,000-item library.
use super::*;
use crate::library::{Home, Item};
use std::time::Duration;

const ROWS: usize = 56; // eight groups of seven visible rows
const TRAIL: usize = 24; // as many pages as Base can go back

pub(super) struct Shelf {
    pub name: String,
    pub title: String,
    pub items: Vec<Item>,
}

fn item_row(item: &Item) -> Row {
    let page = if item.kind.plays() { "title" } else { "list" };
    let name = words::list([Some(words::number(item)), Some(item.name.clone())]);
    let status = words::left(item).or_else(|| item.is_seen.then(|| "Watched".to_owned()));
    let about = words::list([
        item.show.clone(),
        item.year.map(|year| year.to_string()),
        (!item.length.is_zero()).then(|| words::long(item.length)),
    ]);
    link(
        &item.id,
        &name,
        &format!("{page}.{}", item.id),
        status.as_deref().unwrap_or(&about),
    )
    .with_help(&words::cut(&about, 240))
}

pub(super) fn home(home: &Home, server: &str) -> Page {
    let mut page = Page {
        title: player::NAME.into(),
        about: words::cut(server, 64),
        ..Page::default()
    };
    for (key, label, list) in [
        ("begun", "Continue Watching", &home.begun),
        ("next", "Next Episodes", &home.next),
    ] {
        if let Some(first) = list.first() {
            page.rows
                .push(link(key, label, key, &first.name).with_help(&item_row(first).help));
        }
    }
    page.rows.extend(home.folders.iter().take(60).map(item_row));
    if page.rows.is_empty() {
        page.rows.push(
            Row::new("retry", "Try Again", Value::Action).with_help("There are no films here yet."),
        );
    }
    page.rows.push(ask("search", "Search", ""));
    page.rows.push(link("settings", "Settings", "settings", ""));
    page
}

impl Shelf {
    fn page(&self, group: Option<usize>) -> Result<Page> {
        let items = &self.items;
        let mut page = Page {
            title: words::cut(&self.title, 64),
            ..Page::default()
        };
        if items.is_empty() {
            page.rows
                .push(
                    Row::new("back", "Back", Value::Leave).with_help(if self.name == "found" {
                        "No matching titles."
                    } else {
                        "There are no films here yet."
                    }),
                );
        } else if let Some(group) = group {
            let chunk = items.chunks(ROWS).nth(group).ok_or(STALE)?;
            page.rows.extend(chunk.iter().map(item_row));
        } else if items.len() > ROWS {
            for (i, chunk) in items.chunks(ROWS).enumerate() {
                let from = i * ROWS + 1;
                let to = i * ROWS + chunk.len();
                let title = format!(
                    "{} – {}",
                    words::cut(&chunk[0].name, 27),
                    words::cut(&chunk[chunk.len() - 1].name, 27)
                );
                let name = format!("{}.{}", self.name, i);
                page.rows
                    .push(link(&name, &title, &name, &format!("{from}–{to}")));
            }
        } else {
            page.rows.extend(items.iter().map(item_row));
        }
        Ok(page)
    }
}

impl Visit {
    pub(super) fn clear_shelves(&mut self) {
        self.home = None;
        self.shelf = None;
        self.trail.clear();
        self.details = None;
        self.search.clear();
        self.languages = Default::default();
    }

    /// Use the display clock. Buffered video has not been watched.
    pub fn stopped(&mut self, id: &str, position: Duration, finished: bool) {
        self.home = None;
        let set = |item: &mut Item| {
            if item.id == id {
                // A film that did not start comes back with its old place.
                // Nothing was reported, so it stays as watched as it was.
                item.is_seen = finished || item.is_seen && position == item.position;
                item.position = if finished { Duration::ZERO } else { position };
            }
        };
        if let Some(chosen) = &mut self.details {
            set(&mut chosen.title.item);
        }
        if let Some(shelf) = &mut self.shelf {
            shelf.items.iter_mut().for_each(set);
        }
    }

    pub(super) fn shelf(&mut self, library: &mut dyn Library, name: &str) -> Result<Page> {
        let (name, group) = match name.rsplit_once('.') {
            Some((head, n))
                if head.starts_with("list.") || matches!(head, "found" | "begun" | "next") =>
            {
                (head, Some(n.parse().map_err(|_| STALE)?))
            }
            _ => (name, None),
        };
        if let Some(shelf) = &self.shelf
            && shelf.name == name
        {
            return shelf.page(group);
        }
        let (title, items) = match name {
            "begun" | "next" => {
                if self.home.is_none() {
                    self.home = Some(library.home()?);
                }
                let here = self.home.as_ref().ok_or(STALE)?;
                if name == "begun" {
                    ("Continue Watching".into(), here.begun.clone())
                } else {
                    ("Next Episodes".into(), here.next.clone())
                }
            }
            "found" if !self.search.is_empty() => {
                (self.search.clone(), library.search(&self.search)?)
            }
            _ => {
                let id = name.strip_prefix("list.").ok_or(STALE)?;
                let label = self
                    .home
                    .iter()
                    .flat_map(|h| &h.folders)
                    .chain(self.shelf.iter().flat_map(|s| &s.items))
                    .find(|item| item.id == id)
                    .map(|item| item.name.clone())
                    .or_else(|| {
                        let mut trail = self.trail.iter();
                        trail.find(|(list, _)| list == name).map(|(_, t)| t.clone())
                    })
                    .unwrap_or_else(|| "Library".into());
                (label, library.list(id)?)
            }
        };
        self.trail.retain(|(list, _)| list != name);
        if self.trail.len() == TRAIL {
            self.trail.remove(0);
        }
        self.trail.push((name.into(), title.clone()));
        let shelf = Shelf {
            name: name.into(),
            title,
            items,
        };
        let page = shelf.page(group)?;
        self.shelf = Some(shelf);
        Ok(page)
    }
}
