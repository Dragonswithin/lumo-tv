// SPDX-License-Identifier: GPL-2.0-or-later
//! A stand-in for a Jellyfin server, for a guest without a network and for tests of the client.
//!
//! It answers what Lumo Player asks for in the words of Jellyfin 12.4, and its titles are those of
//! `Sample`. So whatever a client finds here has to be the same as what the sample says itself.
//! It is as strict as the real one where a client can go wrong: nothing personal without the key,
//! lists in chunks over HTTP/1.1, and a file in the wanted range. It proves nothing about the real
//! server. That one runs in the lab, see `lab/jellyfin.py`.
//!
//! What a film shows is `ID.mkv` in a folder. What a server makes from it, from second N on, is
//! `ID-N.mkv` there. Both can be missing, and then only the film fails. A song is the silence of
//! `Sample::song`. `/lab/reports` has what the client has said about its films and songs, for the
//! check at the end.
//!
//! Each connection has a thread and lasts until the client closes it.
use httparse::{EMPTY_HEADER, Request, Status};
use lumo_line::player::art::Art;
use lumo_line::player::skip::{Part, Skip};
use lumo_player::library::{Item, Kind, Library, Mark, Medium, Moment, Range, Wish, books};
use lumo_player::sample::{CODE, DISC, FOLDER, LOOKS, SERVER, Sample, Stream, USER};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::File;
use std::io::{ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const SERVER_ID: &str = "5a3b1e00000000000000000000000001";
const USER_ID: &str = "5a3b1e00000000000000000000000002";
/// They open nothing but this stand-in.
const SECRET: &str = "5a3b1e00000000000000000000000003";
const KEY: &str = "5a3b1e00000000000000000000000004";
const LONGEST_REQUEST: usize = 64 * 1024;

/// Answer every connection until the program ends.
pub fn serve(listener: TcpListener, films: &Path) {
    let server = Arc::new(StandIn {
        state: Mutex::default(),
        films: films.into(),
        #[cfg(test)]
        arrivals: Default::default(),
    });
    for stream in listener.incoming().flatten() {
        let server = server.clone();
        // A client may leave in the middle of a film.
        thread::spawn(move || server.talk(stream).ok());
    }
}

#[derive(Default)]
struct State {
    library: Sample,
    /// How often a client has asked about the code. `None` without one.
    looks: Option<u32>,
    reports: Vec<Value>,
    revoked: bool,
}

struct StandIn {
    state: Mutex<State>,
    films: PathBuf,
    #[cfg(test)]
    arrivals: (Mutex<[bool; 2]>, std::sync::Condvar),
}

struct Question {
    method: String,
    /// The parts between the slashes, and the values by their names, in small letters.
    path: Vec<String>,
    values: HashMap<String, String>,
    has_key: bool,
    /// The first byte and the last one.
    range: Option<(u64, Option<u64>)>,
    body: Value,
    /// HTTP/1.1, so another question can follow.
    stays: bool,
}

enum Answer {
    Json(Value),
    Text(String),
    Done,
    /// The file itself, in any range.
    File(PathBuf),
    /// The same as if it was made at this moment: nobody knows its length.
    Running(PathBuf),
    Sound(Vec<u8>),
    Picture(Vec<u8>),
    Refused(u16),
}

impl StandIn {
    fn talk(&self, mut stream: TcpStream) -> Result<()> {
        let mut data = Vec::new();
        while let Some(question) = read(&mut stream, &mut data)? {
            let answer = self.answer(&question);
            send(&mut stream, &question, answer)?;
            if !question.stays {
                break;
            }
        }
        Ok(())
    }

    fn answer(&self, question: &Question) -> Answer {
        let path: Vec<&str> = question.path.iter().map(String::as_str).collect();
        let path = (question.method.as_str(), &path[..]);
        let value = |name: &str| question.values.get(name).map_or("", String::as_str);
        // Before the lock, because the real one answers others in the meantime.
        if path.1.ends_with(&["latest"]) && self.films.join("slow-latest").exists() {
            thread::sleep(Duration::from_secs(4));
        }
        #[cfg(test)]
        if let ["useritems", "resume"] | ["items", "latest"] = path.1 {
            let latest = path.1[1] == "latest";
            if latest && let Ok(status) = std::fs::read_to_string(self.films.join("refuse-latest"))
            {
                return Answer::Refused(status.parse().unwrap());
            }
            // Neither reply can start before both requests arrive.
            if self.films.join("together").exists() {
                let (arrivals, change) = &self.arrivals;
                let mut seen = arrivals.lock().unwrap();
                seen[usize::from(latest)] = true;
                change.notify_all();
                let (_seen, timeout) = change
                    .wait_timeout_while(seen, Duration::from_secs(1), |seen| {
                        !seen[usize::from(!latest)]
                    })
                    .unwrap();
                if timeout.timed_out() {
                    return Answer::Refused(503);
                }
            }
        }
        let mut state = self.state.lock().unwrap();
        let State {
            library,
            looks,
            reports,
            revoked,
        } = &mut *state;
        let is_confirmed = |looks: Option<u32>| looks.is_some_and(|looks| looks > LOOKS);
        let code = |looks| {
            Answer::Json(json!({
                "Authenticated": is_confirmed(looks), "Secret": SECRET, "Code": CODE,
                "DateAdded": "2026-12-28T00:00:00.0000000Z",
            }))
        };
        match path {
            ("GET", ["system", "info", "public"]) if self.films.join("deny-public").exists() => {
                return Answer::Refused(401);
            }
            ("GET", ["system", "info", "public"]) => {
                return Answer::Json(json!({
                    "Id": SERVER_ID, "ServerName": SERVER, "Version": "12.4.0",
                    "ProductName": "Jellyfin Server", "StartupWizardCompleted": true,
                }));
            }
            ("GET", ["quickconnect", "enabled"]) => return Answer::Json(true.into()),
            ("POST", ["quickconnect", "initiate"]) => {
                *looks = Some(0);
                return code(*looks);
            }
            ("GET", ["quickconnect", "connect"]) if self.films.join("starting").exists() => {
                return Answer::Refused(503);
            }
            ("GET", ["quickconnect", "connect"]) if value("secret") == SECRET => {
                *looks = looks.map(|looks| looks + 1);
                return looks.map_or(Answer::Refused(404), |looks| code(Some(looks)));
            }
            ("POST", ["users", "authenticatewithquickconnect"])
                if self.films.join("refuse-code").exists() =>
            {
                let status = std::fs::read_to_string(self.films.join("refuse-code"));
                return Answer::Refused(status.unwrap().parse().unwrap());
            }
            ("POST", ["users", "authenticatewithquickconnect"])
                if question.body["Secret"] == SECRET && is_confirmed(*looks) =>
            {
                *looks = None;
                *revoked = false;
                return Answer::Json(json!({
                    "User": {"Id": USER_ID, "Name": USER, "ServerId": SERVER_ID,
                             "Policy": {"IsAdministrator": false}},
                    "AccessToken": KEY, "ServerId": SERVER_ID,
                }));
            }
            _ if !question.has_key || *revoked => return Answer::Refused(401),
            _ => {}
        }
        let list = |items: Vec<Item>| {
            let number = |name| value(name).parse::<usize>().ok();
            let start = number("startindex").unwrap_or(0);
            let count = number("limit").unwrap_or(usize::MAX);
            let some = items.iter().skip(start).take(count).map(entry);
            Answer::Json(json!({
                "Items": some.collect::<Vec<_>>(), "TotalRecordCount": items.len(),
                "StartIndex": start,
            }))
        };
        let found = match path {
            ("GET", ["userviews"]) => library.home().map(|home| list(home.folders)),
            ("GET", ["useritems", "resume"]) => library.home().map(|home| list(home.begun)),
            ("GET", ["shows", "nextup"]) => library.home().map(|home| list(home.next)),
            ("GET", ["shows", show, "seasons"]) => library.list(show).map(list),
            ("GET", ["shows", _, "episodes"]) if !value("adjacentto").is_empty() => {
                let id = value("adjacentto");
                let of_show = |library: &mut Sample| -> lumo_player::library::Result<Vec<Item>> {
                    let season = library.parent(id)?.ok_or("gone")?.id;
                    let show = library.parent(&season)?.ok_or("gone")?.id;
                    let mut all = Vec::new();
                    for season in library.list(&show)? {
                        all.extend(library.list(&season.id)?);
                    }
                    let at = all.iter().position(|item| item.id == id).ok_or("gone")?;
                    let end = all.len().min(at + 2);
                    Ok(all[at.saturating_sub(1)..end].to_vec())
                };
                of_show(library).map(list)
            }
            ("GET", ["shows", _, "episodes"]) => library.list(value("seasonid")).map(list),
            ("GET", ["artists", "albumartists"]) => library
                .list(&(value("parentid").to_owned() + "-artists"))
                .map(list),
            ("GET", ["items"]) if !value("searchterm").is_empty() => {
                library.search(value("searchterm")).map(list)
            }
            // The albums of an artist, or the songs. Here a page also has a list of these songs.
            ("GET", ["items"]) if !value("albumartistids").is_empty() => {
                library.list(value("albumartistids")).map(|mut items| {
                    items.retain(|item| item.kind == Kind::Album);
                    list(items)
                })
            }
            ("GET", ["items"]) if !value("artistids").is_empty() => library
                .list(&(value("artistids").to_owned() + "-songs"))
                .map(list),
            ("GET", ["items"]) => {
                let of = value("parentid");
                if value("includeitemtypes") == "AudioBook" {
                    #[cfg(test)]
                    if self.films.join("revoke-books").exists() {
                        return Answer::Refused(401);
                    }
                    // The one about a whole library only asks whether there are any.
                    let files = library.files(of).unwrap_or_default();
                    let files: Vec<_> = files.iter().map(book).collect();
                    let count = files.len();
                    let start = value("startindex").parse().unwrap_or(0).min(count);
                    return Answer::Json(json!({
                        "Items": files[start..], "TotalRecordCount": count, "StartIndex": start
                    }));
                }
                if library.item(of).is_ok_and(|item| item.name == FOLDER) {
                    let files = library.files(of).unwrap_or_default();
                    return Answer::Json(json!({
                        "Items": files.iter().map(book).collect::<Vec<_>>(),
                        "TotalRecordCount": files.len(), "StartIndex": 0
                    }));
                }
                let is_album = library.item(of).is_ok_and(|item| item.kind == Kind::Album);
                let part = match value("includeitemtypes") {
                    "MusicAlbum" => "-albums",
                    "Audio" if !is_album => "-songs",
                    _ => "",
                };
                library.list(&(of.to_owned() + part)).map(list)
            }
            // The real one also answers with a bare list here.
            ("GET", ["items", "latest"]) => library
                .home()
                .map(|home| Answer::Json(home.added.iter().map(entry).collect())),
            ("GET", ["items", "ffffffffffffffffffffffffffffffff"]) => Ok(Answer::Refused(403)),
            ("GET", ["items", id]) => self.details(library, id).map(Answer::Json),
            // The other formats of the real one are none that Player reads.
            ("GET", ["items", id, "images", "primary"]) if value("format") == "Png" => {
                let art = library.pictures().and_then(|pictures| pictures.picture(id));
                art.map(|art| Answer::Picture(png(&art))).ok_or("none")
            }
            ("POST", ["items", id, "playbackinfo"]) => {
                self.playback(library, id, &question.body).map(Answer::Json)
            }
            ("GET", ["mediasegments", id]) => library.title(id).map(|title| segments(&title.skips)),
            ("GET", ["videos", id, "additionalparts"]) => library.title(id).map(|t| list(t.parts)),
            ("GET", ["videos", id, "stream"]) => Ok(Answer::File(self.film(id, ""))),
            ("GET", ["videos", _, "stream.mkv"])
                if self.films.join("failed-conversion").exists() =>
            {
                Ok(Answer::Refused(500))
            }
            ("GET", ["videos", id, "stream.mkv"]) => {
                let ticks = value("starttimeticks").parse().unwrap_or(0);
                let from = format!("-{}", time(ticks).as_secs());
                let is_hevc = value("videocodec") == "hevc";
                if is_hevc && self.films.join("no-hevc").exists() {
                    return Answer::Refused(500);
                }
                let large = self.film(id, &format!("{from}-hevc"));
                Ok(Answer::Running(if is_hevc && large.exists() {
                    large
                } else {
                    self.film(id, &from)
                }))
            }
            ("DELETE", ["videos", "activeencodings"]) => {
                let session = value("playsessionid");
                reports.push(json!({"event": "encoder", "body": session}));
                Ok(Answer::Done)
            }
            ("GET", ["audio", id, "stream.aac"]) => {
                let from = time(value("starttimeticks").parse().unwrap_or(0));
                library.song(id, from).map(|mut song| {
                    let mut data = Vec::new();
                    song.stream.read_to_end(&mut data).unwrap();
                    Answer::Sound(data)
                })
            }
            ("GET", ["videos", id, _, "subtitles", number, "stream.srt"]) => library
                .subtitles(id, number.parse().unwrap_or(0))
                .map(Answer::Text),
            ("POST", ["sessions", "playing", rest @ ..]) => {
                let body = &question.body;
                reports.push(json!({"event": rest.first().unwrap_or(&"playing"), "body": body}));
                report(library, rest, body).map(|()| Answer::Done)
            }
            ("POST", ["userplayeditems", id]) => library.mark(id, true).map(|()| Answer::Done),
            ("DELETE", ["userplayeditems", id]) => library.mark(id, false).map(|()| Answer::Done),
            ("POST", ["sessions", "logout"]) => {
                *revoked = true;
                Ok(Answer::Done)
            }
            ("GET", ["lab", "reports"]) => Ok(Answer::Json(reports.clone().into())),
            _ => Err("unknown"),
        };
        found.unwrap_or(Answer::Refused(404))
    }

    fn film(&self, id: &str, from: &str) -> PathBuf {
        // Only a number can be a part of the path.
        let id = u128::from_str_radix(id, 16).unwrap_or(0);
        self.films.join(format!("{id:032x}{from}.mkv"))
    }

    /// An entry with everything about its file.
    fn details(&self, library: &mut Sample, id: &str) -> lumo_player::library::Result<Value> {
        let Ok(title) = library.title(id) else {
            // A folder or a show has no file, and the client does not ask for the one of a song.
            let item = library.item(id)?;
            if item.kind == Kind::Book {
                let mut data = book(&library.files(id)?[0]);
                data["ParentId"] = library.parent(id)?.ok_or("gone")?.id.into();
                return Ok(data);
            }
            let mut data = entry(&item);
            if item.kind == Kind::Season {
                data["SeriesId"] = library.parent(id)?.ok_or("gone")?.id.into();
            }
            return Ok(data);
        };
        let mut json = entry(&title.item);
        if title.item.kind == Kind::Episode {
            let season = library.parent(id)?.ok_or("gone")?;
            json["SeriesId"] = library.parent(&season.id)?.ok_or("gone")?.id.into();
        }
        if !title.parts.is_empty() {
            json["PartCount"] = (title.parts.len() + 1).into();
        }
        json["Overview"] = title.about.as_str().into();
        json["Chapters"] = chapters(&title.marks);
        json["MediaSources"] = json!([self.source(library, id)?]);
        json["MediaStreams"] = json["MediaSources"][0]["MediaStreams"].clone();
        Ok(json)
    }

    fn source(&self, library: &mut Sample, id: &str) -> lumo_player::library::Result<Value> {
        let title = library.title(id)?;
        let size = self.film(id, "").metadata().map_or(0, |file| file.len());
        let (range, kind) = match title.picture.range {
            Range::Sdr => ("SDR", "SDR"),
            Range::Hdr10 => ("HDR", "HDR10"),
            Range::Hlg => ("HDR", "HLG"),
            Range::DolbyVision => ("HDR", "DOVI"),
        };
        let mut streams = vec![json!({
            "Type": "Video", "Index": 0, "Codec": codec(title.picture.height),
            "Width": title.picture.width, "Height": title.picture.height,
            "VideoRange": range, "VideoRangeType": kind,
            "BitDepth": if range == "SDR" { 8 } else { 10 },
            "AverageFrameRate": 24, "RealFrameRate": 24, "IsInterlaced": false,
            // The real one says 1 for every film, whatever is in it.
            "RefFrames": 1, "IsDefault": true, "IsForced": false, "IsExternal": false,
        })];
        streams.extend((1..).zip(library.streams(id)?).map(stream));
        Ok(json!({
            "Id": id, "Name": title.item.name, "Protocol": "File", "Type": "Default",
            "Container": "mkv", "Size": size, "IsRemote": false,
            "RunTimeTicks": ticks(title.item.length), "MediaStreams": streams,
            "DefaultAudioStreamIndex": 1,
        }))
    }

    /// Whether the player takes the file as it is, by the formats that it has named.
    fn playback(
        &self,
        library: &mut Sample,
        id: &str,
        body: &Value,
    ) -> lumo_player::library::Result<Value> {
        let item = library.item(id)?;
        if matches!(item.kind, Kind::Song | Kind::Book) {
            return song(&item, body);
        }
        let mut source = self.source(library, id)?;
        let sound = body["AudioStreamIndex"].as_u64().unwrap_or(1);
        let streams = &source["MediaStreams"];
        let codecs = [&streams[0]["Codec"], &streams[sound as usize]["Codec"]];
        let names = |list: &Value, codec: &Value| {
            let mut names = list.as_str().unwrap_or_default().split(',');
            names.any(|name| *codec == name)
        };
        let profiles = body["DeviceProfile"]["DirectPlayProfiles"].as_array();
        let fits = |profile: &Value| {
            profile["Type"] == "Video"
                && names(&profile["Container"], &"mkv".into())
                && names(&profile["VideoCodec"], codecs[0])
                && names(&profile["AudioCodec"], codecs[1])
        };
        // The real one takes the usual subtitles if the player does not say which, and draws those
        // of a disc into the picture.
        let is_drawn = |stream: &Value| {
            stream["Codec"] == DISC
                && match body["SubtitleStreamIndex"].as_i64() {
                    Some(wanted) => stream["Index"] == wanted,
                    None => stream["IsDefault"] == true,
                }
        };
        let is_drawn = streams.as_array().unwrap().iter().any(is_drawn);
        let fits = !is_drawn && profiles.is_some_and(|profiles| profiles.iter().any(fits));
        source["SupportsDirectPlay"] = fits.into();
        source["SupportsDirectStream"] = fits.into();
        source["SupportsTranscoding"] = (!fits).into();
        if !fits {
            source["TranscodingContainer"] = "mkv".into();
            source["TranscodingSubProtocol"] = "http".into();
            let mut url =
                format!("/videos/{id}/stream.mkv?MediaSourceId={id}&AudioStreamIndex={sound}");
            let made = &body["DeviceProfile"]["TranscodingProfiles"][0]["VideoCodec"];
            let made = made.as_str().unwrap_or_default();
            url += &format!("&DeviceId=stand-in&VideoCodec={made}");
            if is_drawn {
                url += &format!("&SubtitleStreamIndex={}", body["SubtitleStreamIndex"]);
                url += "&SubtitleMethod=Encode";
            }
            source["TranscodingUrl"] = url.into();
        }
        for stream in source["MediaStreams"].as_array_mut().into_iter().flatten() {
            if stream["Type"] == "Subtitle" {
                let url = format!(
                    "/Videos/{id}/{id}/Subtitles/{}/0/Stream.srt",
                    stream["Index"]
                );
                stream["DeliveryMethod"] = "External".into();
                stream["DeliveryUrl"] = url.into();
            }
        }
        Ok(json!({"MediaSources": [source], "PlaySessionId": SECRET}))
    }
}

/// A server makes any sound that a client has asked for, but only in a form that it has named.
fn song(item: &Item, body: &Value) -> lumo_player::library::Result<Value> {
    let profiles = body["DeviceProfile"]["TranscodingProfiles"].as_array();
    let is_sound = |profile: &&Value| profile["Type"] == "Audio" && profile["AudioCodec"] == "aac";
    let profile = profiles.and_then(|all| all.iter().find(is_sound));
    let profile = profile.ok_or("no form")?;
    let id = item.id.as_str();
    let from = body["StartTimeTicks"].as_u64().unwrap_or(0);
    let start = match from {
        0 => String::new(),
        from => format!("&StartTimeTicks={from}"),
    };
    let source = json!({
        "Id": id, "Name": item.name, "Container": "flac", "RunTimeTicks": ticks(item.length),
        "SupportsDirectPlay": false, "SupportsDirectStream": false, "SupportsTranscoding": true,
        "TranscodingContainer": profile["Container"], "TranscodingSubProtocol": profile["Protocol"],
        "TranscodingUrl":
            format!("/audio/{id}/stream.aac?MediaSourceId={id}&AudioCodec=aac&ApiKey={KEY}{start}"),
    });
    Ok(json!({"MediaSources": [source], "PlaySessionId": SECRET}))
}

fn report(library: &mut Sample, event: &[&str], body: &Value) -> lumo_player::library::Result<()> {
    let moment = match event {
        [] => Moment::Begins,
        ["progress"] if body["IsPaused"] == true => Moment::Paused,
        ["progress"] => Moment::Plays,
        ["stopped"] => Moment::Ends,
        _ => return Err("unknown"),
    };
    if moment == Moment::Begins {
        let id = body["ItemId"].as_str().unwrap_or_default();
        if library.song(id, Duration::ZERO).is_err() {
            library.open(&Wish {
                video_only: false,
                id: id.into(),
                from: Duration::ZERO,
                sound: None,
                drawn: None,
            })?;
        }
    }
    library.report(moment, time(body["PositionTicks"].as_u64().unwrap_or(0)))
}

/// A tick is a tenth of a microsecond.
fn ticks(time: Duration) -> u64 {
    time.as_micros() as u64 * 10
}

fn time(ticks: u64) -> Duration {
    Duration::from_micros(ticks / 10)
}

fn codec(height: u32) -> &'static str {
    if height > 1080 { "hevc" } else { "h264" }
}

