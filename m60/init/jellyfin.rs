// SPDX-License-Identifier: GPL-2.0-or-later
//! First Jellyfin integration for the isolated, generated library only.
//! No configurable address, discovery, persistent credential or host network.
pub mod control;
mod formats;
mod hls;
mod wire;

use formats::profile;
use wire::Request;

use crate::{
    Event, Result, avc, avi, captions, media,
    player::Source,
    tv::{Film, JELLYFIN, Page, Tv},
    uio::Device,
};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

const OFFLINE: &str = "The private library did not respond.";
const BAD_REPLY: &str = "Could not read the server response.";
const UNSUPPORTED: &str = "This film needs a different video or audio format.";
const EXPIRED: &str = "The sign-in code expired.";
const STOPPED: &str = "/Sessions/Playing/Stopped";
const CANCELLED: &str = "Cancelled";
const AUTH: &str =
    r#"MediaBrowser Client="Lumo TV", Device="Virtual M60", DeviceId="lumo-tv", Version="0.1""#;

pub enum Reply {
    Code(String),
    Titles(Vec<Film>),
    Movie(Box<Source>, Option<&'static str>, Option<[u16; 2]>),
    Segment(usize),
}

// Only the window's generated non-admin viewer is accepted. Keep this
// out of Tv, which is cloned for UI comparison and playback updates.
pub struct Login(zeroize::Zeroizing<String>);

impl Login {
    pub fn new(mut body: Value) -> Option<Self> {
        let Value::String(pw) = body.get_mut("Pw")?.take() else {
            return None;
        };
        let pw = zeroize::Zeroizing::new(pw);
        (body["Username"] == "Guest" && pw.len() == 40 && pw.bytes().all(|b| b.is_ascii_hexdigit()))
            .then_some(Self(pw))
    }
}

enum Task {
    Open,
    Login(Login),
    Play(usize, bool),
    Fetch(usize),
    Listen(u32),
    Report(&'static str, Value),
    Discard,
    SignOut,
}

pub struct Worker {
    revision: Arc<AtomicU32>,
    listener: Arc<AtomicU32>,
    work: mpsc::Sender<(u32, Task)>,
    reported: u64,
}

impl Worker {
    pub fn start(events: SyncSender<Event>) -> Option<Self> {
        // The launcher sets this flag only with the isolated library attached.
        let control = Device::open("virtual-media").ok()?.map(0, 4096).ok()?;
        if control.word(16) != u32::from_le_bytes(*b"JFLB") {
            return None;
        }
        let (work, queue) = mpsc::channel();
        let revision = Arc::new(AtomicU32::new(0));
        let current = Arc::clone(&revision);
        let listener = Arc::new(AtomicU32::new(0));
        let active = Arc::clone(&listener);
        thread::spawn(move || {
            let mut client = Client {
                player: formats::Player(crate::uhd::limit()),
                ..Client::default()
            };
            while let Ok((id, task)) = queue.recv() {
                let request = Request {
                    id,
                    current: Some(&current),
                    events: &events,
                };
                let result = match task {
                    Task::Listen(ticket) => {
                        let link = Request {
                            id: ticket,
                            current: Some(&active),
                            ..request
                        };
                        client.listen(&link, &active);
                        continue;
                    }
                    Task::Report(path, payload) => {
                        // A stop must reach the server before a subsequent
                        // resume query even if Home or HDMI is already visible.
                        let stopped = path == STOPPED;
                        let report = Request {
                            current: if stopped { None } else { request.current },
                            ..request
                        };
                        if report.active()
                            && let Err(reason) = client.report(&report, path, payload)
                        {
                            println!("LUMO Jellyfin progress unavailable {path} {reason}");
                        }
                        if stopped {
                            client.playing = None;
                        }
                        continue;
                    }
                    Task::Discard => {
                        client.playing = None;
                        continue;
                    }
                    Task::SignOut => {
                        let old = std::mem::take(&mut client);
                        client.player = old.player;
                        if !old.token.is_empty() {
                            let logout = Request {
                                current: None,
                                ..request
                            };
                            let _ =
                                logout.http(&old.token, "/Sessions/Logout", Some(json!({})), 1024);
                        }
                        continue;
                    }
                    _ if !request.active() => continue,
                    Task::Open => client.library(&request),
                    Task::Login(login) => client.password(&request, login),
                    Task::Play(row, lower) => client.movie(&request, row, lower),
                    Task::Fetch(n) => client.fetch(&request, n),
                };
                if request.active() && events.send(Event::Jellyfin(id, result)).is_err() {
                    break;
                }
            }
        });
        Some(Self {
            revision,
            listener,
            work,
            reported: 0,
        })
    }

