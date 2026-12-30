// SPDX-License-Identifier: GPL-2.0-or-later
//! The lists of a photo server, and which question each of them takes.
//!
//! The page of the server has the lists of `Top`. Every list of photos is one search with a filter, in as
//! many steps as it needs. The videos are among them, at their place in time.
//!
//! Neither has a name, so a row says when it was taken. The place and the description are beside it.
use super::answers::{Album, Asset, Bucket, Found, People, Person};
use super::names::{Name, Top, month};
use super::*;
use crate::library::{Home, Item, Kind, MOST_ITEMS};
use serde_json::{Value, json};
use std::cmp::Reverse;

/// So many photos come at once. The server gives no more.
const STEP: usize = 1000;
/// Of the last ones. A page has room for them without groups.
const RECENT: usize = 50;
/// Of those that match some words.
const FOUND: usize = 50;
const PEOPLE: usize = 500;
/// How far `Top::Day` goes back. Digital cameras are hardly older.
const YEARS: u16 = 30;
/// The first search after a while waits for a model that the server has to load. Then the albums and the
/// people have to do.
const SMART: Duration = Duration::from_secs(4);

fn item(kind: Kind, name: Name, title: &str) -> Option<Item> {
    Some(Item::new(name.write()?, kind, words::clean(title, 180)?))
}

fn album(data: &Album) -> Option<Item> {
    let cover = data.album_thumbnail_asset_id.as_ref();
    Some(Item {
        year: month(&data.start_date).map(|(year, _)| year.into()),
        art: cover.and_then(|id| Name::Small(id).write()),
        ..item(Kind::Folder, Name::Album(&data.id), &data.album_name)?
    })
}

fn person(data: &Person) -> Option<Item> {
    Some(Item {
        art: Name::Face(&data.id).write(),
        ..item(Kind::Folder, Name::Person(&data.id), &data.name)?
    })
}

/// A photo or a video.
pub(super) fn taken(data: &Asset) -> Option<Item> {
    let (kind, own) = match data.kind.as_str() {
        "IMAGE" => (Kind::Photo, Name::Photo(&data.id)),
        "VIDEO" => (Kind::Video, Name::Video(&data.id)),
        _ => return None,
    };
    let time = words::time(&data.local_date_time);
    let name = time.unwrap_or_else(|| data.original_file_name.clone());
    let exif = data.exif_info.as_ref();
    let text = |of: fn(&Exif) -> &Option<String>| words::clean(of(exif?).as_ref()?, 120);
    let place = [text(|exif| &exif.city), text(|exif| &exif.country)];
    let place = place.into_iter().flatten().collect::<Vec<_>>().join(", ");
    let note = words::list([text(|exif| &exif.description), Some(place)]);
    Some(Item {
        note: (!note.is_empty()).then_some(note),
        length: match kind {
            Kind::Video => Duration::from_millis(data.duration.unwrap_or(0).into()),
            // One that moves can have a length, too.
            _ => Duration::ZERO,
        },
        art: Name::Small(&data.id).write(),
        ..item(kind, own, &name)?
    })
}

/// What the page of the server has. Without a day, nothing was taken on it.
fn tops(today: Option<Day>) -> Vec<Item> {
    let tops = Top::ALL.into_iter();
    let tops = tops.filter(|(top, ..)| *top != Top::Day || today.is_some());
    let tops = tops.filter_map(|(top, _, name)| item(Kind::Folder, Name::Top(top), name));
    tops.collect()
}

/// What somebody has put away in the archive is only in its albums, as in the app of Immich. The server
/// also finds what is in the trash if nobody says otherwise.
fn filter(more: Value) -> Value {
    let mut filter = json!({
        "type":{"in":["IMAGE","VIDEO"]}, "visibility":{"eq":"timeline"}, "trashedAt":{"eq":null},
    });
    if let (Value::Object(filter), Value::Object(more)) = (&mut filter, more) {
        filter.extend(more);
    }
    filter
}

/// What was taken in a month by the clock where they were taken. The server knows only the time in UTC, so
/// it gets asked for a few days more.
fn around(year: u16, month: u8) -> Value {
    let (before, after) = (
        if month == 1 {
            (year - 1, 12)
        } else {
            (year, month - 1)
        },
        if month == 12 {
            (year + 1, 1)
        } else {
            (year, month + 1)
        },
    );
    let day =
        |(year, month): (u16, u8), day: u8| format!("{year:04}-{month:02}-{day:02}T00:00:00.000Z");
    json!({"takenAt":{"gte":day(before, 28),"lt":day(after, 3)}})
}

fn day(data: &Asset) -> Option<Day> {
    Day::read(data.local_date_time.get(..10)?)
}

/// This day in the years before. A clock can be up to 14 hours ahead of UTC and 12 hours behind, so
/// each time is the first or the last one at which it is that day somewhere.
fn before(today: Day) -> Value {
    let years = (1..=YEARS).filter_map(|ago| today.of_year(today.year().checked_sub(ago)?));
    let days = years.map(|day| {
        json!({"takenAt":{"gte":format!("{day}T00:00:00.000+14:00"),
            "lte":format!("{day}T23:59:59.999-12:00")}})
    });
    json!({"or":days.collect::<Vec<_>>()})
}

impl Active {
    /// Up to so many photos and videos, the last one first or the other way around.
    fn photos(
        &self,
        filter: Value,
        is_rising: bool,
        most: usize,
        until: Instant,
    ) -> Result<Vec<Asset>> {
        let direction = if is_rising { "asc" } else { "desc" };
        let mut wish = json!({
            "filter":filter, "orderBy":{"field":"localDateTime","direction":direction}, "withExif":true,
        });
        let mut photos = Vec::new();
        while photos.len() < most {
            wish["size"] = STEP.min(most - photos.len()).into();
            let Found { assets } = self.find("/search/metadata", &wish, until)?;
            let is_over = assets.items.is_empty();
            photos.extend(assets.items);
            match assets.next_cursor {
                Some(next) if !is_over => wish["cursor"] = next.into(),
                _ => break,
            }
        }
        Ok(photos)
    }

