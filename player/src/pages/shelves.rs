// SPDX-License-Identifier: GPL-2.0-or-later
//! One list kept through a visit to a title, with the names of those
//! before it. Bound the row count on the wire even for a full
//! 5,000-item library.
use super::*;
use crate::library::{Home, Item, Kind, books};
use player::browse::Section;
use std::time::Duration;

pub(super) const ROWS: usize = 56; // eight groups of seven visible rows
const TRAIL: usize = 24; // as many pages as Base can go back
const BEGUN: usize = 12;

pub(super) struct Shelf {
    pub name: String,
    pub title: String,
    pub items: Vec<Item>,
}

/// The name of a list without the number of its group.
fn split(name: &str) -> (&str, Option<&str>) {
    match name.rsplit_once('.') {
        Some((head, group)) if is_one(head) => (head, Some(group)),
        _ => (name, None),
    }
}

/// Whether this is the name of a list with entries of the library.
pub(super) fn is_one(name: &str) -> bool {
    name.starts_with("list.")
        || name
            .split('.')
            .next()
            .is_some_and(|name| name == "found" || is_of_home(name))
}

/// Whether this list is a part of the first page, and as old as that.
pub(super) fn is_of_home(name: &str) -> bool {
    matches!(name, "begun" | "heard" | "next" | "added")
}

/// Whether films, shows and others are beside each other in this list.
fn is_mixed(name: &str) -> bool {
    matches!(name, "found" | "added")
}

/// Reserve both ends of the bar for titles without a saved place.
/// A server can know the position without knowing the total length.
fn progress(item: &Item) -> Option<u8> {
    if !matches!(
        item.kind,
        Kind::Film | Kind::Episode | Kind::Video | Kind::Book
    ) || item.position.is_zero()
        || item.position >= item.length
    {
        return None;
    }
    // Even the longest Duration in nanoseconds times 100 fits in u128.
    Some((100 * item.position.as_nanos() / item.length.as_nanos()).max(1) as u8)
}

/// In a list of everything, a word has to say what it is. A film has its length instead.
fn item_row(item: &Item, is_mixed: bool) -> Row {
    if item.kind.is_heard() {
        return songs::song(item);
    }
    let page = if item.kind.plays() { "title" } else { "list" };
    let name = words::numbered(item);
    let status = words::status(item);
    let kind = match item.kind {
        // It is among photos in every list.
        Kind::Video => Some("Video".into()),
        Kind::Folder if crate::usb::owns(&item.id) => Some("Folder".into()),
        _ if !is_mixed => None,
        Kind::Show => Some("Show".into()),
        // Somebody has put it together, as a collection or a playlist.
        Kind::Folder => Some("List".into()),
        Kind::Artist => Some("Artist".into()),
        Kind::Album => Some("Album".into()),
        Kind::Book => Some("Audiobook".into()),
        _ => None,
    };
    let about = words::list([
        kind,
        item.show.clone(),
        item.artist.clone(),
        item.year.map(|year| year.to_string()),
        words::length(item),
        item.note.clone(),
    ]);
    link(
        &item.id,
        &name,
        &format!("{page}.{}", item.id),
        status.as_deref().unwrap_or(&about),
    )
    .with_help(&words::cut(&about, 240))
    .with_art(item.art.as_deref())
    .with_progress(progress(item))
}

/// The base shows it on the whole screen, and Player hears nothing of that.
fn photo(item: &Item, is_mixed: bool, number: usize, count: usize) -> Row {
    let about = words::list([is_mixed.then(|| "Photo".into()), item.note.clone()]);
    let photo = page::Photo {
        name: item.id.clone(),
        number,
        count,
    };
    Row::new(&item.id, &words::cut(&item.name, 64), Value::Photo(photo))
        .with_help(&words::cut(&about, 240))
        .with_art(item.art.as_deref())
}

/// What somebody has begun to watch, or the books to listen to.
fn begun(home: &Home, books: bool) -> Vec<Item> {
    let items = home.begun.iter();
    let items = items.filter(|item| (item.kind == Kind::Book) == books);
    items.take(BEGUN).cloned().collect()
}