    pub fn login(&self, tv: &mut Tv, login: Login) {
        if tv.page != Page::Authorizing {
            return;
        }
        let id = self
            .revision
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        if self.work.send((id, Task::Login(login))).is_err() {
            fail(tv, OFFLINE);
        }
    }

    pub fn listening(&self, ticket: u32) -> bool {
        self.listener.load(Ordering::Relaxed) == ticket
    }

    pub fn playback(&mut self, tv: &Tv, last: &Tv, position: Duration, seek: bool) {
        let was = last.in_player() && last.focus == JELLYFIN;
        let playing = tv.in_player() && tv.focus == JELLYFIN;
        let path = match (was, playing) {
            (true, false) => STOPPED,
            (false, true) => "/Sessions/Playing",
            (true, true)
                if seek
                    || last.page != tv.page
                    || self.reported != position.as_secs()
                    || last.muted != tv.muted
                    || last.alternate_audio() != tv.alternate_audio()
                    || last.captions != tv.captions =>
            {
                "/Sessions/Playing/Progress"
            }
            _ => return,
        };
        self.reported = position.as_secs();
        let index = tv
            .library
            .as_ref()
            .and_then(|lib| lib.subtitle)
            .filter(|_| tv.captions != captions::Size::Off)
            .map_or(-1, i32::from);
        let mut payload = json!({
            "SubtitleStreamIndex":index,
            "PositionTicks": position.as_micros() as u64 * 10,
            "CanSeek":true, "PlayMethod":"DirectPlay", "IsPaused":tv.page == Page::Paused,
            "VolumeLevel":tv.volume, "IsMuted":tv.muted
        });
        let source = if playing { tv } else { last };
        if let Some(tracks) = source.audio_pair() {
            payload["AudioStreamIndex"] = json!(tracks[usize::from(source.alternate_audio())]);
        }
        let _ = self.work.send((
            self.revision.load(Ordering::Relaxed),
            Task::Report(path, payload),
        ));
    }

    // The UI thread never waits for the server. Leaving the page invalidates
    // queued and in-flight replies, including a late successful download.
    pub fn transition(&self, tv: &mut Tv, last: &Tv) {
        let removed = last.apps.version != 0 && tv.apps.version == 0;
        if tv.page == last.page && !removed {
            return;
        }
        if tv.receiving() != last.receiving() {
            let ticket = self
                .listener
                .fetch_add(1, Ordering::Relaxed)
                .wrapping_add(1);
            if tv.receiving() {
                let _ = self
                    .work
                    .send((self.revision.load(Ordering::Relaxed), Task::Listen(ticket)));
            }
        }
        let Some(lib) = tv.library.as_mut() else {
            return;
        };
        lib.code = None;
        let task = if removed
            || tv.page == Page::Setup
            || (lib.titles.is_empty()
                && last.library.as_ref().is_some_and(|l| !l.titles.is_empty()))
        {
            *lib = Default::default();
            Task::SignOut
        } else if matches!(last.page, Page::SignIn | Page::Authorizing) && tv.page != Page::Library
        {
            // Cancel a pending Quick Connect poll when switching methods.
            // Discard any late token before a new sign-in starts.
            Task::SignOut
        } else if tv.page == Page::SignIn
            || (tv.page == Page::Library
                && (last.in_player() || matches!(last.page, Page::Home | Page::Opening)))
        {
            Task::Open
        } else if tv.page == Page::Download {
            Task::Play(
                lib.row,
                lib.prefer_720
                    && lib
                        .titles
                        .get(lib.row)
                        .is_some_and(|film| film.has_720p_option),
            )
        } else if last.page == Page::Download && !tv.in_player() {
            Task::Discard
        } else {
            if matches!(last.page, Page::SignIn | Page::Authorizing | Page::Download)
                || (last.in_player() && !tv.in_player())
            {
                self.revision.fetch_add(1, Ordering::Relaxed);
            }
            return;
        };
        let id = self
            .revision
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        if self.work.send((id, task)).is_err() {
            fail(tv, OFFLINE);
        }
    }