/// An entry as a list has it. What it does not have is missing, as on the real one.
fn entry(item: &Item) -> Value {
    let kind = match item.kind {
        Kind::Folder if item.name == FOLDER => "Folder",
        Kind::Folder => "CollectionFolder",
        Kind::Show => "Series",
        Kind::Season => "Season",
        Kind::Film => "Movie",
        Kind::Episode => "Episode",
        Kind::Artist => "MusicArtist",
        Kind::Album => "MusicAlbum",
        Kind::Song => "Audio",
        Kind::Book | Kind::Chapter => "AudioBook",
        Kind::Photo => "Photo",
        Kind::Video => "Video",
    };
    let mut json = json!({
        "Id": item.id, "ServerId": SERVER_ID, "Name": item.name, "Type": kind,
        "IsFolder": !item.kind.plays(),
        "UserData": {"PlaybackPositionTicks": ticks(item.position), "Played": item.is_seen,
                     "PlayCount": 0, "IsFavorite": false, "Key": item.id, "ItemId": item.id},
    });
    let mut add = |name: &str, value: Option<Value>| {
        if let Some(value) = value {
            json[name] = value;
        }
    };
    let folder = match item.name.as_str() {
        "Shows" => "tvshows",
        "Music" => "music",
        "Books" => "books",
        _ => "movies",
    };
    add(
        "CollectionType",
        (kind == "CollectionFolder").then(|| folder.into()),
    );
    add("ProductionYear", item.year.map(Into::into));
    add("SeriesName", item.show.as_deref().map(Into::into));
    add("Album", item.album.as_deref().map(Into::into));
    if matches!(item.kind, Kind::Album | Kind::Book) {
        add("AlbumArtist", item.artist.as_deref().map(Into::into));
    }
    let artists = item.artist.iter().filter(|_| item.kind == Kind::Song);
    let artists: Vec<_> = artists.flat_map(|names| names.split(", ")).collect();
    add("Artists", (item.kind == Kind::Song).then(|| artists.into()));
    if item.kind == Kind::Season {
        add("IndexNumber", item.season.map(Into::into));
    } else {
        add("ParentIndexNumber", item.season.map(Into::into));
        add("IndexNumber", item.episode.map(Into::into));
    }
    if let Some(art) = &item.art {
        let tag = Some(json!("5a3b"));
        match item.kind {
            _ if *art == item.id => add("ImageTags", Some(json!({"Primary": tag}))),
            Kind::Song => {
                add("AlbumId", Some(art.as_str().into()));
                add("AlbumPrimaryImageTag", tag);
            }
            _ => {
                add("SeriesId", Some(art.as_str().into()));
                add("SeriesPrimaryImageTag", tag);
            }
        }
    }
    if item.kind.plays() || item.kind == Kind::Book {
        add("RunTimeTicks", Some(ticks(item.length).into()));
        let is_song = matches!(item.kind, Kind::Song | Kind::Book);
        let medium = if is_song { "Audio" } else { "Video" };
        add("MediaType", Some(medium.into()));
    }
    json
}

