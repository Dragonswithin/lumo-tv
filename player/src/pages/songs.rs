// SPDX-License-Identifier: GPL-2.0-or-later
//! Songs on a page, and the list in which they play.
//!
//! A song has no page of its own. Whoever chooses one hears it and what comes after it in the same
//! list, so an album goes on as on the record. `Play` and `Shuffle` are at the top of a list. The
//! first one is where the focus is, so OK twice on an album plays all of it.
//!
//! The chapters of a book are the same kind of list. Their first row is `Resume` as for a film, and
//! nobody wants them in another order.
use super::*;
use crate::library::{Item, Kind, books};
use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;
use std::time::Duration;

/// How many songs or chapters the page over the music shows, and how many of them are before the one that
/// plays. `lumo_line::page` has room for 100 rows.
const ROWS: usize = 96;
const BEFORE: usize = 12;

/// The songs that play one after the other. Pages and playback share them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Queue {
    pub songs: Arc<[Item]>,
    /// The one that plays. Always one of them.
    pub at: usize,
    /// Where it begins.
    pub from: Duration,
}

impl Queue {
    /// All songs of a list from this one on.
    pub fn new(items: &[Item], first: Option<&str>) -> Option<Self> {
        let songs = items.iter().filter(|item| item.kind.is_heard());
        let mut queue = Self {
            songs: songs.cloned().collect(),
            at: 0,
            from: Duration::ZERO,
        };
        if let Some(id) = first {
            queue.at = queue.find(id)?;
        }
        (!queue.songs.is_empty()).then_some(queue)
    }

    /// A book from the place on where somebody has stopped.
    pub fn resume(items: &[Item]) -> Option<Self> {
        let item = &items[books::resume(items)?];
        let from = item.position;
        Self::new(items, Some(&item.id)).map(|queue| Self { from, ..queue })
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.songs.iter().position(|song| song.id == id)
    }

    /// Whether it is a book that somebody has begun.
    pub fn is_begun(&self) -> bool {
        self.songs[self.at].kind == Kind::Chapter && (self.at > 0 || !self.from.is_zero())
    }

    /// The same songs in another order.
    pub fn shuffled(mut self) -> Self {
        // The standard library has no random numbers, but the keys of its maps are.
        let random = RandomState::new();
        if let Some(songs) = Arc::get_mut(&mut self.songs) {
            for last in (1..songs.len()).rev() {
                let other = random.hash_one(last) % (last as u64 + 1);
                songs.swap(last, other as usize);
            }
        }
        self
    }

    /// What plays before and after this song, for a choice.
    pub fn page(&self, at: usize) -> Page {
        let last = self.songs.len().saturating_sub(ROWS);
        let first = at.saturating_sub(BEFORE).min(last);
        let songs = self.songs.iter().enumerate().skip(first).take(ROWS);
        let is_book = self.songs[at.min(self.songs.len() - 1)].kind == Kind::Chapter;
        Page {
            title: if is_book { "Chapters" } else { "Songs" }.into(),
            about: format!("{} of {}", at + 1, self.songs.len()),
            rows: songs
                .map(|(number, item)| row(&format!("song.{number}"), item, number == at))
                .collect(),
            ..Page::default()
        }
    }
}

fn row(id: &str, item: &Item, chosen: bool) -> Row {
    let length = || (!item.length.is_zero()).then(|| words::place(item.length));
    // Only a book has a place that somebody goes back to.
    let status = Some(item).filter(|item| item.kind == Kind::Chapter);
    let status = status.and_then(words::status);
    let note = status.or_else(length).unwrap_or_default();
    let about = words::list([
        item.artist.clone(),
        item.album.clone(),
        item.year.map(|year| year.to_string()),
    ]);
    Row::new(
        id,
        &words::cut(&item.name, 64),
        Value::Pick { chosen, note },
    )
    .with_help(&words::cut(&about, 240))
    .with_art(item.art.as_deref())
}

/// A song in a list.
pub(super) fn song(item: &Item) -> Row {
    row(&item.id, item, false)
}

/// What is above the chapters of a book.
fn book(items: &[Item]) -> Vec<Row> {
    let row = |id, title, help: String| {
        let row = Row::new(id, title, Value::Action).with_help(&help);
        row.with_art(items[0].art.as_deref())
    };
    let length: Duration = items.iter().map(|item| item.length).sum();
    let count = match items.len() {
        1 => None,
        count => Some(format!("{count} chapters")),
    };
    let author = items[0].artist.clone();
    let about = words::list([author, count, Some(words::long(length))]);
    let resume = books::resume(items).map(|at| {
        let rest: Duration = items[at..].iter().map(|item| item.length).sum();
        let left = words::long(rest.saturating_sub(items[at].position));
        let chapter = (items.len() > 1).then(|| words::cut(&items[at].name, 64));
        let place = Some(words::place(items[at].position));
        row(
            "resume",
            "Resume",
            words::list([chapter, place, Some(left + " left")]),
        )
    });
    let play = row("play", "Play from Beginning", words::cut(&about, 240));
    resume.into_iter().chain([play]).collect()
}

/// What is above a list, if it has songs or chapters.
pub(super) fn all(items: &[Item]) -> Vec<Row> {
    if items.first().is_some_and(|item| item.kind == Kind::Chapter) {
        return book(items);
    }
    let songs = || items.iter().filter(|item| item.kind == Kind::Song);
    let count = songs().count();
    let length: Duration = songs().map(|song| song.length).sum();
    let about = match count {
        0 | 1 => return Vec::new(),
        count if length.is_zero() => format!("{count} songs"),
        count => format!("{count} songs · {}", words::long(length)),
    };
    let row = |id, title, help: String| {
        let row = Row::new(id, title, Value::Action).with_help(&help);
        row.with_art(items[0].art.as_deref())
    };
    vec![
        row("play", "Play", about.clone()),
        row(
            "shuffle",
            "Shuffle",
            format!("{about}, in another order each time"),
        ),
    ]
}

/// What somebody has chosen in a list, if it can be heard. A chapter plays from its beginning.
pub(super) fn chosen(items: &[Item], row: &str) -> Option<Queue> {
    match row {
        "resume" => Queue::resume(items),
        "play" => Queue::new(items, None),
        "shuffle" => Queue::new(items, None).map(Queue::shuffled),
        id => Queue::new(items, Some(id)),
    }
}
