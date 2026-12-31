// SPDX-License-Identifier: GPL-2.0-or-later
//! Keep the selected item, source and play session together until stop.
//! A film or song can be the original file or a stream that the server makes.
//! A film on its side is never a mere copy in another container, which would
//! lose the note about that.
use super::*;
use crate::audio::Music;

const UNAVAILABLE: &str = "The server cannot send this film in a supported format.";
const NO_SONG: &str = "The server cannot send this song in a supported format.";
/// The two addresses at which the server makes something.
const FILM: [&str; 2] = ["/videos/", "/stream.mkv"];
const SONG: [&str; 2] = ["/audio/", "/stream.aac"];
/// Jellyfin 12.4 begins no later than this before the end, whatever place somebody asks for.
const TAIL: Duration = Duration::from_secs(5);
const LIMIT: u32 = 100_000_000;
// Ask for 1080 visible lines. AVC rounds to 1088 coded lines,
// the last size the TV accepts at 60 frames per second.
const CONVERSION: [(&str, u32); 3] = [("Width", 1920), ("Height", 1080), ("VideoFramerate", 60)];

pub(super) struct Playing {
    item: String,
    source: String,
    session: String,
    sound: Option<u32>,
    method: &'static str,
}

fn profile(copy: bool, direct: Option<&str>, vp9: bool) -> Value {
    let original = if vp9 { "vp9" } else { "h264,hevc" };
    let offered = match (copy, vp9) {
        (false, _) => "h264",
        (true, true) => "h264,vp9",
        (true, false) => original,
    };
    let mut result = json!({
        "Name":"Lumo Player", "MaxStaticBitrate":LIMIT, "MaxStreamingBitrate":LIMIT,
        "SubtitleProfiles":[{"Format":"srt","Method":"External"}],
        "DirectPlayProfiles":[],
        "TranscodingProfiles":[{
            "Type":"Video","Context":"Streaming","Container":"mkv","Protocol":"http",
            "AudioCodec":"ac3,aac,eac3","VideoCodec":offered,
            "MaxAudioChannels":"6","CopyTimestamps":true
        }]
    });
    if !copy {
        // Jellyfin 12.4 uses codec conditions to constrain the actual
        // stream URL. PlaybackInfo's MaxHeight alone left 1280 rows.
        let limits = CONVERSION.map(|(name, bound)| {
            json!({
                "Condition":"LessThanEqual", "Property":name,
                "Value":bound.to_string(), "IsRequired":true
            })
        });
        result["CodecProfiles"] = json!([{"Type":"Video","Codec":"h264","Conditions":limits}]);
    }
    if let Some(container) = direct {
        result["DirectPlayProfiles"] = json!([{"Type":"Video","Container":container,"VideoCodec":original,"AudioCodec":"aac,ac3,eac3"}]);
    }
    result
}

/// At this rate nobody hears a difference, also not to a file in AAC, which the server converts too.
const MUSIC: u32 = 320_000;
/// The server keeps all of a file while it makes it. For a book of twenty hours that is a gigabyte at
/// this rate, which is plenty for a voice.
const SPEECH: u32 = 128_000;