/// A picture as a file, without packing anything. Its checksums are wrong. Player does not read them.
fn png(art: &Art) -> Vec<u8> {
    let [width, height] = art.size.map(u32::from);
    let rows = art.colors.chunks(3 * width as usize);
    let rows: Vec<u8> = rows.flat_map(|row| [&[0], row].concat()).collect();
    let mut data = vec![0x78, 0x01];
    let blocks = rows.chunks(0xffff).collect::<Vec<_>>();
    for (number, block) in blocks.iter().enumerate() {
        let length = block.len() as u16;
        data.push((number + 1 == blocks.len()).into());
        data.extend([length, !length].iter().flat_map(|half| half.to_le_bytes()));
        data.extend(*block);
    }
    data.extend([0; 4]);
    let head = [
        &width.to_be_bytes()[..],
        &height.to_be_bytes(),
        &[8, 2, 0, 0, 0],
    ]
    .concat();
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(b"IHDR", head), (b"IDAT", data), (b"IEND", Vec::new())] {
        file.extend((data.len() as u32).to_be_bytes());
        file.extend(kind);
        file.extend(data);
        file.extend([0; 4]);
    }
    file
}

fn segments(skips: &[Skip]) -> Answer {
    let one = |skip: &Skip| {
        let kind = match skip.part {
            Part::Intro => "Intro",
            Part::Recap => "Recap",
            Part::Credits => "Outro",
        };
        json!({"Type": kind, "StartTicks": ticks(skip.from), "EndTicks": ticks(skip.to)})
    };
    let items: Vec<_> = skips.iter().map(one).collect();
    Answer::Json(json!({"Items": items, "TotalRecordCount": items.len(), "StartIndex": 0}))
}

