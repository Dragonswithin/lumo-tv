// SPDX-License-Identifier: GPL-2.0-or-later
//! Library information, subject to the same video limits as Cast.
//! `listing` reads a long list in pages, `music` knows where the lists with songs are, `letters` divides those of a large
//! library, and `books` knows which files are an audiobook.
//! Keep only fields used by a page or the selected media source.
use super::letters::Letter;
use super::*;
use crate::library::books::{is_one, merge};
use crate::library::music::Part;
use crate::library::search::ranked;
use lumo_line::cast::h264::Sequence;
use lumo_line::cast::video::{Code, DOLBY_VISION};
use std::collections::HashSet;

/// A film in more files than this has only the first of them on its page.
const PARTS: usize = 24;
/// More chapters of a film are left out. A disc can have 99.
const CHAPTERS: usize = 99;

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
        note: None,
        length,
        position: if position < length || length.is_zero() {
            position
        } else {
            Duration::ZERO
        },
        is_seen: user["Played"].as_bool().unwrap_or_default(),
        art: art::name(data),
    })
}

/// Whether the pictures lie on their side. Only the file itself says so, and another container would
/// lose it.
pub(super) fn turned(data: &Value) -> bool {
    data["Rotation"].as_i64().is_some_and(|n| n % 360 != 0)
}

/// `indexed` is for an MP4 file, whose quarter turns the TV can do itself if the film is H.264.
fn picture_in(data: &Value, indexed: bool) -> Option<Picture> {
    let width = number(&data["Width"])?;
    let height = number(&data["Height"])?;
    if width == 0 || height == 0 {
        return None;
    }
    // Profile 5 has no ordinary HDR picture. A container change
    // keeps those pixels and can fail before playback. Let the server
    // map the colors until the TV's first-use memory fault is resolved.
    // As in Litefin, a DOVI or DOVIInvalid listing without a
    // profile needs evidence of a usable base layer.
    let kind = data["VideoRangeType"].as_str();
    let profile = number(&data["DvProfile"]);
    let map_colors = profile == Some(5)
        || kind.is_some_and(|s| {
            s.eq_ignore_ascii_case("DOVI") || s.eq_ignore_ascii_case("DOVIInvalid")
        }) && profile.is_none()
            && number(&data["DvBlSignalCompatibilityId"]).unwrap_or(0) == 0;
    let range = match kind {
        _ if map_colors => Range::DolbyVision,
        Some("HDR10" | "HDR10Plus") => Range::Hdr10,
        Some("HLG") => Range::Hlg,
        Some(s) if s.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("DOVI")) => Range::DolbyVision,
        _ => Range::Sdr,
    };
    let rate = data["AverageFrameRate"]
        .as_f64()
        .filter(|r| *r > 0.)
        .or_else(|| data["RealFrameRate"].as_f64());
    let code = match (data["Codec"].as_str(), number(&data["BitDepth"])) {
        (Some("h264"), Some(8)) if range == Range::Sdr => Some(Code::H264),
        (Some("hevc"), Some(8 | 10)) if !map_colors => Some(Code::Hevc),
        (Some("vp9"), Some(8))
            if range == Range::Sdr
                && data["Profile"] == "Profile 0"
                && data["PixelFormat"] == "yuv420p"
                && data["VideoRange"] == "SDR"
                && profile.is_none()
                && matches!(
                    data["ColorTransfer"].as_str(),
                    None | Some("bt709" | "smpte170m" | "unknown")
                )
                && (kind.is_none() || kind == Some("SDR")) =>
        {
            Some(Code::Vp9)
        }
        _ => None,
    };
    let max = code.and_then(|c| {
        let size = [width.try_into().ok()?, height.try_into().ok()?];
        // A low or missing estimate says nothing about the packets.
        // A high one can save a failed request or select a better edition.
        if c == Code::H264
            && number(&data["RefFrames"]).is_some_and(|n| !Sequence::can_store(size, n))
        {
            return None;
        }
        let rate = c.rate(size)?;
        Some(if range == Range::DolbyVision {
            rate.min(DOLBY_VISION)
        } else {
            rate
        })
    });
    let rotation = &data["Rotation"];
    let step = if indexed && code == Some(Code::H264) {
        90
    } else {
        360
    };
    let is_original = (rotation.is_null()
        || rotation.as_i64().is_some_and(|degrees| degrees % step == 0))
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