    pub fn fetch(&self, second: usize) -> Result<()> {
        self.work
            .send((self.revision.load(Ordering::Relaxed), Task::Fetch(second)))
            .map_err(|_| OFFLINE)
    }

    pub fn receive(
        &self,
        tv: &mut Tv,
        id: u32,
        reply: Result<Reply>,
        player: Option<&mut crate::player::Player>,
    ) -> Option<Box<Source>> {
        if id != self.revision.load(Ordering::Relaxed) {
            return None;
        }
        // Refresh history after a stop without blocking navigation. A
        // delivery failure leaves the cached titles and sign-out usable.
        if tv.page == Page::Library {
            if let Ok(Reply::Titles(titles)) = reply {
                let lib = tv.library.as_mut()?;
                lib.row = lib.row.min(titles.len());
                lib.titles = titles;
            }
            return None;
        }
        if !matches!(tv.page, Page::SignIn | Page::Authorizing | Page::Download)
            && !(tv.in_player() && tv.focus == JELLYFIN)
        {
            return None;
        }
        let lib = tv.library.as_mut()?;
        match reply {
            Ok(Reply::Code(code)) if tv.page == Page::SignIn => lib.code = Some(code),
            Err(_) if tv.page == Page::Authorizing => {
                lib.problem = Some("Sign-in failed. Check the lab account or try Quick Connect.");
                tv.page = Page::Manual;
            }
            Ok(Reply::Titles(titles)) if matches!(tv.page, Page::SignIn | Page::Authorizing) => {
                lib.problem = None;
                lib.row = 0;
                lib.titles = titles;
                tv.page = Page::Library;
            }
            Ok(Reply::Movie(data, note, audio)) if tv.page == Page::Download => {
                lib.audio_pair = audio;
                lib.selection_note = note;
                if let Some(reason) = note {
                    println!("LUMO Jellyfin other copy {reason}");
                }
                lib.subtitle = data.captions.as_ref().and_then(|track| track.index);
                if tv.conversion() {
                    println!("LUMO Jellyfin converted HLS");
                } else {
                    println!("LUMO Jellyfin Direct Play {} bytes", data.video.bytes);
                }
                tv.page = Page::Player;
                return Some(data);
            }
            Ok(Reply::Segment(index)) => player?.delivered(index),
            Err(reason) => fail(tv, reason),
            _ => fail(tv, BAD_REPLY),
        }
        None
    }
}

pub fn fail(tv: &mut Tv, reason: &'static str) {
    if let Some(lib) = tv.library.as_mut() {
        lib.problem = Some(reason);
        lib.code = None;
        tv.page = Page::LibraryError;
    }
}

// Jellyfin keeps progress by source and may clear an alternate copy
// when a version has been watched. Use the latest surviving checkpoint,
// including a deliberate rewind. Completion clears every checkpoint.
fn resume_point(history: &[Value], timeline: media::Timeline) -> Duration {
    history
        .iter()
        .filter_map(|data| {
            let point = Duration::from_micros(data["PlaybackPositionTicks"].as_u64()? / 10);
            if point.is_zero() || point >= timeline.duration() {
                return None;
            }
            // The pinned server uses UTC ISO dates. Remove Z so an exact
            // second sorts before any fractional part of that second.
            let date = data["LastPlayedDate"]
                .as_str()
                .unwrap_or("")
                .trim_end_matches('Z');
            Some((date, point))
        })
        .max_by_key(|&(date, _)| date)
        .map_or(Duration::ZERO, |(_, point)| point)
}

fn identifier(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|s| {
            !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        })
        .ok_or(BAD_REPLY)
}

#[derive(Default)]
struct Client {
    player: formats::Player,
    token: String,
    user: String,
    movies: Vec<String>,
    conversions: Vec<Option<String>>,
    playing: Option<Playback>,
}

struct Playback {
    item: String,
    source: String,
    session: String,
    path: String,
    stream: Option<hls::Stream>,
    video: Box<media::Video>,
    decoder: Option<avc::Decoder>,
}

impl Client {
    fn listen(&self, link: &Request, active: &Arc<AtomicU32>) {
        if self.token.is_empty() || !link.active() {
            return;
        }
        let capabilities = json!({
            "PlayableMediaTypes":["Video"],"SupportsMediaControl":true,
            "SupportsPersistentIdentifier":false,"SupportedCommands":[],
            "DeviceProfile":self.player.profile(&self.user)["DeviceProfile"]
        });
        if link
            .http(
                &self.token,
                "/Sessions/Capabilities/Full",
                Some(capabilities),
                1024,
            )
            .is_ok()
        {
            control::Listener {
                ticket: link.id,
                active: Arc::clone(active),
                events: link.events.clone(),
                viewer: self.user.clone(),
                movies: self.movies.clone(),
            }
            .start(self.token.clone());
        }
    }