fn chapters(marks: &[Mark]) -> Value {
    let marks = marks.iter();
    let mark = |(at, name): &Mark| json!({"StartPositionTicks": ticks(*at), "Name": name});
    marks.map(mark).collect()
}

/// A file of a book, with its chapters.
fn book(file: &books::File) -> Value {
    let mut json = entry(&file.item);
    json["Chapters"] = chapters(&file.marks);
    if let Some((_, number)) = file.number {
        json["IndexNumber"] = number.into();
    }
    if let Some(heard) = &file.heard {
        json["UserData"]["LastPlayedDate"] = heard.as_str().into();
    }
    json
}

fn stream((index, stream): (u32, &Stream)) -> Value {
    let is_sound = stream.medium == Medium::Sound;
    let mut json = json!({
        "Type": if is_sound { "Audio" } else { "Subtitle" }, "Index": index,
        "Codec": stream.codec, "Language": stream.language,
        "IsDefault": index == 1 || stream.codec == DISC, "IsForced": false, "IsExternal": false,
    });
    if let Some(name) = stream.name {
        json["Title"] = name.into();
    }
    if is_sound {
        json["Channels"] = stream.channels.into();
        json["SampleRate"] = 48000.into();
    } else {
        json["IsTextSubtitleStream"] = (stream.codec != DISC).into();
        json["SupportsExternalStream"] = true.into();
    }
    json
}