/// The chapters of a film or a book, as the file has them.
pub(super) fn marks(data: &Value) -> impl Iterator<Item = Mark> {
    let marks = data["Chapters"].as_array().into_iter().flatten();
    marks.map(|mark| (time(&mark["StartPositionTicks"]), text(&mark["Name"], 180)))
}

pub(super) fn video_stream(streams: &[Value]) -> Option<&Value> {
    streams
        .iter()
        .find(|v| v["Type"] == "Video" && v["IsExternal"] != true && v["IsImage"] != true)
}

fn details(
    data: &Value,
    prefer: Option<&str>,
    accept: impl Fn(&Value, &[Value], &Picture) -> bool,
) -> Option<(Value, Title)> {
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
            let video = video_stream(streams)?;
            let indexed = source["Container"]
                .as_str()
                .is_some_and(|s| s.split(',').any(|c| matches!(c, "mp4" | "mov")));
            let mut info = picture_in(video, indexed)?;
            if video["Codec"] == "vp9"
                && !matches!(source["Container"].as_str(), Some("mkv" | "webm"))
            {
                // A different container can carry a separate display transform.
                info.is_original = false;
            }
            accept(source, streams, &info).then_some((source, streams, info))
        })
        .max_by_key(|(s, _, p)| {
            // Continue Watching can point to a smaller copy with its
            // own position. Use that version while it is still playable.
            let selected = prefer.or_else(|| (!item.position.is_zero()).then_some(&item.id));
            let matches = selected.is_some_and(|id| s["Id"] == id);
            (p.is_original, matches, p.width.saturating_mul(p.height))
        })?;
    let (source, streams, picture) = best;
    let mut marks: Vec<_> = marks(data).take(CHAPTERS).collect();
    marks.retain(|(at, _)| item.length.is_zero() || *at < item.length);
    marks.sort_by_key(|(at, _)| *at);
    marks.dedup_by_key(|(at, _)| *at);
    let mut seen = HashSet::new();
    let tracks = streams
        .iter()
        .filter_map(track)
        .filter(|t| seen.insert(t.number))
        .collect();
    Some((
        source.clone(),
        Title {
            only_picture: false,
            item,
            picture,
            tracks,
            about: text(&data["Overview"], 1024).unwrap_or_default(),
            parts: Vec::new(),
            next: None,
            marks,
            skips: Vec::new(),
        },
    ))
}

/// Only replace the picture. A different cut or a changed sound or
/// subtitle selection would invalidate the choice on the title page.
pub(super) fn alternate(data: &Value, failed: &str) -> Option<(Value, Title)> {
    let (old, title) = details(data, None, |source, _, _| source["Id"] == failed)?;
    let duration = old["RunTimeTicks"].as_u64().filter(|t| *t > 0)?;
    details(data, None, |source, streams, info| {
        info.is_original
            && info.range != Range::DolbyVision
            && source["Id"]
                .as_str()
                .is_some_and(|id| !id.eq_ignore_ascii_case(failed))
            && source["RunTimeTicks"] == duration
            && streams
                .iter()
                .filter_map(track)
                .eq(title.tracks.iter().cloned())
    })
}

/// A version is also a library item only if both identifiers occur in
/// this item's list. Do not look up an unrelated stream as an item.
fn siblings(data: &Value, other: &str) -> bool {
    let Some(sources) = data["MediaSources"].as_array() else {
        return false;
    };
    let has = |id: &str| sources.iter().take(32).any(|s| s["Id"] == id);
    data["Id"].as_str().is_some_and(has) && has(other)
}

// Never take a bookmark across different cuts. Exact server ticks
// matter here, even if two lengths round to the same microsecond.
fn use_listing(data: &Value, source: &Value, listed: &Item, chosen: &Item, by_item: bool) -> bool {
    chosen.position.is_zero()
        && !chosen.is_seen
        && !listed.length.is_zero()
        && data["RunTimeTicks"] == source["RunTimeTicks"]
        && (by_item || !listed.position.is_zero() || listed.is_seen)
}

