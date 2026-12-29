// SPDX-License-Identifier: GPL-2.0-or-later
//! Library information, subject to the same video limits as Cast.
//! `music` knows where the lists with songs are, and `books` which files are an audiobook.
//! Keep only fields used by a page or the selected media source.
use super::*;
use crate::library::books::{is_one, merge};
use crate::library::music::Part;
use lumo_line::cast::video::{Code, DOLBY_VISION};
use std::collections::HashSet;

/// A folder can have this many other entries in a row before its next film. The server leaves out
/// the photos, but a folder for everything can have thousands of books. They would use up the time
/// of the whole call.
const OTHERS: usize = 1024;
/// Entries in one answer. Each takes about 450 bytes, far below the limit for an answer. The way to
/// the server and back counts more: in steps of 64, a server that needs a tenth of a second for an
/// answer took 8 s for `MOST_ITEMS`, which is all the time that a call has.
const STEP: usize = 256;
/// A film in more files than this has only the first of them on its page.
const PARTS: usize = 24;

pub(super) fn number(n: &Value) -> Option<u32> {
    u32::try_from(n.as_u64()?).ok()
}

/// All who play in a song, and whose album it is. Compilations have an artist for each song.
fn artist(data: &Value, kind: Kind) -> Option<String> {
    let of_album = || text(&data["AlbumArtist"], 120);
    let all = || {
        let names = data["Artists"].as_array()?.iter().take(8);
        let names: Vec<_> = names.filter_map(|name| text(name, 120)).collect();
        (!names.is_empty()).then(|| names.join(", "))
    };
    match kind {
        Kind::Album | Kind::Book => of_album().or_else(all),
        Kind::Song => all().or_else(of_album),
        _ => None,
    }
}

pub(super) fn item(data: &Value) -> Option<Item> {
    let kind = match data["Type"].as_str()? {
        // The same file is one or the other, by the kind of its library.
        "Movie" | "Video" | "MusicVideo" => Kind::Film,
        "Episode" => Kind::Episode,
        "Series" => Kind::Show,
        "Season" => Kind::Season,
        "MusicArtist" => Kind::Artist,
        "MusicAlbum" => Kind::Album,
        "Audio" => Kind::Song,
        // One file of it. `books` makes a whole one of these.
        "AudioBook" => Kind::Book,
        // A folder with a photo in it is an album, also when most of it is videos.
        "Folder" | "PhotoAlbum" | "UserView" | "CollectionFolder" | "BoxSet" | "Playlist" => {
            Kind::Folder
        }
        _ => return None,
    };
    let length = time(&data["RunTimeTicks"]);
    let user = &data["UserData"];
    let position = time(&user["PlaybackPositionTicks"]);
    let (season, episode) = match kind {
        Kind::Season => (number(&data["IndexNumber"]), None),
        Kind::Episode => (
            number(&data["ParentIndexNumber"]),
            number(&data["IndexNumber"]),
        ),
        _ => (None, None),
    };
    Some(Item {
        id: identifier(&data["Id"]).ok()?.to_ascii_lowercase(),
        kind,
        name: text(&data["Name"], 180)?,
        show: text(&data["SeriesName"], 120),
        season,
        episode,
        artist: artist(data, kind),
        album: text(&data["Album"], 120).filter(|_| matches!(kind, Kind::Song | Kind::Book)),
        year: number(&data["ProductionYear"]).filter(|n| *n <= 9999),
        length,
        position: if position < length || length.is_zero() {
            position
        } else {
            Duration::ZERO
        },
        is_seen: user["Played"].as_bool().unwrap_or_default(),
    })
}

fn picture(data: &Value) -> Option<Picture> {
    let width = number(&data["Width"])?;
    let height = number(&data["Height"])?;
    if width == 0 || height == 0 {
        return None;
    }
    let range = match data["VideoRangeType"].as_str() {
        Some("HDR10" | "HDR10Plus") => Range::Hdr10,
        Some("HLG") => Range::Hlg,
        Some(s) if s.starts_with("DOVI") => Range::DolbyVision,
        _ => Range::Sdr,
    };
    let rate = data["AverageFrameRate"]
        .as_f64()
        .filter(|r| *r > 0.)
        .or_else(|| data["RealFrameRate"].as_f64());
    let code = match (data["Codec"].as_str(), number(&data["BitDepth"])) {
        (Some("h264"), Some(8)) if range == Range::Sdr => Some(Code::H264),
        (Some("hevc"), Some(8 | 10)) => Some(Code::Hevc),
        _ => None,
    };
    let max = code.and_then(|c| {
        let rate = c.rate([width.try_into().ok()?, height.try_into().ok()?])?;
        Some(if range == Range::DolbyVision {
            rate.min(DOLBY_VISION)
        } else {
            rate
        })
    });
    // Jellyfin describes the coded dimensions separately from a
    // phone's display rotation. The hardware path draws those pixels
    // unchanged, even when a remux discards the display matrix.
    let rotation = &data["Rotation"];
    let is_original = (rotation.is_null()
        || rotation.as_i64().is_some_and(|degrees| degrees % 360 == 0))
        && data["IsInterlaced"] != true
        && data["IsAnamorphic"] != true
        && data["PixelFormat"].as_str().is_none_or(|p| {
            matches!(
                p,
                "yuv420p" | "yuvj420p" | "yuv420p10le" | "nv12" | "p010le"
            )
        })
        && max
            .zip(rate)
            .is_some_and(|(n, f)| f > 0. && f <= f64::from(n) + 0.001);
    Some(Picture {
        width,
        height,
        range,
        is_original,
    })
}