/// The next question, or nothing if the client has left. `data` keeps what came too early.
fn read(stream: &mut TcpStream, data: &mut Vec<u8>) -> Result<Option<Question>> {
    let bad = || std::io::Error::from(ErrorKind::InvalidData);
    let mut more = |data: &mut Vec<u8>| -> Result<bool> {
        let mut piece = [0; 4096];
        let count = stream.read(&mut piece)?;
        data.extend_from_slice(&piece[..count]);
        Ok(count > 0)
    };
    loop {
        let mut headers = [EMPTY_HEADER; 32];
        let mut request = Request::new(&mut headers);
        if let Status::Complete(head) = request.parse(data).map_err(|_| bad())? {
            let header = |name: &str| {
                let mut headers = request.headers.iter();
                let header = headers.find(|header| header.name.eq_ignore_ascii_case(name))?;
                std::str::from_utf8(header.value).ok()
            };
            let length = header("Content-Length").map_or(Ok(0), str::parse::<usize>);
            let length = length.map_err(|_| bad())?;
            let (path, values) = request
                .path
                .unwrap_or("/")
                .split_once('?')
                .unwrap_or((request.path.unwrap_or("/"), ""));
            let values = values.split('&').filter_map(|pair| pair.split_once('='));
            let range = header("Range").and_then(|range| {
                let (first, last) = range.strip_prefix("bytes=")?.split_once('-')?;
                Some((first.parse().ok()?, last.parse().ok()))
            });
            let mut question = Question {
                method: request.method.unwrap_or_default().into(),
                path: path
                    .to_lowercase()
                    .split('/')
                    .skip(1)
                    .map(Into::into)
                    .collect(),
                values: values
                    .map(|(name, value)| (name.to_lowercase(), plain(value)))
                    .collect(),
                has_key: header("Authorization")
                    .is_some_and(|value| value.contains(&format!("Token=\"{KEY}\""))),
                range,
                body: Value::Null,
                stays: request.version == Some(1),
            };
            while data.len() < head + length {
                if length > LONGEST_REQUEST || !more(data)? {
                    return Err(bad());
                }
            }
            question.body = serde_json::from_slice(&data[head..head + length]).unwrap_or_default();
            data.drain(..head + length);
            return Ok(Some(question));
        }
        if data.len() > LONGEST_REQUEST {
            return Err(bad());
        }
        if !more(data)? {
            return Ok(None);
        }
    }
}