/// Candidates for the same cut. A search result can have no progress
/// of its own when someone watched another version on a different client.
fn copies<'a>(data: &'a Value, item: &Item) -> Vec<&'a str> {
    let Some(files) = data["MediaSources"].as_array() else {
        return Vec::new();
    };
    if files.len() < 2
        || !item.position.is_zero()
        || item.is_seen
        || item.length.is_zero()
        || !siblings(data, &item.id)
    {
        return Vec::new();
    }
    files
        .iter()
        .take(32)
        .filter_map(|s| {
            let id = identifier(&s["Id"]).ok()?;
            (id != item.id && s["RunTimeTicks"] == data["RunTimeTicks"]).then_some(id)
        })
        .collect()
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
        // Only a photo server has them.
        Kind::Photo | Kind::Video => return Err(GONE),
    })
}

impl Active {
    pub(super) fn home(&self, until: Instant) -> Result<Home> {
        let is_of_books = |view: &Value| view["CollectionType"] == "books";
        let folder = |view: &Value| {
            let mut entry = item(view)?;
            // Keep the owner's library name. The category also gives
            // a usable icon when Jellyfin has no primary picture.
            entry.note = match view["CollectionType"].as_str() {
                Some("movies") => Some("Movies"),
                Some("tvshows") => Some("Shows"),
                Some("music") => Some("Music"),
                Some("books") => Some("Audiobooks"),
                Some("homevideos") => Some("Home videos"),
                Some("musicvideos") => Some("Music videos"),
                _ => None,
            }
            .map(str::to_owned);
            Some((entry, is_of_books(view)))
        };
        // Let the server accept the sign-in before asking for more.
        let views = self.read("/UserViews?", 60, until, folder)?;
        std::thread::scope(|scope| {
            // Recently Added can take as long as all the other rows
            // together. Allow one extra read under the same deadline.
            let latest = || self.added(until);
            let helper = std::thread::Builder::new().spawn_scoped(scope, latest);
            let page = self.shelves(views, until);
            let added = match helper {
                Ok(job) => job.join().expect("Recently Added reader")?,
                Err(_) if page.is_ok() => latest()?,
                Err(_) => Vec::new(),
            };
            Ok(Home { added, ..page? })
        })
    }

