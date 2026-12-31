// SPDX-License-Identifier: GPL-2.0-or-later
//! Keep the selected item, source and play session together until stop.
//! A film or song can be the original file or a stream that the server makes.
//! A new picture of a film in 4K stays that large if the server can do it and is
//! fast enough, see `Pace`. `profile` has the requests, with the bounds for each kind.
//! A film on its side is never a mere copy in another container, which would
//! lose the note about that.
use super::profile::{LIMIT, Made};
use super::*;
use crate::audio::Music;
use crate::library::Picture;

const UNAVAILABLE: &str = "The server cannot send this film in a supported format.";
const NO_SONG: &str = "The server cannot send this song in a supported format.";
/// The two addresses at which the server makes something.
const FILM: [&str; 2] = ["/videos/", "/stream.mkv"];
const SONG: [&str; 2] = ["/audio/", "/stream.aac"];
/// Jellyfin 12.4 begins no later than this before the end, whatever place somebody asks for.
const TAIL: Duration = Duration::from_secs(5);
/// So long may a server take to begin in 4K. Then there is time left to ask for 1080p.
const BEGIN: Duration = Duration::from_secs(5);

pub(super) struct Playing {
    item: String,
    source: String,
    session: String,
    sound: Option<u32>,
    method: &'static str,
    /// Where to end the encoder of a picture in 4K.
    encoder: Option<String>,
}

/// At this rate nobody hears a difference, also not to a file in AAC, which the server converts too.
const MUSIC: u32 = 320_000;
/// The server keeps all of a file while it makes it. For a book of twenty hours that is a gigabyte at
/// this rate, which is plenty for a voice.
const SPEECH: u32 = 128_000;

fn music_file(source: &Value) -> Option<Music> {
    let mut tracks = source["MediaStreams"]
        .as_array()?
        .iter()
        .filter(|s| s["Type"] == "Audio" && s["IsExternal"] != true);
    let track = tracks.next()?;
    if tracks.next().is_some()
        || track["Channels"].as_u64().is_some_and(|n| n > 2)
        || track["SampleRate"].as_u64().is_some_and(|n| n > 96_000)
    {
        return None;
    }
    let codec = track["Codec"].as_str()?;
    source["Container"]
        .as_str()?
        .split(',')
        .find_map(|format| match (format, codec) {
            ("mp3", "mp3") => Some(Music::Mp3),
            ("flac", "flac") => Some(Music::Flac),
            ("opus" | "ogg" | "oga", "opus") => Some(Music::Opus),
            ("m4a" | "mp4", "aac") => Some(Music::M4a),
            ("aac" | "adts", "aac") => Some(Music::Adts),
            _ => None,
        })
}

/// Jellyfin includes a token in some same-server URLs. Authentication
/// is already in the header. Never forward a second key or an absolute
/// URL. Keep a film's source timestamps even when the first keyframe is
/// early.
fn address(url: &str, item: &str, from: Duration, form: [&str; 2]) -> Result<String> {
    let (path, fields) = url.split_once('?').ok_or(BAD)?;
    let [folder, file] = form;
    // This API writes the same item as compact hex in its lists
    // and as a hyphenated UUID in a Matroska delivery path.
    let lower = path.to_ascii_lowercase();
    let Some((_, selected)) = lower.strip_suffix(file).and_then(|p| p.rsplit_once(folder)) else {
        return Err(UNAVAILABLE);
    };
    let guid = selected.len() == 36
        && selected.bytes().enumerate().all(|(n, b)| {
            if matches!(n, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        });
    if !path.starts_with('/')
        || path.starts_with("//")
        || (selected != item && !(guid && selected.replace('-', "") == item))
    {
        return Err(UNAVAILABLE);
    }
    let copy = if form == FILM {
        "CopyTimestamps=true&"
    } else {
        ""
    };
    let mut path = format!("{path}?{copy}StartTimeTicks={}", ticks(from));
    for pair in fields.split('&').filter(|p| !p.is_empty()) {
        let (name, _) = pair.split_once('=').ok_or(BAD)?;
        if !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err(BAD);
        }
        if !matches!(
            name.to_ascii_lowercase().as_str(),
            "apikey" | "api_key" | "copytimestamps" | "starttimeticks"
        ) {
            path.push('&');
            path.push_str(pair);
        }
    }
    Ok(path)
}