/// A value without the signs that an address needs.
fn plain(value: &str) -> String {
    let mut bytes = value.bytes();
    let mut plain = Vec::new();
    while let Some(byte) = bytes.next() {
        plain.push(match byte {
            b'+' => b' ',
            b'%' => {
                let digits = [bytes.next(), bytes.next()].map(Option::unwrap_or_default);
                let digits = std::str::from_utf8(&digits).unwrap_or_default();
                u8::from_str_radix(digits, 16).unwrap_or(b'?')
            }
            byte => byte,
        });
    }
    String::from_utf8_lossy(&plain).into()
}

fn send(stream: &mut TcpStream, question: &Question, answer: Answer) -> Result<()> {
    let mut head = |status: &str, more: &str| {
        let last = if question.stays {
            ""
        } else {
            "Connection: close\r\n"
        };
        write!(
            stream,
            "HTTP/1.1 {status}\r\nServer: Kestrel\r\n{more}{last}\r\n"
        )
    };
    match answer {
        Answer::Done => head("204 No Content", ""),
        Answer::Refused(status) => head(&format!("{status} Refused"), "Content-Length: 0\r\n"),
        Answer::Json(value) => {
            let kind = "Content-Type: application/json; charset=utf-8\r\n";
            head("200 OK", &(kind.to_owned() + pieces(question)))?;
            send_all(stream, question, &mut value.to_string().as_bytes())
        }
        Answer::Text(text) => {
            head("200 OK", &format!("Content-Length: {}\r\n", text.len()))?;
            stream.write_all(text.as_bytes())
        }
        Answer::File(path) => {
            let Ok(mut file) = File::open(path) else {
                return head("404 Refused", "Content-Length: 0\r\n");
            };
            let all = file.metadata()?.len();
            let (first, last) = question.range.unwrap_or((0, None));
            let end = last.map_or(all, |last| all.min(last.saturating_add(1)));
            if question.range.is_some() && first >= end {
                let all = format!("Content-Range: bytes */{all}\r\nContent-Length: 0\r\n");
                return head("416 Range Not Satisfiable", &all);
            }
            let length = end - first;
            let mut fields = format!("Accept-Ranges: bytes\r\nContent-Length: {length}\r\n");
            let status = match question.range {
                Some(_) => {
                    fields += &format!("Content-Range: bytes {first}-{}/{all}\r\n", end - 1);
                    "206 Partial Content"
                }
                None => "200 OK",
            };
            head(status, &fields)?;
            file.seek(SeekFrom::Start(first))?;
            std::io::copy(&mut file.take(length), stream).map(drop)
        }
        Answer::Running(path) => {
            let Ok(mut file) = File::open(path) else {
                return head("404 Refused", "Content-Length: 0\r\n");
            };
            head("200 OK", pieces(question))?;
            send_all(stream, question, &mut file)
        }
        Answer::Picture(data) => {
            head("200 OK", &format!("Content-Length: {}\r\n", data.len()))?;
            stream.write_all(&data)
        }
        Answer::Sound(data) => {
            head("200 OK", pieces(question))?;
            send_all(stream, question, &mut &data[..])
        }
    }
}

fn pieces(question: &Question) -> &'static str {
    match question.stays {
        true => "Transfer-Encoding: chunked\r\n",
        false => "",
    }
}

/// Data of an unknown length: in chunks, or up to the end of an old connection.
fn send_all(stream: &mut TcpStream, question: &Question, data: &mut impl Read) -> Result<()> {
    let mut piece = [0; 4000];
    loop {
        let count = data.read(&mut piece)?;
        if question.stays {
            write!(stream, "{count:x}\r\n")?;
        }
        stream.write_all(&piece[..count])?;
        if question.stays {
            stream.write_all(b"\r\n")?;
        }
        if count == 0 {
            return Ok(());
        }
    }
}
