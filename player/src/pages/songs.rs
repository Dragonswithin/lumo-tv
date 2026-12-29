// SPDX-License-Identifier: GPL-2.0-or-later
//! Songs on a page, and the list in which they play.
//!
//! A song has no page of its own. Whoever chooses one hears it and what comes after it in the same
//! list, so an album goes on as on the record. `Play` and `Shuffle` are at the top of a list. The
//! first one is where the focus is, so OK twice on an album plays all of it.
use super::*;
use crate::library::{Item, Kind};
use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;
use std::time::Duration;

/// How many songs the page over the music shows, and how many of them are before the one that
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
        let songs = items.iter().filter(|item| item.kind == Kind::Song);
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

    pub fn find(&self, id: &str) -> Option<usize> {
        self.songs.iter().position(|song| song.id == id)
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
        Page {
            title: "Songs".into(),
            about: format!("{} of {}", at + 1, self.songs.len()),
            rows: songs
                .map(|(number, item)| row(&format!("song.{number}"), item, number == at))
                .collect(),
            ..Page::default()
        }
    }
}

fn row(id: &str, item: &Item, chosen: bool) -> Row {
    let note = if item.length.is_zero() {
        String::new()
    } else {
        words::place(item.length)
    };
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
}

/// A song in a list.
pub(super) fn song(item: &Item) -> Row {
    row(&item.id, item, false)
}

/// What is above a list, if it has songs.
pub(super) fn all(items: &[Item]) -> Vec<Row> {
    let songs = || items.iter().filter(|item| item.kind == Kind::Song);
    let count = songs().count();
    let length: Duration = songs().map(|song| song.length).sum();
    let about = match count {
        0 | 1 => return Vec::new(),
        count => format!("{count} songs · {}", words::long(length)),
    };
    let row = |id, title, help: String| Row::new(id, title, Value::Action).with_help(&help);
    vec![
        row("play", "Play", about.clone()),
        row(
            "shuffle",
            "Shuffle",
            format!("{about}, in another order each time"),
        ),
    ]
}

/// What somebody has chosen in a list, if it is music.
pub(super) fn chosen(items: &[Item], row: &str) -> Option<Queue> {
    match row {
        "play" => Queue::new(items, None),
        "shuffle" => Queue::new(items, None).map(Queue::shuffled),
        id => Queue::new(items, Some(id)),
    }
}