    fn shelves(&self, views: Vec<(Item, bool)>, until: Instant) -> Result<Home> {
        let mut folders = Vec::new();
        for (folder, books) in views {
            // Keep the folder when the server could not say whether
            // it has audiobooks. A definite refusal of the login wins.
            if books {
                match self.has_sound(&folder.id, until) {
                    Ok(false) => continue,
                    Err(EXPIRED) => return Err(EXPIRED),
                    _ => {}
                }
            }
            folders.push(folder);
        }
        let begun = self.entries("/UserItems/Resume?MediaTypes=Video,Audio&", 24, until)?;
        let begun = merge(begun);
        let next = self.entries("/Shows/NextUp?", 12, until)?;
        Ok(Home {
            begun,
            next,
            folders,
            ..Home::default()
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
                "/Items?Recursive=true&IncludeItemTypes=Movie,Series,Video,MusicVideo,Episode,BoxSet,Playlist,MusicArtist,MusicAlbum,Audio,AudioBook&SearchTerm={}&",
                quote(words)
            ),
            MOST_ITEMS,
            until,
        )
        .map(|found| ranked(words, merge(found)))
    }
    pub(super) fn get(&self, name: &str, until: Instant) -> Result<Value> {
        let name = id(name)?;
        let path = format!(
            "/Items/{name}?UserId={}&Fields=Overview,Chapters,MediaSources,MediaStreams",
            self.user_id
        );
        let data = self.client.json(&path, None, until).map_err(error)?;
        if identifier(&data["Id"])? != name {
            return Err(BAD);
        }
        Ok(data)
    }
    /// The server also forgets the place in it, both times.
    pub(super) fn mark(&self, name: &str, is_seen: bool, until: Instant) -> Result<()> {
        // Write only the item whose progress is shown. Recheck both
        // listings first, as the server can regroup versions during a visit.
        let target =
            if let Some(recorded) = self.edition.as_ref().filter(|entry| entry.item == name) {
                let data = self.get(name, until)?;
                let (source, title) = self.selection(name, &data)?;
                let chosen = self
                    .version(&data, &source, until)?
                    .filter(|other| other.id == recorded.source)
                    .ok_or(GONE)?;
                if use_listing(
                    &data,
                    &source,
                    &title.item,
                    &chosen,
                    self.progress_on_listing,
                ) {
                    name
                } else {
                    &recorded.source
                }
            } else {
                name
            };
        let path = format!("/UserPlayedItems/{}?userId={}", id(target)?, self.user_id);
        let answer = match is_seen {
            true => self.client.json(&path, Some(&json!({})), until).map(drop),
            false => self.client.delete(&path, until),
        };
        answer.map_err(error)
    }
    pub(super) fn list(&self, name: &str, until: Instant) -> Result<Vec<Item>> {
        let (list, letter) = Letter::read(name);
        let (name, part) = Part::read(list);
        let data = self.get(name, until)?;
        let kind = item(&data).ok_or(GONE)?.kind;
        if kind == Kind::Book {
            return self.book(&data, until);
        }
        let is_music = data["CollectionType"] == "music";
        let place = match part {
            Some(part) if is_music => return self.of_music(list, (name, part), letter, until),
            _ if letter.is_some() => return Err(GONE),
            None if is_music => return self.music(name, until),
            None => place(&data, kind, name)?,
            Some(_) if kind == Kind::Folder => return Err(GONE),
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
    /// the first one in its lists, or the next episode, and with the parts to jump over. Without
    /// them, this one still plays.
    pub(super) fn title(&mut self, name: &str, until: Instant) -> Result<Title> {
        let data = self.get(name, until)?;
        let preferred = self
            .played_edition
            .as_ref()
            .and_then(|entry| (entry.item == name).then_some(entry.source.as_str()));
        let (source, mut title) = details(&data, preferred, |_, _, _| true).ok_or(GONE)?;
        let mut version = self.optional_version(&data, &source, until)?;
        if source["Id"] == name
            && let Some((other, progress)) = self.unfinished(&data, &title.item, until)?
        {
            title = other;
            version = Some(progress);
        }
        if let Some(chosen) = version {
            if !use_listing(
                &data,
                &source,
                &title.item,
                &chosen,
                self.progress_on_listing,
            ) {
                title.item.position = chosen.position;
                title.item.is_seen = chosen.is_seen;
            }
            title.item.length = chosen.length;
            self.edition = Some(Arc::new(Edition {
                item: name.into(),
                source: chosen.id,
            }));
        } else {
            self.edition = None;
        }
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
        title.skips = self.skips(&title, until);
        Ok(title)
    }
    /// Check a single other version directly. With more than two
    /// versions consult Continue Watching once to bound the work.
    fn unfinished(
        &self,
        data: &Value,
        item: &Item,
        until: Instant,
    ) -> Result<Option<(Title, Item)>> {
        let ids = copies(data, item);
        // Give this optional read the same allowance as the intro markers.
        let until = until.min(Instant::now() + Duration::from_secs(2));
        let id = match ids.as_slice() {
            [] => return Ok(None),
            [one] => *one,
            _ => {
                let recent = match self.entries("/UserItems/Resume?MediaTypes=Video&", 24, until) {
                    Ok(items) => items,
                    Err(EXPIRED) => return Err(EXPIRED),
                    Err(_) => return Ok(None),
                };
                let Some(id) = recent
                    .iter()
                    .find_map(|entry| ids.iter().copied().find(|id| *id == entry.id))
                else {
                    return Ok(None);
                };
                id
            }
        };
        if let Some((source, title)) = details(data, None, |s, _, p| s["Id"] == id && p.is_original)
            && let Some(chosen) = self.optional_version(data, &source, until)?
            && !chosen.position.is_zero()
        {
            return Ok(Some((title, chosen)));
        }
        Ok(None)
    }

    // A second copy need not delay browsing. A failed check before a
    // write, on the other hand, must report its real cause.
    fn optional_version(
        &self,
        data: &Value,
        source: &Value,
        until: Instant,
    ) -> Result<Option<Item>> {
        match self.version(data, source, until) {
            Err(EXPIRED) => Err(EXPIRED),
            Err(_) => Ok(None),
            checked => checked,
        }
    }

    fn version(&self, data: &Value, source: &Value, until: Instant) -> Result<Option<Item>> {
        let name = identifier(&data["Id"])?;
        let sid = identifier(&source["Id"])?;
        if sid == name || !siblings(data, sid) {
            return Ok(None);
        }
        let other = self.get(sid, until)?;
        if siblings(&other, name)
            && other["Type"] == data["Type"]
            && source["RunTimeTicks"].as_u64().is_some_and(|n| n > 0)
            && other["RunTimeTicks"] == source["RunTimeTicks"]
        {
            return Ok(item(&other));
        }
        Ok(None)
    }

    fn selection(&self, name: &str, data: &Value) -> Result<(Value, Title)> {
        let chosen = self.edition.as_ref().and_then(|entry| {
            (entry.item == name || entry.source == name).then_some(entry.source.as_str())
        });
        details(data, chosen, |_, _, _| true).ok_or(GONE)
    }

    pub(super) fn details(&self, name: &str, until: Instant) -> Result<(Value, Title)> {
        let data = self.get(name, until)?;
        self.selection(name, &data)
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
    fn picture(data: &Value) -> Option<Picture> {
        picture_in(data, false)
    }

    #[test]
    fn picture_limits_follow_the_shared_modes() {
        let mut v = json!({"Codec":"hevc","Width":3840,"Height":2160,"AverageFrameRate":59.94,"BitDepth":10});
        let direct = |v: &Value| picture(v).unwrap().is_original;
        assert!(direct(&v));
        v["VideoRangeType"] = "DOVIWithHDR10".into();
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
    fn vp9_copies_only_known_eight_bit_sdr_at_the_shared_rates() {
        let film = json!({"Codec":"vp9","Profile":"Profile 0","BitDepth":8,"PixelFormat":"yuv420p",
            "VideoRange":"SDR","VideoRangeType":"SDR","Width":3840,"Height":2160,"AverageFrameRate":30});
        let original = |v: &Value| picture(v).unwrap().is_original;
        assert!(original(&film));
        for (field, value) in [
            ("BitDepth", json!(10)),
            ("Profile", json!("Profile 2")),
            ("VideoRange", Value::Null),
            ("VideoRangeType", json!("HLG")),
            ("ColorTransfer", json!("smpte2084")),
            ("PixelFormat", json!("yuv420p10le")),
            ("AverageFrameRate", json!(60)),
            ("Rotation", json!(90)),
        ] {
            let mut v = film.clone();
            v[field] = value;
            assert!(!original(&v), "{field}");
        }
        let mut smaller = film;
        smaller["Width"] = 2560.into();
        smaller["Height"] = 1440.into();
        smaller["AverageFrameRate"] = 60.into();
        assert!(original(&smaller));
    }

    #[test]
    fn a_dolby_vision_listing_without_a_usable_base_needs_conversion() {
        let mut video = json!({
            "Codec":"hevc", "Width":1920, "Height":1080, "AverageFrameRate":24, "BitDepth":10
        });
        for kind in ["DOVIInvalid", "doviinvalid", "dovi", "DOVI"] {
            video["VideoRangeType"] = kind.into();
            video["DvBlSignalCompatibilityId"] = Value::Null;
            let film = picture(&video).unwrap();
            assert_eq!(film.range, Range::DolbyVision, "{kind}");
            assert!(!film.is_original, "{kind}");
            video["DvBlSignalCompatibilityId"] = 1.into();
            assert!(picture(&video).unwrap().is_original, "{kind}");
        }
    }

    #[test]
    fn a_known_avc_reference_excess_skips_the_original_request() {
        let mut video = json!({
            "Codec":"h264", "BitDepth":8, "AverageFrameRate":24, "Height":1080, "Width":1920
        });
        // An absent or low estimate never replaces the check of the actual headers.
        assert!(picture(&video).unwrap().is_original);
        for (width, height, maximum) in [
            (1920, 1080, 8),
            (1440, 1080, 9),
            (1920, 800, 16),
            (1920, 801, 10),
            (1536, 960, 16),
            (1552, 960, 12),
        ] {
            video["Width"] = width.into();
            video["Height"] = height.into();
            video["RefFrames"] = maximum.into();
            assert!(picture(&video).unwrap().is_original, "{width}x{height}");
            video["RefFrames"] = (maximum + 1).into();
            assert!(!picture(&video).unwrap().is_original, "{width}x{height}");
        }
        video["Codec"] = "hevc".into();
        assert!(picture(&video).unwrap().is_original);
    }

    #[test]
    fn prefer_a_playable_edition_over_avc_that_exceeds_the_reference_limit() {
        let data = json!({
            "Id":"a".repeat(32), "Name":"Coast", "Type":"Movie",
            "MediaSources":[
                {"Id":"b".repeat(32),"MediaStreams":[{
                    "Type":"Video","Codec":"h264","Width":1920,"Height":1080,
                    "BitDepth":8,"AverageFrameRate":24,"RefFrames":16
                }]},
                {"Id":"c".repeat(32),"MediaStreams":[{
                    "Type":"Video","Codec":"h264","Width":1280,"Height":720,
                    "BitDepth":8,"AverageFrameRate":24,"RefFrames":4
                }]}
            ]
        });
        let (source, title) = details(&data, None, |_, _, _| true).unwrap();
        assert_eq!(source["Id"], "c".repeat(32));
        assert!(title.picture.is_original);
    }

    #[test]
    fn profile_five_needs_new_pixels_even_at_film_rates() {
        let mut v = json!({
            "Codec":"hevc", "Width":3840, "Height":2160, "BitDepth":10,
            "VideoRangeType":"DOVI", "DvProfile":5, "DvBlSignalCompatibilityId":0
        });
        for rate in [23.976, 24., 30., 60.] {
            v["AverageFrameRate"] = rate.into();
            assert!(!picture(&v).unwrap().is_original, "{rate}");
        }
        v["AverageFrameRate"] = 24.into();
        v["VideoRangeType"] = Value::Null;
        let film = picture(&v).unwrap();
        assert_eq!(film.range, Range::DolbyVision);
        assert!(!film.is_original);
        v["DvProfile"] = Value::Null;
        v["VideoRangeType"] = "DOVI".into();
        assert!(!picture(&v).unwrap().is_original);
        v["DvBlSignalCompatibilityId"] = 1.into();
        assert!(picture(&v).unwrap().is_original);
        v["DvProfile"] = 8.into();
        v["VideoRangeType"] = "DOVIWithHDR10".into();
        assert!(picture(&v).unwrap().is_original);
        for kind in ["HDR10", "HLG", "SDR"] {
            v["DvProfile"] = Value::Null;
            v["DvBlSignalCompatibilityId"] = Value::Null;
            v["VideoRangeType"] = kind.into();
            assert!(picture(&v).unwrap().is_original);
        }
    }
    #[test]
    fn prefer_a_usable_edition_of_a_profile_five_film() {
        for kind in ["HDR10", "SDR"] {
            let data = json!({
                "Id":"a".repeat(32), "Name":"Coast", "Type":"Movie",
                "MediaSources":[
                    {"Id":"b".repeat(32),"MediaStreams":[{
                        "Type":"Video","Codec":"hevc","Width":3840,"Height":2160,
                        "BitDepth":10,"AverageFrameRate":24,"VideoRangeType":"DOVI","DvProfile":5
                    }]},
                    {"Id":"c".repeat(32),"MediaStreams":[{
                        "Type":"Video","Codec":"hevc","Width":1920,"Height":1080,
                        "BitDepth":10,"AverageFrameRate":24,"VideoRangeType":kind
                    }]}
                ]
            });
            let (source, title) = details(&data, None, |_, _, _| true).unwrap();
            assert_eq!(source["Id"], "c".repeat(32));
            assert!(title.picture.is_original);
        }
    }

    #[test]
    fn editions_must_keep_the_cut_and_tracks() {
        let video = json!({"Type":"Video","Codec":"h264","Width":640,"Height":360,
                           "BitDepth":8,"AverageFrameRate":24});
        let sound = json!({"Type":"Audio","Index":1,"Codec":"aac","Channels":2,"Language":"eng"});
        let subtitles = json!({"Type":"Subtitle","Index":2,"Codec":"srt","Language":"spa"});
        let failed = "b".repeat(32);
        let old =
            json!({"Id":failed, "RunTimeTicks":80_000_000,"MediaStreams":[video,sound,subtitles]});
        let mut new = old.clone();
        new["Id"] = "c".repeat(32).into();
        let try_it = |source: &Value| {
            alternate(
                &json!({"Id":"a".repeat(32), "Name":"Coast", "Type":"Movie",
                "MediaSources":[old,source]}),
                &failed,
            )
            .map(|(s, _)| s["Id"].clone())
        };
        assert_eq!(try_it(&new), Some(new["Id"].clone()));
        assert_eq!(try_it(&old), None);
        let mut shorter = new.clone();
        shorter["RunTimeTicks"] = 78_750_000.into();
        assert_eq!(try_it(&shorter), None);
        shorter["RunTimeTicks"] = Value::Null;
        assert_eq!(try_it(&shorter), None);
        for (index, field, different) in [
            (1, "Language", json!("fra")),
            (1, "Index", json!(5)),
            (2, "Language", json!("deu")),
            (2, "IsDefault", json!(true)),
            (0, "Width", json!(8192)),
            (0, "VideoRangeType", json!("DOVI")),
        ] {
            let mut other = new.clone();
            other["MediaStreams"][index][field] = different;
            assert_eq!(try_it(&other), None);
        }
    }

    #[test]
    fn continue_with_the_copy_that_has_the_position() {
        let big = "e".repeat(32);
        let small = "d".repeat(32);
        let video = |name: &str, w: u32| {
            json!({"Id":name, "MediaStreams":[{
            "Type":"Video", "Codec":"h264","Width":w,"Height":360,
            "BitDepth":8,"AverageFrameRate":24}]})
        };
        let mut data = json!({"Id":small, "Name":"Sea", "Type":"Movie",
            "MediaSources":[video(&small,640),video(&big,1280)]});
        let width = |data: &Value, choice: Option<&str>| {
            details(data, choice, |_, _, _| true)
                .unwrap()
                .1
                .picture
                .width
        };
        assert!(siblings(&data, &big));
        assert!(!siblings(&data, &"a".repeat(32)));
        assert_eq!(width(&data, None), 1280);
        assert_eq!(width(&data, Some(&small)), 640);
        data["UserData"] = json!({"PlaybackPositionTicks":45_000_000});
        assert_eq!(width(&data, None), 640);
        data["MediaSources"][0]["MediaStreams"][0]["IsInterlaced"] = true.into();
        assert_eq!(width(&data, None), 1280);
        data["MediaSources"].as_array_mut().unwrap().remove(0);
        assert_eq!(width(&data, Some(&small)), 1280);
        assert!(!siblings(&data, &big));
    }

    #[test]
    fn other_versions_need_an_empty_listing_and_the_same_running_time() {
        let a = "a".repeat(32);
        let b = "b".repeat(32);
        let mut data = json!({"Id":a,"Name":"Bay","Type":"Movie","RunTimeTicks":100_000_000,
            "MediaSources":[{"Id":a,"RunTimeTicks":100_000_000}]});
        let mut entry = item(&data).unwrap();
        assert!(copies(&data, &entry).is_empty());
        data["MediaSources"]
            .as_array_mut()
            .unwrap()
            .push(json!({"Id":b,"RunTimeTicks":100_000_000}));
        assert_eq!(copies(&data, &entry), [b.as_str()]);
        entry.position = Duration::from_secs(3);
        assert!(copies(&data, &entry).is_empty());
        entry.position = Duration::ZERO;
        entry.is_seen = true;
        assert!(copies(&data, &entry).is_empty());
        entry.is_seen = false;
        data["MediaSources"][1]["RunTimeTicks"] = 99_999_999.into();
        assert!(copies(&data, &entry).is_empty());
        data["MediaSources"][1]["RunTimeTicks"] = Value::Null;
        assert!(copies(&data, &entry).is_empty());
    }

    #[test]
    fn only_an_indexed_avc_file_can_keep_a_quarter_turn() {
        let mut v =
            json!({"Codec":"h264","Width":640,"Height":360,"AverageFrameRate":24,"BitDepth":8});
        for angle in [0, 360, -360, 90, 270, -90, 180, 45] {
            v["Rotation"] = angle.into();
            assert_eq!(picture(&v).unwrap().is_original, angle % 360 == 0);
            assert_eq!(picture_in(&v, true).unwrap().is_original, angle % 90 == 0);
            assert_eq!(turned(&v), angle % 360 != 0);
        }
        v["Rotation"] = 90.into();
        v["Codec"] = "hevc".into();
        assert!(!picture_in(&v, true).unwrap().is_original);
        v["Codec"] = "h264".into();
        v["Rotation"] = "unexpected".into();
        assert!(!picture(&v).unwrap().is_original);
        v["Rotation"] = Value::Null;
        assert!(picture(&v).unwrap().is_original);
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
