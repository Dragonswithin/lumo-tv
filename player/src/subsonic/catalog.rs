// SPDX-License-Identifier: GPL-2.0-or-later
//! The lists of a music server, and which question each of them takes.
//!
//! The page of the server has the lists of `Top`. An artist has albums and one more list with every
//! song, as in `library::music`. The server has no question for that one, so it is put together from the
//! albums. Everything else is one question, except for what the server gives only in steps.
use super::answers::{Album, Artist, Found, Playlist, Song};
use super::names::{Name, ROOT, Top, cover, entry, works};
use super::*;
use crate::library::{
    Home, Item, Kind, MOST_ITEMS,
    music::{CHANCE, random_songs},
};

/// So many entries come at once. No server gives more albums.
pub(super) const STEP: usize = 500;
/// Of what is new or was heard last.
const SOME: usize = 100;
/// Of everything that matches some words, for each kind.
const FOUND: usize = 200;

fn item(kind: Kind, id: Option<String>, name: &str) -> Option<Item> {
    Some(Item::new(id?, kind, words::clean(name, 180)?))
}

fn text(text: &Option<String>) -> Option<String> {
    words::clean(text.as_ref()?, 120)
}

fn art(id: &Option<String>) -> Option<String> {
    cover(id.as_ref()?)
}

fn year(year: Option<i64>) -> Option<u32> {
    let year = u32::try_from(year?).ok()?;
    (1..=9999).contains(&year).then_some(year)
}

pub(super) fn artist(data: &Artist) -> Option<Item> {
    Some(Item {
        art: art(&data.cover_art),
        ..item(Kind::Artist, entry(Kind::Artist, &data.id), &data.name)?
    })
}

pub(super) fn album(data: &Album) -> Option<Item> {
    Some(Item {
        artist: text(&data.display_artist).or_else(|| text(&data.artist)),
        year: year(data.year),
        art: art(&data.cover_art),
        ..item(Kind::Album, entry(Kind::Album, &data.id), &data.name)?
    })
}

fn playlist(data: &Playlist) -> Option<Item> {
    Some(Item {
        art: art(&data.cover_art),
        ..item(Kind::Folder, entry(Kind::Folder, &data.id), &data.name)?
    })
}

fn song(data: &Song) -> Option<Item> {
    if data.is_video {
        return None;
    }
    Some(Item {
        artist: text(&data.display_artist).or_else(|| text(&data.artist)),
        album: text(&data.album),
        year: year(data.year),
        length: data.length(),
        art: art(&data.cover_art),
        ..item(Kind::Song, entry(Kind::Song, &data.id), &data.title)?
    })
}

fn all(found: &Found) -> Vec<Item> {
    let artists = found.artist.iter().filter_map(artist);
    let albums = found.album.iter().filter_map(album);
    let songs = found.song.iter().filter_map(song);
    artists.chain(albums).chain(songs).collect()
}

/// What the page of the server has.
impl Active {
    fn tops(&mut self, until: Instant) -> Vec<Item> {
        let long = self
            .many_songs(until.min(Instant::now() + Duration::from_secs(2)))
            .unwrap_or(false);
        Top::ALL
            .into_iter()
            .map(|(top, id, name)| {
                let mut row = Item::new(id.into(), Kind::Folder, name.into());
                if long && top == Top::Songs {
                    random_songs(&mut row, None);
                }
                row
            })
            .collect()
    }
}

/// A list in steps, up to the first one that is not full. `ask` gets where a step begins, and says how
/// many entries the server had and what became of them.
fn steps(mut ask: impl FnMut(usize) -> Result<(usize, Vec<Item>)>) -> Result<Vec<Item>> {
    let (mut items, mut from) = (Vec::new(), 0);
    while from < MOST_ITEMS {
        let (count, more) = ask(from)?;
        // A server that does not know where to begin would say the same forever.
        if !more.is_empty() && items.starts_with(&more) {
            break;
        }
        items.extend(more);
        from += count;
        if count < STEP {
            break;
        }
    }
    Ok(items)
}