fn track(data: &Value) -> Option<Track> {
    let number = number(&data["Index"])?;
    let codec = data["Codec"].as_str()?;
    // Of a Blu-ray disc, a DVD and a broadcast.
    let is_picture = ["pgssub", "dvdsub", "dvbsub"]
        .iter()
        .any(|name| name.eq_ignore_ascii_case(codec));
    let medium = match data["Type"].as_str()? {
        "Subtitle" if is_picture => Medium::Subtitles,
        "Audio" => Medium::Sound,
        "Subtitle"
            if matches!(
                codec,
                "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "mov_text"
            ) && data["IsTextSubtitleStream"] != false =>
        {
            Medium::Subtitles
        }
        _ => return None,
    };
    let channels = super::catalog::number(&data["Channels"]).unwrap_or(0);
    let original = match medium {
        Medium::Sound => {
            data["IsExternal"] != true
                && matches!(codec, "aac" | "ac3" | "eac3")
                && (1..=6).contains(&channels)
        }
        Medium::Subtitles => matches!(codec, "srt" | "subrip"),
    };
    Some(Track {
        number,
        medium,
        language: text(&data["Language"], 12)
            .filter(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_alphabetic()))
            .map(|s| s.to_ascii_lowercase()),
        name: text(&data["Title"], 80),
        channels,
        is_original: original,
        is_usual: data["IsDefault"] == true,
        is_drawn: is_picture,
    })
}

fn details(data: &Value) -> Option<(Value, Title)> {
    let item = item(data)?;
    if !matches!(item.kind, Kind::Film | Kind::Episode) {
        return None;
    }
    let sources = data["MediaSources"].as_array()?;
    let best = sources
        .iter()
        .take(32)
        .filter_map(|source| {
            identifier(&source["Id"]).ok()?;
            let streams = source["MediaStreams"].as_array()?;
            if streams.len() > 128 {
                return None;
            }
            let video = streams.iter().find(|v| {
                v["Type"] == "Video" && v["IsExternal"] != true && v["IsImage"] != true
            })?;
            Some((source, streams, picture(video)?))
        })
        .max_by_key(|(_, _, p)| (p.is_original, p.width.saturating_mul(p.height)))?;
    let (source, streams, picture) = best;
    let mut seen = HashSet::new();
    let tracks = streams
        .iter()
        .filter_map(track)
        .filter(|t| seen.insert(t.number))
        .collect();
    Some((
        source.clone(),
        Title {
            item,
            picture,
            tracks,
            about: text(&data["Overview"], 1024).unwrap_or_default(),
            parts: Vec::new(),
            next: None,
        },
    ))
}

/// Where the server has the list of this entry.
fn place(data: &Value, kind: Kind, name: &str) -> Result<String> {
    Ok(match kind {
        Kind::Season => {
            let series = identifier(&data["SeriesId"])?;
            format!("/Shows/{series}/Episodes?SeasonId={name}&")
        }
        Kind::Show => format!("/Shows/{name}/Seasons?"),
        // Somebody has put these together. The server knows in which order, mostly by the year for a
        // collection, and keeps it only if nobody asks for another one.
        Kind::Folder if matches!(data["Type"].as_str(), Some("BoxSet" | "Playlist")) => {
            format!("/Items?ParentId={name}&")
        }
        // Thousands of photos would come before the first video.
        Kind::Folder => format!(
            "/Items?ParentId={name}&ExcludeItemTypes=Photo&SortBy=SortName&SortOrder=Ascending&"
        ),
        Kind::Artist | Kind::Album => music::place(kind, name, None)?,
        Kind::Film | Kind::Episode | Kind::Song | Kind::Book | Kind::Chapter => return Err(GONE),
    })
}