/// For unsupported formats and books, keep requesting a stereo AAC stream.
fn songs(rate: u32, direct: bool) -> Value {
    let mut profile = json!({
        "Name":"Lumo Player", "MaxStaticBitrate":LIMIT, "MaxStreamingBitrate":LIMIT,
        "MusicStreamingTranscodingBitrate":rate,
        "SubtitleProfiles":[], "DirectPlayProfiles":[],
        "TranscodingProfiles":[{
            "Type":"Audio","Context":"Streaming","Container":"aac","Protocol":"http",
            "AudioCodec":"aac","MaxAudioChannels":"2"
        }],
        // A record in 96 kHz would keep its rate. The outputs of the TV have 48.
        "CodecProfiles":[{"Type":"Audio","Conditions":[{
            "Condition":"LessThanEqual","Property":"AudioSampleRate","Value":"48000","IsRequired":true
        }]}]
    });
    if direct {
        profile["DirectPlayProfiles"] = json!([
            {"Type":"Audio", "Container":"mp3", "AudioCodec":"mp3"},
            {"Type":"Audio", "Container":"flac", "AudioCodec":"flac"},
            {"Type":"Audio", "Container":"opus,ogg,oga", "AudioCodec":"opus"},
            {"Type":"Audio", "Container":"aac,adts,m4a,mp4", "AudioCodec":"aac"},
        ]);
        profile["CodecProfiles"][0]["Conditions"][0]["Value"] = "96000".into();
    }
    profile
}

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
fn made(url: &str, item: &str, from: Duration, form: [&str; 2]) -> Result<String> {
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

    fn deliver(
        &mut self,
        wish: &Wish,
        until: Instant,
        force: bool,
        source: Value,
        title: Title,
    ) -> Result<Data> {
        let item = id(&wish.id)?;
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
        let (session, data, method) = loop {
            let mut request = json!({
                "UserId":self.user_id,"MediaSourceId":sid,"StartTimeTicks":ticks(wish.from),
                "MaxStreamingBitrate":LIMIT,"EnableDirectPlay":direct.is_some(),"EnableDirectStream":direct.is_some(),
                "EnableTranscoding":true,"AllowVideoStreamCopy":copy,"AllowAudioStreamCopy":copy_sound,
                "DeviceProfile":profile(copy,direct,vp9),
                // Mostly none, because the player shows text itself. If this is missing, the server
                // takes the usual ones and draws those of a disc into the picture.
                "SubtitleStreamIndex":wish.drawn.map_or(-1, i64::from)
            });
            if let Some(sound) = sound {
                request["AudioStreamIndex"] = sound.number.into();
            }
            if !copy {
                for ((_, value), name) in
                    CONVERSION
                        .into_iter()
                        .zip(["MaxWidth", "MaxHeight", "MaxFramerate"])
                {
                    request[name] = value.into();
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
                break (session, data, "DirectPlay");
            }
            if turned && direct.is_some() {
                direct = None;
                copy = false;
                continue;
            }
            if selected["SupportsTranscoding"] != true
                || selected["TranscodingContainer"] != "mkv"
                || selected["TranscodingSubProtocol"] != "http"
            {
                return Err(UNAVAILABLE);
            }
            let url = selected["TranscodingUrl"].as_str().ok_or(UNAVAILABLE)?;
            let path = made(url, item, wish.from, FILM)?;
            let stream = self.client.stream(&path, until).map_err(|e| {
                if Denial::of(&e) == Some(Denial::Server) {
                    "Jellyfin could not prepare this video. Check playback on the server."
                } else {
                    error(e)
                }
            })?;
            break (
                session,
                Data::Stream {
                    stream: Box::new(stream),
                    video_converted: !copy,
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
                "DeviceProfile":songs(rate, direct),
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
            let path = made(url, item, from, SONG)?;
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
    fn only_a_new_picture_gets_the_avc_bounds() {
        let v = profile(false, None, false);
        assert_eq!(v["CodecProfiles"][0]["Codec"], "h264");
        assert_eq!(v["CodecProfiles"][0]["Conditions"][1]["Property"], "Height");
        assert_eq!(v["CodecProfiles"][0]["Conditions"][1]["Value"], "1080");
        assert!(profile(true, None, false).get("CodecProfiles").is_none());
        assert!(
            profile(true, Some("mp4"), false)
                .get("CodecProfiles")
                .is_none()
        );
    }
    #[test]
    fn only_the_current_film_with_its_own_clock() {
        let here = "/media/Videos/abcd/stream.mkv";
        let dashed = "/videos/00000000-1111-2222-3333-444444444444/stream.mkv?Tag=abc";
        let item = "00000000111122223333444444444444";
        let remux = |url: &str, item, from| made(url, item, from, FILM);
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
        assert_eq!(songs(SPEECH, false)["DirectPlayProfiles"], json!([]));
    }

    #[test]
    fn a_song_comes_from_its_own_address() {
        let url = "/audio/abcd/stream.aac?AudioCodec=aac&ApiKey=private&StartTimeTicks=1";
        let from = Duration::from_secs(2);
        assert_eq!(
            made(url, "abcd", from, SONG).unwrap(),
            "/audio/abcd/stream.aac?StartTimeTicks=20000000&AudioCodec=aac"
        );
        assert!(made(url, "abcd", from, FILM).is_err());
        assert!(made(&url.replace("audio", "videos"), "abcd", from, SONG).is_err());
    }
}