    fn albums(&self, until: Instant) -> Result<Vec<Item>> {
        let mut albums: Vec<Album> = self.ask("/albums", until)?;
        // The one with the last photo first.
        albums.sort_by(|a, b| b.end_date.cmp(&a.end_date));
        Ok(albums.iter().filter_map(album).take(MOST_ITEMS).collect())
    }

    fn people(&self, until: Instant) -> Result<Vec<Item>> {
        let path = format!("/people?withHidden=false&size={PEOPLE}");
        let People { people } = self.ask(&path, until)?;
        Ok(people.iter().filter_map(person).collect())
    }

    fn months(&self, until: Instant) -> Result<Vec<Item>> {
        let months: Vec<Bucket> = self.ask("/timeline/buckets?visibility=timeline", until)?;
        let entry = |bucket: &Bucket| {
            let (year, number) = month(&bucket.time_bucket)?;
            item(
                Kind::Folder,
                Name::Month(year, number),
                &words::month(year.into(), number)?,
            )
        };
        Ok(months.iter().filter_map(entry).take(MOST_ITEMS).collect())
    }

    /// The last year first, and each day from its morning on.
    fn on_this_day(&self, today: Day, until: Instant) -> Result<Vec<Item>> {
        let mut photos = self.photos(filter(before(today)), true, MOST_ITEMS, until)?;
        photos
            .retain(|photo| day(photo).is_some_and(|day| day.of_year(today.year()) == Some(today)));
        photos.sort_by_key(|photo| Reverse(day(photo).map(Day::year)));
        Ok(photos.iter().filter_map(taken).collect())
    }

    pub(super) fn list(&self, name: &str, today: Option<Day>, until: Instant) -> Result<Vec<Item>> {
        let mut is_rising = false;
        let mut most = MOST_ITEMS;
        let mut only = None;
        let mut videos = false;
        let mut short = false;
        let filter = match Name::read(name).ok_or(GONE)? {
            Name::Root => return Ok(tops(today)),
            Name::Top(Top::Day) => return self.on_this_day(today.ok_or(GONE)?, until),
            Name::Top(Top::Albums) => return self.albums(until),
            Name::Top(Top::People) => return self.people(until),
            Name::Top(Top::Months) => return self.months(until),
            Name::Top(Top::Recent) => {
                most = RECENT;
                filter(json!({}))
            }
            Name::Top(top @ (Top::Videos | Top::Short)) => {
                videos = true;
                short = top == Top::Short;
                filter(json!({"type":{"in":["VIDEO"]}}))
            }
            Name::Top(Top::Favorites) => filter(json!({"isFavorite":{"eq":true}})),
            Name::Album(id) => {
                let path = format!("/albums/{id}");
                let album: Album = self.ask(&path, until)?;
                is_rising = album.order == "asc";
                filter(json!({"albumIds":{"any":[id]},"visibility":{"in":["timeline","archive"]}}))
            }
            Name::Person(id) => filter(json!({"personIds":{"any":[id]}})),
            Name::Month(year, month) => {
                is_rising = true;
                only = Some((year, month));
                filter(around(year, month))
            }
            Name::Photo(_) | Name::Video(_) | Name::Small(_) | Name::Face(_) => return Err(GONE),
        };
        let photos = self.photos(filter, is_rising, most, until)?;
        let photos = photos.iter();
        let photos = photos.filter(|photo| only.is_none() || month(&photo.local_date_time) == only);
        let photos = photos.filter(|asset| !videos || asset.kind == "VIDEO");
        let photos = photos.filter(|asset| !short || matches!(asset.duration, Some(1..=60_000)));
        Ok(photos.filter_map(taken).collect())
    }

    /// Albums and people with these words in their name, and photos that show it. A server without its
    /// machine learning cannot tell what a photo shows.
    fn search(&self, words: &str, until: Instant) -> Result<Vec<Item>> {
        let small = words.to_lowercase();
        let is_it = |item: &Item| item.name.to_lowercase().contains(&small);
        let mut found = self.albums(until)?;
        found.extend(self.people(until)?);
        found.retain(is_it);
        let wish = json!({"query":words,"filter":filter(json!({})),"size":FOUND,"withExif":true});
        let until = until.min(Instant::now() + SMART);
        if let Ok(Found { assets }) = self.find("/search/smart", &wish, until) {
            found.extend(assets.items.iter().filter_map(taken));
        }
        Ok(found)
    }
}

impl Immich {
    /// Beside another library, one entry for all of this one. Alone, its lists.
    pub fn home(&mut self, is_alone: bool) -> Result<Home> {
        let today = self.today;
        self.with(|active, until| {
            // The page should say whether the server is there, and whether it still knows the TV.
            let _: serde::de::IgnoredAny = active.ask("/users/me", until)?;
            let folders = match is_alone {
                true => tops(today),
                false => item(Kind::Folder, Name::Root, NAME).into_iter().collect(),
            };
            Ok(Home {
                folders,
                ..Home::default()
            })
        })
    }

    pub fn list(&mut self, name: &str) -> Result<Vec<Item>> {
        let today = self.today;
        self.with(|active, until| active.list(name, today, until))
    }

    pub fn search(&mut self, words: &str) -> Result<Vec<Item>> {
        let words = words.trim();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        self.with(|active, until| active.search(words, until))
    }
}