/// Where the server ends what it makes for this session. The device is the one in its own address.
fn encoder(path: &str, session: &str) -> Option<String> {
    let (_, fields) = path.split_once('?')?;
    let device = fields.split('&').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        name.eq_ignore_ascii_case("deviceid").then_some(value)
    })?;
    Some(format!(
        "/Videos/ActiveEncodings?deviceId={device}&playSessionId={session}"
    ))
}

fn chosen(title: &Title, want: Option<u32>) -> Result<Option<&Track>> {
    let sounds = || title.tracks.iter().filter(|t| t.medium == Medium::Sound);
    if let Some(index) = want {
        return sounds()
            .find(|t| t.number == index)
            .map(Some)
            .ok_or("Choose an available sound track.");
    }
    Ok(sounds().find(|t| t.is_usual).or_else(|| sounds().next()))
}

/// Whether 1080p would take something away from it.
pub(crate) fn is_large(picture: &Picture) -> bool {
    let [width, height, _] = Made::Full.bounds();
    picture.width > width || picture.height > height
}

impl Active {
    pub(super) fn open(&mut self, wish: &Wish, until: Instant, force: bool) -> Result<Data> {
        let (source, title) = self.details(&wish.id, until)?;
        self.deliver(wish, until, force, source, title)
    }

    pub(super) fn alternate_picture(
        &mut self,
        wish: &Wish,
        until: Instant,
    ) -> Result<Option<Data>> {
        let item = id(&wish.id)?;
        let Some(failed) = self.opened.as_ref().filter(|p| p.item == item) else {
            return Ok(None);
        };
        let data = self.get(item, until)?;
        let alternative = catalog::alternate(&data, &failed.source);
        self.opened = None;
        let Some((source, title)) = alternative else {
            return Ok(None);
        };
        let selected = identifier(&source["Id"])?.to_owned();
        let opened = self.deliver(wish, until, false, source, title)?;
        self.edition = (item != selected).then(|| {
            Arc::new(Edition {
                item: item.into(),
                source: selected,
            })
        });
        Ok(Some(opened))
    }

    /// An encoder for 4K takes all of a slow server. Left alone it runs on for ten seconds after
    /// nobody listens any more, and the next one has to begin beside it.
    fn end_encoder(&mut self, until: Instant) {
        let until = until.min(Instant::now() + Duration::from_secs(1));
        for playing in [&mut self.opened, &mut self.playing].into_iter().flatten() {
            if let Some(path) = playing.encoder.take() {
                let _ = self.client.delete(&path, until);
            }
        }
    }