impl Active {
    fn entries(&self, api: &str, max: usize, until: Instant) -> Result<Vec<Item>> {
        self.read(api, max, until, item)
    }
    /// Everything in a list that `form` makes something of.
    pub(super) fn read<T>(
        &self,
        api: &str,
        max: usize,
        until: Instant,
        form: impl Fn(&Value) -> Option<T>,
    ) -> Result<Vec<T>> {
        let mut start = 0;
        let mut result = Vec::new();
        let mut seen = HashSet::new();
        let mut others = 0;
        while start < max {
            let count = (max - start).min(STEP);
            let path = format!(
                "{api}UserId={}&StartIndex={start}&Limit={count}&EnableImages=false&EnableUserData=true",
                self.user_id
            );
            let answer = self.client.json(&path, None, until).map_err(error)?;
            let list = answer["Items"].as_array().ok_or(BAD)?;
            if list.is_empty() {
                break;
            }
            if start != 0
                && answer["StartIndex"]
                    .as_u64()
                    .is_some_and(|n| n != start as u64)
            {
                return Err(BAD);
            }
            let (before, known) = (result.len(), seen.len());
            result.extend(
                list.iter()
                    .take(max - start)
                    .filter(|v| {
                        identifier(&v["Id"]).is_ok_and(|id| seen.insert(id.to_ascii_lowercase()))
                    })
                    .filter_map(&form),
            );
            start += list.len();
            others = if before == result.len() {
                others + list.len()
            } else {
                0
            };
            // A page without anything new would come again and again.
            if answer["TotalRecordCount"]
                .as_u64()
                .is_none_or(|n| n <= start as u64)
                || known == seen.len()
                || others >= OTHERS
            {
                break;
            }
        }
        Ok(result)
    }
    pub(super) fn home(&self, until: Instant) -> Result<Home> {
        let is_of_books = |view: &Value| view["CollectionType"] == "books";
        let folder = |view: &Value| Some((item(view)?, is_of_books(view)));
        let folders = self.read("/UserViews?", 60, until, folder)?;
        // Most libraries with books only have some to read.
        let is_empty = |(item, is_of_books): &(Item, bool)| {
            *is_of_books && self.has_sound(&item.id, until) == Ok(false)
        };
        let folders = folders.into_iter().filter(|folder| !is_empty(folder));
        let folders = folders.map(|(item, _)| item).collect();
        let begun = self.entries("/UserItems/Resume?MediaTypes=Video,Audio&", 24, until)?;
        let begun = merge(begun);
        let next = self.entries("/Shows/NextUp?", 12, until)?;
        Ok(Home {
            begun,
            next,
            folders,
        })
    }
    pub(super) fn search(&self, words: &str, until: Instant) -> Result<Vec<Item>> {
        let words = words.trim();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        if words.chars().count() > 128 {
            return Err("Use a shorter search.");
        }
        self.entries(
            &format!(
                "/Items?Recursive=true&IncludeItemTypes=Movie,Series,Video,MusicVideo,MusicArtist,MusicAlbum,Audio,AudioBook&SearchTerm={}&",
                quote(words)
            ),
            MOST_ITEMS,
            until,
        )
        .map(merge)
    }
    pub(super) fn get(&self, name: &str, until: Instant) -> Result<Value> {
        let name = id(name)?;
        let path = format!(
            "/Items/{name}?UserId={}&Fields=Overview,MediaSources,MediaStreams",
            self.user_id
        );
        let data = self.client.json(&path, None, until).map_err(error)?;
        if identifier(&data["Id"])? != name {
            return Err(BAD);
        }
        Ok(data)
    }
    pub(super) fn list(&self, name: &str, until: Instant) -> Result<Vec<Item>> {
        let (name, part) = Part::read(name);
        let data = self.get(name, until)?;
        let kind = item(&data).ok_or(GONE)?.kind;
        if kind == Kind::Book {
            return self.book(&data, until);
        }
        let is_music = data["CollectionType"] == "music";
        let place = match part {
            None if is_music => return Ok(Part::all(name)),
            None => place(&data, kind, name)?,
            Some(_) if kind == Kind::Folder && !is_music => return Err(GONE),
            Some(_) => music::place(kind, name, part)?,
        };
        let mut items = self.entries(&place, MOST_ITEMS, until)?;
        if kind == Kind::Artist && part.is_none() {
            items.push(Part::Songs.item(name));
        }
        if data["Type"] == "Folder" && is_one(&items) {
            let album = items[0].album.take();
            let book = album.clone().or_else(|| text(&data["Name"], 180));
            return self.folder_with_book(name, &book.ok_or(BAD)?, album.as_deref(), until);
        }
        Ok(merge(items))
    }
    /// The details with what comes after it: the other files of a film, because the server has only
    /// the first one in its lists, or the next episode. Without them, this one still plays.
    pub(super) fn title(&self, name: &str, until: Instant) -> Result<Title> {
        let data = self.get(name, until)?;
        let (_, mut title) = details(&data).ok_or(GONE)?;
        if number(&data["PartCount"]).is_some_and(|count| count > 1) {
            let path = format!("/Videos/{name}/AdditionalParts?");
            title.parts = self.entries(&path, PARTS, until).unwrap_or_default();
        }
        if title.item.kind == Kind::Episode
            && let Ok(series) = identifier(&data["SeriesId"])
        {
            // The one before, this one and the one after it, over all seasons.
            let path = format!("/Shows/{series}/Episodes?AdjacentTo={name}&");
            let near = self.entries(&path, 3, until).unwrap_or_default();
            let mut after = near.into_iter().skip_while(|item| item.id != title.item.id);
            title.next = after.nth(1);
        }
        Ok(title)
    }
    pub(super) fn details(&self, name: &str, until: Instant) -> Result<(Value, Title)> {
        let data = self.get(name, until)?;
        details(&data).ok_or(GONE)
    }
    pub(super) fn subtitles(&self, name: &str, number: u32, until: Instant) -> Result<String> {
        let (source, title) = self.details(name, until)?;
        let sid = identifier(&source["Id"])?;
        if !title
            .tracks
            .iter()
            .any(|t| t.medium == Medium::Subtitles && t.number == number && !t.is_drawn)
        {
            return Err("These subtitles are not available.");
        }
        self.client
            .text(
                &format!("/Videos/{name}/{sid}/Subtitles/{number}/Stream.srt"),
                until,
            )
            .map_err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picture_limits_follow_the_shared_modes() {
        let mut v = json!({"Codec":"hevc","Width":3840,"Height":2160,"AverageFrameRate":59.94,"BitDepth":10});
        let direct = |v: &Value| picture(v).unwrap().is_original;
        assert!(direct(&v));
        v["VideoRangeType"] = "DOVI".into();
        assert!(!direct(&v));
        v["AverageFrameRate"] = 30.into();
        assert!(direct(&v));
        v["Codec"] = "h264".into();
        v["BitDepth"] = 8.into();
        v["VideoRangeType"] = "SDR".into();
        assert!(!direct(&v));
        v["Width"] = 1920.into();
        v["Height"] = 1080.into();
        assert!(direct(&v));
        v["Height"] = 1920.into();
        assert!(!direct(&v));
        v["Height"] = 1080.into();
        v["PixelFormat"] = "yuv444p".into();
        assert!(!direct(&v));
    }
    #[test]
    fn rotated_tracks_need_new_pixels_even_at_a_supported_size() {
        let mut v =
            json!({"Codec":"h264","Width":640,"Height":360,"AverageFrameRate":24,"BitDepth":8});
        for angle in [0, 360, -360, 90, 270, -90, 180, 45] {
            v["Rotation"] = angle.into();
            assert_eq!(picture(&v).unwrap().is_original, angle % 360 == 0);
        }
        v["Rotation"] = "unexpected".into();
        assert!(!picture(&v).unwrap().is_original);
        v["Rotation"] = Value::Null;
        assert!(picture(&v).unwrap().is_original);
    }
    // Serves this many entries in pages. The first of them are photos.
    // The listener closes with the last expected request.
    fn folder(
        photos: usize,
        films: usize,
        requests: usize,
    ) -> (Active, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let client = Client::new(&address, "id", Arc::new(RootCertStore::empty())).unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..requests {
                let (mut stream, _) = listener.accept().unwrap();
                let mut head = [0; 4096];
                let n = stream.read(&mut head).unwrap();
                let head = std::str::from_utf8(&head[..n]).unwrap();
                let (_, start) = head.split_once("StartIndex=").unwrap();
                let start: usize = start.split_once('&').unwrap().0.parse().unwrap();
                let items: Vec<_> = (start..photos + films)
                    .take(STEP)
                    .map(|i| {
                        let kind = if i < photos { "Photo" } else { "Movie" };
                        json!({"Id":format!("{i:032x}"),"Name":format!("{i}"),"Type":kind})
                    })
                    .collect();
                let body =
                    json!({"Items":items,"StartIndex":start,"TotalRecordCount":photos+films})
                        .to_string();
                let length = body.len();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{body}"
                )
                .unwrap();
            }
        });
        let active = Active {
            name: "Server".into(),
            user: "Viewer".into(),
            user_id: "a".repeat(32),
            client,
            check: None,
            opened: None,
            playing: None,
        };
        (active, server)
    }
    #[test]
    fn films_after_many_photos_are_still_in_the_folder() {
        let (active, server) = folder(2 * STEP + 2, 3, 3);
        let films = active.entries("/Items?", MOST_ITEMS, end()).unwrap();
        let names: Vec<_> = films.iter().map(|film| film.name.as_str()).collect();
        let expected: Vec<_> = (0..3).map(|i| (2 * STEP + 2 + i).to_string()).collect();
        assert_eq!(names, expected);
        server.join().unwrap();
        // Nothing to show in all of it.
        let (active, server) = folder(5000, 0, OTHERS / STEP);
        assert_eq!(active.entries("/Items?", MOST_ITEMS, end()), Ok(vec![]));
        server.join().unwrap();
        // The longest list leaves a slow server a quarter of a second for each answer.
        let requests = MOST_ITEMS.div_ceil(STEP);
        assert!(PATIENCE / requests as u32 >= Duration::from_millis(250));
        let (active, server) = folder(0, MOST_ITEMS, requests);
        let films = active.entries("/Items?", MOST_ITEMS, end()).unwrap();
        assert_eq!(films.len(), MOST_ITEMS);
        server.join().unwrap();
    }
    #[test]
    fn a_film_has_another_type_in_each_kind_of_library() {
        let kind = |data: Value| item(&data).map(|item| item.kind);
        let of = |name: &str| kind(json!({"Id":"a".repeat(32),"Name":"A","Type":name}));
        for name in ["Movie", "Video", "MusicVideo"] {
            assert_eq!(of(name), Some(Kind::Film), "{name}");
        }
        // Home videos lie between photos, and that makes their folder an album.
        assert_eq!(of("PhotoAlbum"), Some(Kind::Folder));
        for name in ["Photo", "Book"] {
            assert_eq!(of(name), None, "{name}");
        }
        for (name, kind) in [
            ("MusicArtist", Kind::Artist),
            ("MusicAlbum", Kind::Album),
            ("Audio", Kind::Song),
            ("AudioBook", Kind::Book),
        ] {
            assert_eq!(of(name), Some(kind), "{name}");
        }
        let library = |of: Value| {
            kind(
                json!({"Id":"a".repeat(32),"Name":"A","Type":"CollectionFolder","CollectionType":of}),
            )
        };
        for name in [
            "movies",
            "tvshows",
            "homevideos",
            "musicvideos",
            "boxsets",
            "music",
            "books",
        ] {
            assert_eq!(library(name.into()), Some(Kind::Folder), "{name}");
        }
        // One for everything has no name for that.
        assert_eq!(library(Value::Null), Some(Kind::Folder));
    }
    #[test]
    fn a_song_names_who_plays_in_it_and_an_album_whose_it_is() {
        let of = |kind: &str| {
            let data = json!({"Id":"a".repeat(32),"Name":"A","Type":kind,"Album":"Low Water",
                "AlbumArtist":"The Lanterns","Artists":["The Lanterns","Nora Vale"]});
            let item = item(&data).unwrap();
            (item.artist, item.album)
        };
        let both = Some("The Lanterns, Nora Vale".to_owned());
        assert_eq!(of("Audio"), (both, Some("Low Water".into())));
        assert_eq!(of("MusicAlbum"), (Some("The Lanterns".into()), None));
        assert_eq!(of("Movie"), (None, None));
        let alone = json!({"Id":"a".repeat(32),"Name":"A","Type":"Audio","Artists":[]});
        assert_eq!(item(&alone).unwrap().artist, None);
    }
    #[test]
    fn what_a_person_has_put_together_keeps_its_order() {
        let sorted = |of: &str| place(&json!({"Type":of}), Kind::Folder, "a").unwrap();
        for of in ["Folder", "PhotoAlbum", "UserView", "CollectionFolder"] {
            assert!(sorted(of).contains("SortBy=SortName"), "{of}");
        }
        for of in ["BoxSet", "Playlist"] {
            assert!(!sorted(of).contains("Sort"), "{of}");
        }
    }
    #[test]
    fn server_text_cannot_choose_a_page_or_expand_a_query() {
        assert!(id("../../control").is_err());
        assert!(item(&json!({"Id":"home","Name":"A","Type":"Movie"})).is_none());
        assert_eq!(quote("a /&é"), "a%20%2F%26%C3%A9");
        assert_eq!(text(&json!(" A\u{202e}\nB "), 3).unwrap(), "AB");
    }
}