impl Active {
    fn top(&mut self, top: Top, until: Instant) -> Result<Vec<Item>> {
        if top == Top::Albums && self.many_albums(until)? {
            return Ok(Self::album_letters());
        }
        let albums = |order: &str, size: usize, from: usize| {
            let list = self.album_page(order, from, size, until)?;
            Ok((list.len(), list.iter().filter_map(album).collect()))
        };
        Ok(match top {
            Top::Artists => self.artists(None, None, until)?,
            Top::Albums => steps(|from| albums("alphabeticalByName", STEP, from))?,
            Top::New => albums("newest", SOME, 0)?.1,
            Top::Recent => albums("recent", SOME, 0)?.1,
            Top::Favorites => all(&self.ask("getStarred2", "", until)?.starred),
            Top::Playlists => self.playlists(until)?,
            Top::Mix => all(&self
                .ask("getRandomSongs", &format!("size={STEP}"), until)?
                .random),
            Top::Songs if self.many_songs(until)? => all(&self
                .ask("getRandomSongs", &format!("size={CHANCE}"), until)?
                .random),
            Top::Songs => {
                let mut songs = steps(|from| {
                    let fields = format!(
                        "query=&artistCount=0&albumCount=0&songCount={STEP}&songOffset={from}"
                    );
                    let found = self.ask("search3", &fields, until)?.search;
                    Ok((found.song.len(), all(&found)))
                })?;
                // The server has no order for this.
                songs.sort_by_cached_key(|song| song.name.to_lowercase());
                songs
            }
        })
    }

    fn playlists(&self, until: Instant) -> Result<Vec<Item>> {
        let lists = self.ask("getPlaylists", "", until)?.playlists.playlist;
        Ok(lists.iter().filter_map(playlist).collect())
    }

    fn album(&self, id: &str, until: Instant) -> Result<Album> {
        let reply = self.ask("getAlbum", &format!("id={}", quote(id)), until)?;
        reply.album.ok_or(BAD)
    }

    /// The albums of an artist, the first one first.
    fn records(&self, id: &str, until: Instant) -> Result<Vec<Album>> {
        let reply = self.ask("getArtist", &format!("id={}", quote(id)), until)?;
        let mut albums = reply.artist.ok_or(BAD)?.album;
        albums.sort_by_cached_key(|album| (album.year, album.name.to_lowercase()));
        Ok(albums)
    }

    pub(super) fn list(&mut self, name: &str, until: Instant) -> Result<Vec<Item>> {
        Ok(match Name::read(name).ok_or(GONE)? {
            Name::Root => self.tops(until),
            Name::Group(Top::Artists, letter, part) => self.artists(Some(letter), part, until)?,
            Name::Group(Top::Albums, letter, part) => self.albums(letter, part, until)?,
            Name::Group(..) => return Err(GONE),
            Name::Top(top) => self.top(top, until)?,
            Name::Artist(id) => {
                let albums = self.records(&id, until)?;
                let mut items: Vec<_> = albums.iter().filter_map(album).collect();
                items.extend(item(Kind::Folder, works(&id), "Songs"));
                items
            }
            Name::Works(id) => {
                let mut items = Vec::new();
                for record in self.records(&id, until)? {
                    let is_own = record.artist_id.as_ref() == Some(&id);
                    let songs = self.album(&record.id, until)?.song;
                    let songs = songs.iter().filter(|song| is_own || song.is_by(&id));
                    items.extend(songs.filter_map(song));
                }
                items
            }
            Name::Album(id) => {
                let songs = self.album(&id, until)?.song;
                songs.iter().filter_map(song).collect()
            }
            Name::Playlist(id) => {
                let fields = format!("id={}", quote(&id));
                let list = self.ask("getPlaylist", &fields, until)?.playlist;
                let songs = list.ok_or(BAD)?.entry;
                songs.iter().filter_map(song).collect()
            }
            Name::Song(_) | Name::Cover(_) => return Err(GONE),
        })
    }

    fn search(&self, words: &str, until: Instant) -> Result<Vec<Item>> {
        let fields = format!(
            "query={}&artistCount={FOUND}&albumCount={FOUND}&songCount={FOUND}",
            quote(words)
        );
        let mut found = all(&self.ask("search3", &fields, until)?.search);
        // The server looks for everything else.
        let is_it = |list: &Item| list.name.to_lowercase().contains(&words.to_lowercase());
        found.extend(self.playlists(until)?.into_iter().filter(is_it));
        Ok(found)
    }
}

impl Subsonic {
    /// Beside another library, one entry for all of this one. Alone, its lists.
    pub fn home(&mut self, is_alone: bool) -> Result<Home> {
        self.with(|active, until| {
            // The page should say whether the server is there.
            active.ask("ping", "", until)?;
            active.index = Default::default();
            let folders = match is_alone {
                true => active.tops(until),
                false => {
                    let name = active.server.as_str();
                    Vec::from_iter(item(Kind::Folder, Some(ROOT.into()), name))
                }
            };
            Ok(Home {
                folders,
                ..Home::default()
            })
        })
    }

    pub fn list(&mut self, name: &str) -> Result<Vec<Item>> {
        self.with(|active, until| active.list(name, until))
    }

    /// Whatever has these words in its name, one kind after the other.
    pub fn search(&mut self, words: &str) -> Result<Vec<Item>> {
        let words = words.trim();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        self.with(|active, until| active.search(words, until))
    }
}