    fn sign_in(&mut self, req: &Request) -> Result<()> {
        let prompt = req.json("", "/QuickConnect/Initiate", Some(json!({})))?;
        let secret = identifier(&prompt["Secret"])?;
        let code = prompt["Code"]
            .as_str()
            .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_digit()))
            .ok_or(BAD_REPLY)?;
        req.events
            .send(Event::Jellyfin(req.id, Ok(Reply::Code(code.to_owned()))))
            .map_err(|_| CANCELLED)?;
        let end = Instant::now() + Duration::from_secs(90);
        let poll = format!("/QuickConnect/Connect?secret={secret}");
        loop {
            for _ in 0..10 {
                if !req.active() {
                    return Err(CANCELLED);
                }
                thread::sleep(Duration::from_millis(100));
            }
            if Instant::now() >= end {
                return Err(EXPIRED);
            }
            if req.json("", &poll, None)?["Authenticated"] == true {
                break;
            }
        }
        let login = req.json(
            "",
            "/Users/AuthenticateWithQuickConnect",
            Some(json!({"Secret":secret})),
        )?;
        self.accept(login)
    }

    fn password(&mut self, req: &Request, login: Login) -> Result<Reply> {
        let signed_in = req.json(
            "",
            "/Users/AuthenticateByName",
            Some(json!({"Username":"Guest","Pw":login.0.as_str()})),
        )?;
        drop(login);
        self.accept(signed_in)?;
        self.library(req)
    }

    fn accept(&mut self, login: Value) -> Result<()> {
        if login["User"]["Policy"]["IsAdministrator"] != false {
            return Err(BAD_REPLY);
        }
        self.user = identifier(&login["User"]["Id"])?.to_owned();
        self.token = identifier(&login["AccessToken"])?.to_owned();
        Ok(())
    }

    fn library(&mut self, req: &Request) -> Result<Reply> {
        if self.token.is_empty() {
            self.sign_in(req)?;
        }
        let path = format!(
            "/Items?userId={}&recursive=true&includeItemTypes=Movie&fields=MediaSources,MediaStreams&sortBy=SortName&limit=3",
            self.user
        );
        let list = req.json(&self.token, &path, None)?;
        let items = list["Items"]
            .as_array()
            .filter(|a| !a.is_empty() && a.len() <= 3)
            .ok_or(BAD_REPLY)?;
        let mut titles = Vec::new();
        let mut movies = Vec::new();
        let mut conversions = Vec::new();
        for item in items {
            let name = item["Name"]
                .as_str()
                .filter(|name| {
                    !name.is_empty()
                        && name.len() <= 16
                        && name.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
                })
                .ok_or(BAD_REPLY)?;
            movies.push(identifier(&item["Id"])?.to_owned());
            // The listing precedes negotiation. Use file properties to
            // display progress, then re-negotiate on every Play command.
            let sources = item["MediaSources"].as_array().ok_or(BAD_REPLY)?;
            let direct = self.player.best(sources.iter());
            let main = direct
                .or_else(|| hls::candidate(sources))
                .ok_or(UNSUPPORTED)?;
            let timeline = formats::timeline(main).ok_or(BAD_REPLY)?;
            let conversion = direct.is_none();
            let (resume, has_720p_option) = if conversion {
                conversions.push(Some(identifier(&main["Id"])?.to_owned()));
                (resume_point(&[self.progress(req, main)?], timeline), false)
            } else {
                conversions.push(None);
                self.history(req, sources, timeline)?
            };
            titles.push(Film {
                name: name.to_owned(),
                resume,
                timeline,
                has_720p_option,
                hdr: !conversion && formats::height(main) == 2160,
                conversion,
            });
        }
        self.movies = movies;
        self.conversions = conversions;
        Ok(Reply::Titles(titles))
    }

    fn history(
        &self,
        req: &Request,
        sources: &[Value],
        timeline: media::Timeline,
    ) -> Result<(Duration, bool)> {
        let matching = sources
            .iter()
            .filter(|s| formats::timeline(s) == Some(timeline));
        let main = self.player.best(matching.clone()).ok_or(UNSUPPORTED)?;
        let primary = self.progress(req, main)?;
        // Only the two validated, equal-duration encodes of the same
        // short in this private library share a playback timeline.
        if formats::height(main) == 1080
            && let Some(smaller) = self
                .player
                .best(matching.filter(|s| formats::height(s) == 720))
        {
            let alternate = self.progress(req, smaller)?;
            return Ok((resume_point(&[primary, alternate], timeline), true));
        }
        Ok((resume_point(&[primary], timeline), false))
    }

    fn progress(&self, req: &Request, source: &Value) -> Result<Value> {
        let id = identifier(&source["Id"])?;
        let path = format!("/UserItems/{id}/UserData?userId={}", self.user);
        req.json(&self.token, &path, None)
    }

    fn subtitles(
        &self,
        req: &Request,
        item: &str,
        id: &str,
        source: &Value,
    ) -> Option<captions::Track> {
        let stream = source["MediaStreams"].as_array()?.iter().find(|s| {
            s["Type"] == "Subtitle"
                && s["Codec"] == "subrip"
                && s["Language"] == "eng"
                && s["IsExternal"] == true
                && s["DeliveryMethod"] == "External"
        })?;
        let index = u16::try_from(stream["Index"].as_u64()?).ok()?;
        let path = format!("/Videos/{item}/{id}/Subtitles/{index}/Stream.srt");
        let data = req.http(&self.token, &path, None, captions::LIMIT).ok()?;
        captions::Track::parse(&data, Some(index), formats::timeline(source)?)
    }

    fn movie(&mut self, req: &Request, row: usize, lower: bool) -> Result<Reply> {
        let item = self.movies.get(row).ok_or(BAD_REPLY)?;
        let path = format!("/Items/{item}/PlaybackInfo?userId={}", self.user);
        let conversion = self.conversions.get(row).ok_or(BAD_REPLY)?.as_deref();
        let converting = conversion.is_some();
        let request = match conversion {
            Some(id) => hls::profile(&self.user, id),
            None => self.player.profile(&self.user),
        };
        let response = req.json(&self.token, &path, Some(request))?;
        let sources = response["MediaSources"].as_array().ok_or(BAD_REPLY)?;
        let source = if let Some(id) = conversion {
            hls::candidate(sources)
                .filter(|s| s["Id"] == id)
                .ok_or(UNSUPPORTED)?
        } else {
            self.player.choose(sources, lower)?
        };
        if sources.len() > 1 {
            println!("LUMO Jellyfin selected from {} versions", sources.len());
        }
        let id = identifier(&source["Id"])?;
        let timeline = formats::timeline(source).ok_or(BAD_REPLY)?;
        let resume = if converting {
            resume_point(&[self.progress(req, source)?], timeline)
        } else {
            self.history(req, sources, timeline)?.0
        };
        let captions = self.subtitles(req, item, id, source);
        let path = format!("/Videos/{item}/stream?static=true&mediaSourceId={id}");
        let bytes = source["Size"].as_u64().ok_or(BAD_REPLY)?;
        let audio_pair = if converting {
            None
        } else {
            formats::audio_pair(source)
        };
        let mut stream = None;
        let (video, decoder) = if converting {
            stream = Some(hls::Stream::open(req, &self.token, item, source)?);
            (
                media::Video {
                    bytes: 0,
                    timeline,
                    encoding: media::Encoding::Mp4(avc::Resolution::Hd),
                    pages: media::Pages::streaming(),
                },
                Some(avc::Decoder::fragments()?),
            )
        } else if source["Container"] == "mp4" {
            let size = match formats::height(source) {
                2160 => avc::Resolution::Uhd,
                1080 => avc::Resolution::FullHd,
                720 => avc::Resolution::Hd,
                _ => return Err(UNSUPPORTED),
            };
            let decoder = avc::Decoder::open(size, bytes, timeline, audio_pair.is_some())?;
            if size == avc::Resolution::Uhd {
                println!("LUMO Jellyfin HEVC 2160p HDR10 AAC");
            } else {
                println!("LUMO Jellyfin H264 {}p AAC", size.dimensions().1);
            }
            let encoding = media::Encoding::Mp4(size);
            (
                media::Video {
                    bytes,
                    timeline,
                    encoding,
                    pages: if size == avc::Resolution::Uhd {
                        media::Pages::compressed()
                    } else {
                        media::Pages::streaming()
                    },
                },
                Some(decoder),
            )
        } else {
            if bytes <= (avi::HEADER + avi::INDEX) as u64 {
                return Err(UNSUPPORTED);
            }
            let head = req.range(&self.token, &path, bytes, 0..avi::HEADER as u64)?;
            let tail = req.range(&self.token, &path, bytes, bytes - avi::INDEX as u64..bytes)?;
            (
                avi::layout(
                    &head,
                    &tail,
                    usize::try_from(bytes).map_err(|_| UNSUPPORTED)?,
                )?,
                None,
            )
        };
        self.playing = Some(Playback {
            item: item.clone(),
            source: id.to_owned(),
            session: identifier(&response["PlaySessionId"])?.to_owned(),
            path,
            stream,
            video: Box::new(video.clone()),
            decoder,
        });
        let first = resume.as_secs() as usize;
        // A second of H.264 decoding can be close to a second of wall
        // time on a fresh virtual ARM. Fill an extra page before starting
        // the clocks. The rest of the film still streams as it plays.
        let count = if !matches!(video.encoding, media::Encoding::Rle(_)) {
            2
        } else {
            1
        };
        for second in first..(first + count).min(timeline.seconds()) {
            if let Err(reason) = self.fetch(req, second) {
                self.playing = None;
                return Err(reason);
            }
        }
        let movie = Source {
            video,
            resume,
            captions,
        };
        Ok(Reply::Movie(
            Box::new(movie),
            if converting {
                Some(hls::REASON)
            } else {
                self.player.note(source, sources)
            },
            audio_pair,
        ))
    }

    fn fetch(&mut self, req: &Request, second: usize) -> Result<Reply> {
        let playback = self.playing.as_mut().ok_or(BAD_REPLY)?;
        let video = &playback.video;
        if let Some(decoder) = &mut playback.decoder {
            let part = decoder.page(
                second,
                video.pages.recycle(second).unwrap_or_default(),
                || req.active(),
                |span| match &mut playback.stream {
                    Some(stream) => stream.read(req, &self.token, span),
                    None => req.range(&self.token, &playback.path, video.bytes, span),
                },
            )?;
            if !req.active() {
                return Err(CANCELLED);
            }
            video.pages.put(second, part)?;
            return Ok(Reply::Segment(second));
        }
        let span = video.span(second)?;
        let data = req.range(
            &self.token,
            &playback.path,
            video.bytes,
            span.start as u64..span.end as u64,
        )?;
        if !req.active() {
            return Err(CANCELLED);
        }
        video.supply(second, &data)?;
        println!("LUMO Jellyfin range {} {}", second, data.len());
        Ok(Reply::Segment(second))
    }

    fn report(&self, req: &Request, path: &str, mut payload: Value) -> Result<()> {
        let playback = self.playing.as_ref().ok_or(BAD_REPLY)?;
        if playback.stream.is_some() {
            payload["PlayMethod"] = json!("Transcode");
        }
        payload["ItemId"] = json!(playback.item);
        payload["MediaSourceId"] = json!(playback.source);
        payload["PlaySessionId"] = json!(playback.session);
        req.http(&self.token, path, Some(payload), 1024)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tv::{Key, Library, Link};

    #[test]
    fn quality_changes_keep_rewinds_and_respect_completion() {
        let old =
            json!({"PlaybackPositionTicks": 40_000_000, "LastPlayedDate": "2026-12-19T10:30:00Z"});
        let rewind = json!({"PlaybackPositionTicks": 20_000_000, "LastPlayedDate": "2026-12-19T10:30:00.4Z"});
        let reset = json!({"PlaybackPositionTicks": 0, "Played": true});
        let invalid =
            json!({"PlaybackPositionTicks": 99_000_000, "LastPlayedDate": "2026-12-19T10:30:02Z"});
        for history in [
            [old.clone(), rewind.clone()],
            [rewind.clone(), old],
            [rewind.clone(), reset.clone()],
            [invalid.clone(), rewind],
        ] {
            assert_eq!(
                resume_point(&history, media::Timeline::CLIP),
                Duration::from_secs(2)
            );
        }
        assert_eq!(
            resume_point(&[reset.clone(), reset], media::Timeline::CLIP),
            Duration::ZERO
        );
        assert_eq!(
            resume_point(&[invalid, Value::Null], media::Timeline::CLIP),
            Duration::ZERO
        );
    }

    #[test]
    fn late_movie_and_login_cannot_replace_a_new_screen() {
        let (work, _rx) = mpsc::channel();
        let worker = Worker {
            work,
            revision: Arc::new(AtomicU32::new(1)),
            listener: Arc::new(AtomicU32::new(0)),
            reported: 0,
        };
        let mut tv = Tv {
            paired: Some(Link::Wifi),
            library: Some(Library::default()),
            page: Page::SignIn,
            focus: JELLYFIN,
            ..Tv::default()
        };
        let now = Instant::now();
        let last = tv.clone();
        tv.key(Key::Back, now);
        worker.transition(&mut tv, &last);
        let last = tv.clone();
        // The package's connect request reopens the native login.
        tv.open_library();
        worker.transition(&mut tv, &last);
        worker.receive(
            &mut tv,
            1,
            Ok(Reply::Titles(vec![Film {
                name: "Old".into(),
                resume: Duration::ZERO,
                has_720p_option: false,
                hdr: false,
                conversion: false,
                timeline: media::Timeline::CLIP,
            }])),
            None,
        );
        assert_eq!(tv.page, Page::SignIn);
        assert!(tv.library.as_ref().unwrap().titles.is_empty());
        worker.receive(
            &mut tv,
            3,
            Ok(Reply::Titles(vec![Film {
                name: "Blue Hour".into(),
                resume: Duration::ZERO,
                has_720p_option: false,
                hdr: false,
                conversion: false,
                timeline: media::Timeline::CLIP,
            }])),
            None,
        );
        assert_eq!(tv.page, Page::Library);
        let last = tv.clone();
        // A verified play request begins a fresh delivery.
        tv.page = Page::Download;
        worker.transition(&mut tv, &last);
        let last = tv.clone();
        tv.key(Key::Source(4), now);
        worker.transition(&mut tv, &last);
        assert!(
            worker
                .receive(&mut tv, 4, Ok(Reply::Segment(3)), None)
                .is_none()
        );
        assert_eq!(tv.page, Page::Input);
        assert_eq!(tv.selected, 4);
    }
}
