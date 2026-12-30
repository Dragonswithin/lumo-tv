// SPDX-License-Identifier: GPL-2.0-or-later
//! Navidrome sends the artist index in one answer, but sorts albums on the
//! server and accepts only an offset. Find the edges of the chosen letter
//! on demand. Keep just the probes and offsets until the next home request.
use super::answers::{Album, Artist};
use super::catalog::{STEP, album, artist};
use super::*;
use crate::library::{
    Item, Kind,
    music::{LONG, Letter},
};
use std::collections::BTreeMap;
use std::ops::Range;

#[derive(Default)]
struct Artists {
    // Some server indexes combine letters under one heading, such as X-Z.
    title: Option<String>,
    entries: Vec<Artist>,
}

impl Artists {
    fn page(&self, letter: Letter) -> Item {
        let mut row = letter.page("sm-artists");
        if let Some(title) = &self.title {
            row.name.clone_from(title);
        }
        row
    }
}

#[derive(Default)]
pub(super) struct Index {
    artists: Option<BTreeMap<Letter, Artists>>,
    albums: Option<bool>,
    songs: Option<bool>,
    samples: BTreeMap<usize, Option<Letter>>,
    cuts: BTreeMap<Option<Letter>, usize>,
}

// Prefer the server's sort key. The spelling of a displayed name need
// not match it. Adjacent lists share an offset even for unusual collations.
fn initial(name: &str) -> Letter {
    match name.trim_start().chars().next() {
        Some(c) if c.is_ascii_alphabetic() => Letter::One(c.to_ascii_lowercase()),
        Some(c) if c.is_alphabetic() => Letter::Other,
        _ => Letter::Signs,
    }
}

pub(super) fn ordered(entry: &Album) -> Letter {
    initial(
        entry
            .sort_name
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| entry.name.strip_prefix("The ").unwrap_or(&entry.name)),
    )
}

/// Keep the TV and the complete library on the same search tree. The
/// predicate can ask for the next missing probe instead of blocking here.
pub(super) fn block<E>(
    mut before: impl FnMut(usize) -> std::result::Result<bool, E>,
) -> std::result::Result<usize, E> {
    let (mut low, mut high) = (0, 1);
    while before(high)? {
        low = high;
        high *= 2;
    }
    while high > low + 1 {
        let mid = (low + high) / 2;
        if before(mid)? {
            low = mid;
        } else {
            high = mid;
        }
    }
    Ok(low)
}

enum Selection {
    Entries(Range<usize>),
    Folders(Vec<Item>),
}

/// One letter can itself have many thousands of entries. Limit the size
/// of a leaf without losing the tail or fetching the other pages.
fn part(group: Item, part: Option<usize>, size: usize) -> Result<Selection> {
    if size <= LONG {
        return part
            .is_none()
            .then_some(Selection::Entries(0..size))
            .ok_or(GONE);
    }
    if let Some(part) = part {
        let start = part.checked_mul(LONG).filter(|n| *n < size).ok_or(GONE)?;
        return Ok(Selection::Entries(start..(start + LONG).min(size)));
    }
    if size.div_ceil(LONG) > crate::library::MOST_ITEMS {
        return Err(BAD);
    }
    let pages = (0..size).step_by(LONG).enumerate().map(|(i, start)| {
        let id = format!("{}-part-{i}", group.id);
        let label = format!(
            "{} · {} – {}",
            group.name,
            start + 1,
            (start + LONG).min(size)
        );
        Item::new(id, Kind::Folder, label)
    });
    Ok(Selection::Folders(pages.collect()))
}

impl Active {
    pub(super) fn many_songs(&mut self, until: Instant) -> Result<bool> {
        if let Some(long) = self.index.songs {
            return Ok(long);
        }
        let fields = format!("query=&artistCount=0&albumCount=0&songCount=1&songOffset={LONG}");
        let long = !self.ask("search3", &fields, until)?.search.song.is_empty();
        self.index.songs = Some(long);
        Ok(long)
    }