pub(super) fn home(home: &Home, server: &str) -> Page {
    let mut page = Page {
        title: player::NAME.into(),
        about: words::cut(server, 64),
        ..Page::default()
    };
    let [films, books] = [false, true].map(|books| begun(home, books));
    for (key, label, list) in [
        ("begun", "Continue Watching", &films),
        ("heard", "Continue Listening", &books),
        ("next", "Next Episodes", &home.next),
        ("added", "Recently Added", &home.added),
    ] {
        if let Some(first) = list.first() {
            let row = link(key, label, key, &first.name);
            let item = item_row(first, is_mixed(key));
            let row = if matches!(key, "begun" | "heard") {
                let about = words::list([words::left(first), Some(item.help)]);
                row.with_help(&words::cut(&about, 240))
                    .with_progress(item.progress)
            } else {
                row.with_help(&item.help)
            };
            page.rows.push(row.with_art(first.art.as_deref()));
        }
    }
    let folders = home.folders.iter().take(60);
    page.rows.extend(folders.map(|item| item_row(item, false)));
    if let Some((server, why)) = &home.silent {
        let title = format!("Connect to {} Again", words::cut(server, 40));
        page.rows
            .push(Row::new("retry", &title, Value::Action).with_help(why));
    }
    if page.rows.is_empty() {
        page.rows.push(
            Row::new("retry", "Try Again", Value::Action).with_help("There is nothing here yet."),
        );
    }
    page.rows.push(ask("search", "Search", ""));
    page.rows.push(link("settings", "Settings", "settings", ""));
    page
}

impl Shelf {
    /// Use the actual media kinds. Folder names can be in any language
    /// and a series, its seasons and its episodes need different art.
    fn section(&self) -> Section {
        let all = |is: fn(Kind) -> bool| self.items.iter().all(|item| is(item.kind));
        let Some(first) = self.items.first() else {
            return Section::Library;
        };
        if !self.items.iter().all(|item| item.kind == first.kind) {
            // A USB album can also have a subfolder for artwork or
            // another disc. The queue selects only this folder's songs.
            return if self.name.starts_with("list.sm-albums-in-")
                && all(|k| matches!(k, Kind::Album | Kind::Folder))
            {
                Section::Albums
            } else if self.name.starts_with("list.u-")
                && all(|k| matches!(k, Kind::Song | Kind::Folder))
            {
                Section::Tracks
            } else if all(|k| matches!(k, Kind::Video | Kind::Photo)) {
                Section::Photos
            } else if all(|k| matches!(k, Kind::Film | Kind::Show | Kind::Episode | Kind::Season)) {
                Section::Movies
            } else if all(Kind::is_music) {
                Section::Music
            } else {
                Section::Library
            };
        }
        match first.kind {
            Kind::Show => Section::Shows,
            Kind::Season => Section::Seasons,
            Kind::Episode => Section::Episodes,
            Kind::Film => Section::Movies,
            Kind::Artist => Section::Artists,
            Kind::Album => Section::Albums,
            Kind::Book => Section::Books,
            Kind::Chapter => Section::Chapters,
            Kind::Song => Section::Tracks,
            Kind::Photo => Section::Photos,
            Kind::Video => Section::Videos,
            Kind::Folder if self.name == "list.pm-people" => Section::People,
            Kind::Folder => Section::Collections,
        }
    }

    pub fn page(&self, group: Option<usize>) -> Result<Page> {
        let items = &self.items;
        let section = self.section();
        let mut page = Page {
            title: words::cut(&self.title, 64),
            summary: section.label().into(),
            ..Page::default()
        };
        // A search finds songs beside films, and nobody means all of them.
        let is_mixed =
            is_mixed(&self.name) || self.name.starts_with("list.u-") && section == Section::Library;
        let is_photo = |item: &&Item| item.kind == Kind::Photo;
        let count = items.iter().filter(is_photo).count();
        let rows = |from: usize, items: &[Item]| -> Vec<Row> {
            let mut number = self.items[..from].iter().filter(is_photo).count();
            let row = |item: &Item| match item.kind {
                Kind::Photo => {
                    number += 1;
                    photo(item, is_mixed, number, count)
                }
                _ => item_row(item, is_mixed),
            };
            items.iter().map(row).collect()
        };
        let above = if is_mixed {
            Vec::new()
        } else {
            songs::all(items)
        };
        if items.is_empty() {
            page.rows
                .push(
                    Row::new("back", "Back", Value::Leave).with_help(if self.name == "found" {
                        "No matching titles."
                    } else if self.name.starts_with("list.u-") {
                        "No matching media in this folder."
                    } else {
                        "There is nothing here yet."
                    }),
                );
        } else if let Some(group) = group {
            let chunk = items.chunks(ROWS).nth(group).ok_or(STALE)?;
            page.rows = rows(group * ROWS, chunk);
            if chunk.iter().any(|item| is_photo(&item)) {
                // A slide show goes on there, too.
                let part = |group: usize, id: &str, title: &str| {
                    let (from, to) = (group * ROWS + 1, items.len().min((group + 1) * ROWS));
                    let name = format!("{}.{group}", self.name);
                    (from <= to).then(|| link(id, title, &name, &format!("{from}–{to}")))
                };
                page.rows
                    .extend(part(group + 1, player::NEXT, "Next Photos"));
                let before = group.checked_sub(1);
                page.rows
                    .extend(before.and_then(|group| part(group, player::BEFORE, "Photos Before")));
            }
        } else if items.len() > ROWS {
            // The index shows one cover for each range. A very long
            // recording still keeps Play and Shuffle over its groups.
            if above.is_empty() {
                page.summary = Section::Collections.label().into();
            }
            page.rows.extend(above);
            for (i, chunk) in items.chunks(ROWS).enumerate() {
                let from = i * ROWS + 1;
                let to = i * ROWS + chunk.len();
                let title = format!(
                    "{} – {}",
                    words::cut(&chunk[0].name, 27),
                    words::cut(&chunk[chunk.len() - 1].name, 27)
                );
                let name = format!("{}.{}", self.name, i);
                page.rows.push(
                    link(&name, &title, &name, &format!("{from}–{to}"))
                        .with_art(chunk.iter().find_map(|item| item.art.as_deref())),
                );
            }
        } else {
            // A book without chapters is only what is above it.
            let is_whole = items.len() == 1 && items[0].kind == Kind::Chapter;
            page.rows.extend(above);
            if !is_whole {
                page.rows.extend(rows(0, items));
            }
        }
        Ok(page)
    }