    fn deliver(
        &mut self,
        wish: &Wish,
        until: Instant,
        force: bool,
        source: Value,
        title: Title,
    ) -> Result<Data> {
        let item = id(&wish.id)?;
        let pace = self.pace.of(item);
        if !pace.keeps_up() {
            self.end_encoder(until);
        }
        let sid = identifier(&source["Id"])?;
        let sound = chosen(&title, wish.sound)?;
        if wish.drawn != title.drawn(wish.drawn) {
            return Err("These subtitles are not available.");
        }
        let mut copy = title.picture.is_original && !force && wish.drawn.is_none();
        let copy_sound = sound.is_none_or(|s| s.is_original);
        // The server calls an .m4v file mov, and sometimes names all containers of this family.
        let names = source["Container"].as_str().unwrap_or_default();
        let video = source["MediaStreams"]
            .as_array()
            .and_then(|streams| catalog::video_stream(streams));
        let vp9 = video.is_some_and(|v| v["Codec"] == "vp9");
        let turned = video.is_some_and(catalog::turned);
        let container = names.split(',').find_map(|name| match name {
            "mkv" => Some("mkv"),
            "webm" if vp9 => Some("webm"),
            "mp4" | "mov" => Some("mp4"),
            _ => None,
        });
        // Only the file itself says that its pictures lie on their side. Another container
        // would lose that, so the server either sends the file or turns the pictures.
        if turned && !(copy_sound && container == Some("mp4")) {
            copy = false;
        }
        let mut direct = container.filter(|_| copy && copy_sound);
        let (session, encoder, data, method) = loop {
            // Each `continue` after a failure in 4K has set the mark, so it comes here only once.
            let made = (!copy).then(|| {
                if pace.keeps_up() && is_large(&title.picture) {
                    Made::Large
                } else {
                    Made::Full
                }
            });
            let mut request = json!({
                "UserId":self.user_id,"MediaSourceId":sid,"StartTimeTicks":ticks(wish.from),
                "MaxStreamingBitrate":made.map_or(LIMIT, Made::limit),
                "EnableDirectPlay":direct.is_some(),"EnableDirectStream":direct.is_some(),
                "EnableTranscoding":true,"AllowVideoStreamCopy":copy,"AllowAudioStreamCopy":copy_sound,
                "DeviceProfile":profile::film(made,direct,vp9),
                // Mostly none, because the player shows text itself. If this is missing, the server
                // takes the usual ones and draws those of a disc into the picture.
                "SubtitleStreamIndex":wish.drawn.map_or(-1, i64::from)
            });
            if let Some(sound) = sound {
                request["AudioStreamIndex"] = sound.number.into();
            }
            if let Some(made) = made {
                let names = ["MaxWidth", "MaxHeight", "MaxFramerate"];
                for (name, bound) in names.into_iter().zip(made.bounds()) {
                    request[name] = bound.into();
                }
            }
            let path = format!("/Items/{item}/PlaybackInfo?userId={}", self.user_id);
            let answer = self
                .client
                .json(&path, Some(&request), until)
                .map_err(error)?;
            let session = identifier(&answer["PlaySessionId"])?.to_owned();
            let selected = answer["MediaSources"]
                .as_array()
                .and_then(|items| items.iter().find(|s| s["Id"] == sid))
                .ok_or(UNAVAILABLE)?;
            if let Some(container) = direct
                && selected["SupportsDirectPlay"] == true
            {
                let sound = sound
                    .map(|s| {
                        let tracks = source["MediaStreams"].as_array().ok_or(BAD)?;
                        tracks
                            .iter()
                            .filter(|t| t["IsExternal"] != true)
                            .position(|t| t["Index"] == s.number)
                            .ok_or(BAD)
                    })
                    .transpose()?;
                let path = format!("/Videos/{item}/stream?Static=true&MediaSourceId={sid}");
                let file = self.client.file(&path, until).map_err(error)?;
                let data = if container == "mp4" {
                    match file.index(until, |file, len| {
                        crate::mp4::Movie::direct(Box::new(file), len, sound)
                    }) {
                        Ok(Some(movie)) if !turned || movie.rotation() != 0 => {
                            Data::Mp4(Box::new(movie))
                        }
                        // Even if the catalogue omitted Rotation, never
                        // strip it by copying an unturned picture.
                        Ok(Some(_)) | Ok(None) => {
                            direct = None;
                            copy = false;
                            continue;
                        }
                        // Advertise only the previous Matroska delivery
                        // on this second request. Keep its original source,
                        // sound, clock and server deadline. No retry loop
                        // for corrupt media, authorization or I/O errors.
                        // A turned film can always come with other pictures.
                        Err(e)
                            if e.kind() == io::ErrorKind::Unsupported
                                || turned && e.kind() == io::ErrorKind::InvalidData =>
                        {
                            direct = None;
                            copy &= !turned;
                            continue;
                        }
                        Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
                            return Err(UNAVAILABLE);
                        }
                        Err(e) => return Err(error(e)),
                    }
                } else {
                    Data::File {
                        file: Box::new(file),
                        sound,
                    }
                };
                break (session, None, data, "DirectPlay");
            }
            if turned && direct.is_some() {
                direct = None;
                copy = false;
                continue;
            }
            let is_offered = selected["SupportsTranscoding"] == true
                && selected["TranscodingContainer"] == "mkv"
                && selected["TranscodingSubProtocol"] == "http";
            let url = selected["TranscodingUrl"].as_str().filter(|_| is_offered);
            let large = made == Some(Made::Large);
            let Some(url) = url else {
                if large {
                    pace.give_up();
                    continue;
                }
                return Err(UNAVAILABLE);
            };
            let path = address(url, item, wish.from, FILM)?;
            let encoder = large.then(|| encoder(&path, &session)).flatten();
            let begin = if large {
                until.min(Instant::now() + BEGIN)
            } else {
                until
            };
            let stream = match self.client.stream(&path, begin) {
                Ok(stream) => stream,
                // No encoder for HEVC, or one that is much too slow. A lost sign-in stays one.
                Err(e)
                    if large
                        && (Denial::of(&e) == Some(Denial::Server)
                            || e.kind() == io::ErrorKind::TimedOut) =>
                {
                    pace.give_up();
                    if let Some(path) = encoder {
                        let _ = self.client.delete(&path, until.min(Instant::now() + BEGIN));
                    }
                    continue;
                }
                Err(e) if Denial::of(&e) == Some(Denial::Server) => {
                    return Err(
                        "Jellyfin could not prepare this video. Check playback on the server.",
                    );
                }
                Err(e) => return Err(error(e)),
            };
            break (
                session,
                encoder,
                Data::Stream {
                    stream: Box::new(stream),
                    video_converted: !copy,
                    pace: large.then(|| pace.clone()),
                    zero: Duration::ZERO,
                },
                if copy && copy_sound {
                    "DirectStream"
                } else {
                    "Transcode"
                },
            );
        };
        self.opened = Some(Box::new(Playing {
            item: item.into(),
            source: sid.into(),
            session,
            sound: sound.map(|s| s.number),
            method,
            encoder,
        }));
        Ok(data)
    }

    pub(super) fn song(&mut self, name: &str, from: Duration, until: Instant) -> Result<Song> {
        let (file, chapter) = crate::library::books::read(name);
        let item = id(file)?;
        let rate = if chapter.is_some() { SPEECH } else { MUSIC };
        let mut direct = chapter.is_none();
        let mut selected: Option<String> = None;
        loop {
            let mut request = json!({
                "UserId":self.user_id,"StartTimeTicks":ticks(from),"MaxStreamingBitrate":LIMIT,
                "EnableDirectPlay":direct,"EnableDirectStream":false,"EnableTranscoding":true,
                "DeviceProfile":profile::song(rate, direct),
            });
            if let Some(source) = &selected {
                request["MediaSourceId"] = Value::String(source.clone());
            }
            let path = format!("/Items/{item}/PlaybackInfo?userId={}", self.user_id);
            let answer = self
                .client
                .json(&path, Some(&request), until)
                .map_err(error)?;
            let source = answer["MediaSources"]
                .as_array()
                .and_then(|sources| {
                    sources
                        .iter()
                        .find(|s| selected.as_ref().is_none_or(|id| s["Id"] == *id))
                })
                .ok_or(NO_SONG)?;
            let mut playing = Playing {
                item: item.into(),
                source: identifier(&source["Id"])?.into(),
                session: identifier(&answer["PlaySessionId"])?.into(),
                sound: None,
                method: "Transcode",
                encoder: None,
            };
            if direct && source["SupportsDirectPlay"] == true {
                if let Some(kind) = music_file(source) {
                    let path = format!(
                        "/Audio/{item}/stream?Static=true&MediaSourceId={}",
                        playing.source
                    );
                    if let Some(song) = kind
                        .original(&self.client, &path, until, from)
                        .map_err(error)?
                    {
                        playing.method = "DirectPlay";
                        self.opened = Some(Box::new(playing));
                        return Ok(song);
                    }
                }
                // Only an unsupported source needs a second profile. Keep
                // the same file, requested time and opening deadline.
                selected = Some(playing.source);
                direct = false;
                continue;
            }
            if source["SupportsTranscoding"] != true
                || source["TranscodingContainer"] != "aac"
                || source["TranscodingSubProtocol"] != "http"
            {
                return Err(NO_SONG);
            }
            let length = time(&source["RunTimeTicks"]);
            let from = if length.is_zero() {
                from
            } else {
                from.min(length.saturating_sub(TAIL))
            };
            let url = source["TranscodingUrl"].as_str().ok_or(NO_SONG)?;
            let path = address(url, item, from, SONG)?;
            let stream = self.client.stream(&path, until).map_err(error)?;
            self.opened = Some(Box::new(playing));
            return Ok(Song::converted(Box::new(stream), from));
        }
    }

    pub(super) fn report(
        &mut self,
        moment: Moment,
        position: Duration,
        until: Instant,
    ) -> Result<()> {
        if moment == Moment::Begins {
            self.playing = self.opened.take();
            if let Some(opened) = &self.playing {
                self.played_edition = self
                    .edition
                    .as_ref()
                    .filter(|entry| entry.item == opened.item && entry.source == opened.source)
                    .cloned();
            }
        }
        let movie = self.playing.as_ref().ok_or(GONE)?;
        let path = match moment {
            Moment::Begins => "/Sessions/Playing",
            Moment::Plays | Moment::Paused => "/Sessions/Playing/Progress",
            Moment::Ends => "/Sessions/Playing/Stopped",
        };
        let mut body = json!({
            "ItemId":movie.item,"MediaSourceId":movie.source,"PlaySessionId":movie.session,
            "PositionTicks":ticks(position),"PlayMethod":movie.method,
            "CanSeek":true,"IsPaused":moment==Moment::Paused,
        });
        if let Some(sound) = movie.sound {
            body["AudioStreamIndex"] = sound.into();
        }
        if moment == Moment::Ends {
            self.playing = None;
        }
        self.client.json(path, Some(&body), until).map_err(error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_current_film_with_its_own_clock() {
        let here = "/media/Videos/abcd/stream.mkv";
        let dashed = "/videos/00000000-1111-2222-3333-444444444444/stream.mkv?Tag=abc";
        let item = "00000000111122223333444444444444";
        let remux = |url: &str, item, from| address(url, item, from, FILM);
        assert!(remux(dashed, item, Duration::ZERO).is_ok());
        assert!(remux(&dashed.replacen('-', "--", 1), item, Duration::ZERO).is_err());
        let url = format!(
            "{here}?ApiKey=private&AudioStreamIndex=1&CopyTimestamps=false&StartTimeTicks=45000000"
        );
        assert_eq!(
            remux(&url, "abcd", Duration::from_millis(4500)).unwrap(),
            format!("{here}?CopyTimestamps=true&StartTimeTicks=45000000&AudioStreamIndex=1")
        );
        for other in [
            format!("https://other{url}"),
            format!("//other{url}"),
            url.replace("abcd", "dcba"),
            url.replace("ApiKey", "Ap%69Key"),
        ] {
            assert!(remux(&other, "abcd", Duration::ZERO).is_err());
        }
    }
    #[test]
    fn original_music_requires_a_matching_single_audio_track() {
        let mut source = json!({"Container":"mp4,m4a","MediaStreams":[
            {"Type":"Video"}, {"Type":"Audio","Codec":"aac","Channels":2,"SampleRate":48000}
        ]});
        assert!(matches!(music_file(&source), Some(Music::M4a)));
        source["Container"] = "ogg,oga".into();
        source["MediaStreams"][1]["Codec"] = "vorbis".into();
        assert!(music_file(&source).is_none());
        source["MediaStreams"][1]["Codec"] = "opus".into();
        assert!(matches!(music_file(&source), Some(Music::Opus)));
        source["Container"] = "flac".into();
        assert!(music_file(&source).is_none());
        source["MediaStreams"][1]["Codec"] = "flac".into();
        source["MediaStreams"][1]["SampleRate"] = 96_000.into();
        assert!(matches!(music_file(&source), Some(Music::Flac)));
        for (key, value) in [
            ("Channels", json!(6)),
            ("SampleRate", json!(192_000)),
            ("IsExternal", json!(true)),
        ] {
            let mut altered = source.clone();
            altered["MediaStreams"][1][key] = value;
            assert!(music_file(&altered).is_none());
        }
        source["MediaStreams"][0]["Type"] = "Audio".into();
        assert!(music_file(&source).is_none());
    }

    #[test]
    fn a_song_comes_from_its_own_address() {
        let url = "/audio/abcd/stream.aac?AudioCodec=aac&ApiKey=private&StartTimeTicks=1";
        let from = Duration::from_secs(2);
        assert_eq!(
            address(url, "abcd", from, SONG).unwrap(),
            "/audio/abcd/stream.aac?StartTimeTicks=20000000&AudioCodec=aac"
        );
        assert!(address(url, "abcd", from, FILM).is_err());
        assert!(address(&url.replace("audio", "videos"), "abcd", from, SONG).is_err());
    }
}