    pub(super) fn artists(
        &mut self,
        letter: Option<Letter>,
        page: Option<usize>,
        until: Instant,
    ) -> Result<Vec<Item>> {
        if self.index.artists.is_none() {
            let index = self.ask("getArtists", "", until)?.artists.index;
            let count: usize = index.iter().map(|part| part.artist.len()).sum();
            if count <= LONG && letter.is_none() {
                return Ok(index
                    .iter()
                    .flat_map(|i| &i.artist)
                    .filter_map(artist)
                    .collect());
            }
            let mut groups = BTreeMap::<Letter, Artists>::new();
            for part in index {
                for entry in part.artist {
                    let name = if part.name.is_empty() {
                        &entry.name
                    } else {
                        &part.name
                    };
                    let group = groups.entry(initial(name)).or_default();
                    if group.entries.is_empty() && part.name.chars().count() > 1 {
                        group.title = words::clean(&part.name, 40);
                    }
                    group.entries.push(entry);
                }
            }
            self.index.artists = Some(groups);
        }
        let groups = self.index.artists.as_ref().ok_or(BAD)?;
        let Some(letter) = letter else {
            return Ok(groups
                .iter()
                .map(|(&letter, group)| group.page(letter))
                .collect());
        };
        let group = groups.get(&letter).ok_or(GONE)?;
        match part(group.page(letter), page, group.entries.len())? {
            Selection::Entries(range) => {
                Ok(group.entries[range].iter().filter_map(artist).collect())
            }
            Selection::Folders(pages) => Ok(pages),
        }
    }

    pub(super) fn album_page(
        &self,
        order: &str,
        at: usize,
        size: usize,
        until: Instant,
    ) -> Result<Vec<Album>> {
        let fields = format!("type={order}&size={size}&offset={at}");
        Ok(self.ask("getAlbumList2", &fields, until)?.album_list.album)
    }

    pub(super) fn many_albums(&mut self, until: Instant) -> Result<bool> {
        if let Some(long) = self.index.albums {
            return Ok(long);
        }
        // An older server ignoring size and offset cannot use this index.
        let long = self.album_page("alphabeticalByName", LONG, 1, until)?.len() == 1;
        self.index.albums = Some(long);
        Ok(long)
    }

    pub(super) fn album_letters() -> Vec<Item> {
        Letter::all()
            .map(|letter| letter.page("sm-albums"))
            .collect()
    }

    /// A missing entry is beyond all letters. None as a target means
    /// the very end, the right edge of Other.
    fn before(&mut self, block: usize, target: Option<Letter>, until: Instant) -> Result<bool> {
        let at = block
            .checked_mul(STEP)
            .filter(|at| *at <= i32::MAX as usize)
            .ok_or(BAD)?;
        let value = if let Some(&sample) = self.index.samples.get(&at) {
            sample
        } else {
            let sample = self
                .album_page("alphabeticalByName", at, 1, until)?
                .first()
                .map(ordered);
            self.index.samples.insert(at, sample);
            sample
        };
        Ok(value.is_some_and(|letter| target.is_none_or(|t| letter < t)))
    }

    /// Probe one row at a time until the edge lies in one response.
    /// The same search tree defines every cut. Even if names are out of
    /// order the cuts are monotone, so no album appears twice or vanishes.
    fn edge(&mut self, target: Option<Letter>, until: Instant) -> Result<usize> {
        if target == Some(Letter::Signs) {
            return Ok(0);
        }
        if let Some(&at) = self.index.cuts.get(&target) {
            return Ok(at);
        }
        let start = block(|at| self.before(at, target, until))? * STEP;
        let list = self.album_page("alphabeticalByName", start, STEP, until)?;
        let at = start + list.partition_point(|entry| target.is_none_or(|t| ordered(entry) < t));
        self.index.cuts.insert(target, at);
        Ok(at)
    }

    pub(super) fn albums(
        &mut self,
        letter: Letter,
        page: Option<usize>,
        until: Instant,
    ) -> Result<Vec<Item>> {
        let start = self.edge(Some(letter), until)?;
        let next = Letter::all().skip_while(|&l| l != letter).nth(1);
        let end = self.edge(next, until)?;
        let chosen = match part(
            letter.page("sm-albums"),
            page,
            end.checked_sub(start).ok_or(BAD)?,
        )? {
            Selection::Entries(range) => range,
            Selection::Folders(pages) => return Ok(pages),
        };
        let mut albums = Vec::new();
        for from in chosen.clone().step_by(STEP) {
            let size = STEP.min(chosen.end - from);
            let list = self.album_page("alphabeticalByName", start + from, size, until)?;
            if list.len() != size {
                self.index = Index::default();
                return Err(GONE);
            }
            albums.extend(list.iter().filter_map(album));
        }
        Ok(albums)
    }
}