    /// Whether this is its page or one of its groups.
    pub fn has(&self, name: &str) -> bool {
        split(name).0 == self.name
    }
}

impl Visit {
    pub(super) fn clear_shelves(&mut self) {
        self.cancel_phone();
        self.source = None;
        self.home = None;
        self.shelf = None;
        self.trail.clear();
        self.details = None;
        self.queue = None;
        self.search.clear();
        self.languages = Default::default();
    }

    /// Use the display clock. Buffered video has not been watched.
    pub fn stopped(&mut self, id: &str, position: Duration, finished: bool) {
        if self.source != Some(Source::Usb) {
            self.home = None;
        }
        self.song = None;
        let set = |item: &mut Item| {
            if item.id == id {
                // A film that did not start comes back with its old place.
                // Nothing was reported, so it stays as watched as it was.
                item.is_seen = finished || item.is_seen && position == item.position;
                item.position = if finished { Duration::ZERO } else { position };
            }
        };
        if let Some(chosen) = &mut self.details {
            chosen.items_mut().for_each(set);
        }
        if let Some(shelf) = &mut self.shelf {
            let is_it = |item: &Item| item.id == id && item.kind == Kind::Chapter;
            match shelf.items.iter().position(is_it) {
                Some(at) => books::stop(&mut shelf.items, at, position, finished),
                None => shelf.items.iter_mut().for_each(set),
            }
        }
    }

    /// The server knows it already. The list on the way here stays as it is, except for this one.
    pub(super) fn marked(&mut self, id: &str, is_seen: bool) {
        self.home = None;
        let details = self
            .details
            .iter_mut()
            .flat_map(|chosen| chosen.items_mut());
        let listed = self.shelf.iter_mut().flat_map(|shelf| &mut shelf.items);
        for item in details.chain(listed).filter(|item| item.id == id) {
            (item.is_seen, item.position) = (is_seen, Duration::ZERO);
        }
    }

    pub(super) fn shelf(&mut self, library: &mut dyn Library, name: &str) -> Result<Page> {
        let (name, group) = split(name);
        let group = group.map(|n| n.parse().map_err(|_| STALE)).transpose()?;
        if let Some(shelf) = &self.shelf
            && shelf.name == name
        {
            return shelf.page(group);
        }
        let (title, items) = match name {
            _ if is_of_home(name) => {
                if self.home.is_none() {
                    self.home = Some(match self.source {
                        Some(source) => library.source_home(source)?,
                        None => library.home()?,
                    });
                }
                let here = self.home.as_ref().ok_or(STALE)?;
                match name {
                    "begun" => ("Continue Watching".into(), begun(here, false)),
                    "heard" => ("Continue Listening".into(), begun(here, true)),
                    "added" => ("Recently Added".into(), here.added.clone()),
                    _ => ("Next Episodes".into(), here.next.clone()),
                }
            }
            "found" if !self.search.is_empty() => {
                let matches = match self.source {
                    Some(source) => library.source_search(source, &self.search)?,
                    None => library.search(&self.search)?,
                };
                (self.search.clone(), matches)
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
                (label, library.browse(id)?)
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
