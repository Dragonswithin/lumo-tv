// SPDX-License-Identifier: GPL-2.0-or-later
//! Keep the selected item, source and play session together until stop.
use super::*;

const UNAVAILABLE: &str = "The server cannot send this film in a supported format.";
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

fn profile(copy: bool, direct: Option<&str>) -> Value {
    let mut result = json!({
        "Name":"Lumo Player", "MaxStaticBitrate":LIMIT, "MaxStreamingBitrate":LIMIT,
        "SubtitleProfiles":[{"Format":"srt","Method":"External"}],
        "DirectPlayProfiles":[],
        "TranscodingProfiles":[{
            "Type":"Video","Context":"Streaming","Container":"mkv","Protocol":"http",
            "AudioCodec":"ac3,aac,eac3","VideoCodec":if copy{"h264,hevc"}else{"h264"},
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
        result["DirectPlayProfiles"] = json!([{"Type":"Video","Container":container,"VideoCodec":"h264,hevc","AudioCodec":"aac,ac3,eac3"}]);
    }
    result
}

/// Jellyfin includes a token in some same-server URLs. Authentication
/// is already in the header. Never forward a second key or an absolute
/// URL. Keep source timestamps even when the first keyframe is early.
fn remux(url: &str, item: &str, from: Duration) -> Result<String> {
    let (path, fields) = url.split_once('?').ok_or(BAD)?;
    // This API writes the same item as compact hex in its lists
    // and as a hyphenated UUID in a Matroska delivery path.
    let lower = path.to_ascii_lowercase();
    let Some((_, selected)) = lower
        .strip_suffix("/stream.mkv")
        .and_then(|p| p.rsplit_once("/videos/"))
    else {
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
    let mut path = format!("{path}?CopyTimestamps=true&StartTimeTicks={}", ticks(from));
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
        let item = id(&wish.id)?;
        let (source, title) = self.details(item, until)?;
        let sid = identifier(&source["Id"])?;
        let sound = chosen(&title, wish.sound)?;
        if wish.drawn != title.drawn(wish.drawn) {
            return Err("These subtitles are not available.");
        }
        let mut copy = title.picture.is_original && !force && wish.drawn.is_none();
        let copy_sound = sound.is_none_or(|s| s.is_original);
        // The server calls an .m4v file mov, and sometimes names all containers of this family.
        let names = source["Container"].as_str().unwrap_or_default();
        let container = names.split(',').find_map(|name| match name {
            "mkv" => Some("mkv"),
            "mp4" | "mov" => Some("mp4"),
            _ => None,
        });
        let mut direct = container.filter(|_| copy && copy_sound);
        let (session, data, method) = loop {
            let mut request = json!({
                "UserId":self.user_id,"MediaSourceId":sid,"StartTimeTicks":ticks(wish.from),
                "MaxStreamingBitrate":LIMIT,"EnableDirectPlay":direct.is_some(),"EnableDirectStream":direct.is_some(),
                "EnableTranscoding":true,"AllowVideoStreamCopy":copy,"AllowAudioStreamCopy":copy_sound,
                "DeviceProfile":profile(copy,direct),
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
                        Ok(Some(movie)) => Data::Mp4(Box::new(movie)),
                        // Even if the catalogue omitted Rotation, never
                        // strip it by copying an unturned picture.
                        Ok(None) => {
                            direct = None;
                            copy = false;
                            continue;
                        }
                        // Advertise only the previous Matroska delivery
                        // on this second request. Keep its original source,
                        // sound, clock and server deadline. No retry loop
                        // for corrupt media, authorization or I/O errors.
                        Err(e) if e.kind() == io::ErrorKind::Unsupported => {
                            direct = None;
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
            if selected["SupportsTranscoding"] != true
                || selected["TranscodingContainer"] != "mkv"
                || selected["TranscodingSubProtocol"] != "http"
            {
                return Err(UNAVAILABLE);
            }
            let path = remux(
                selected["TranscodingUrl"].as_str().ok_or(UNAVAILABLE)?,
                item,
                wish.from,
            )?;
            let stream = self.client.stream(&path, until).map_err(error)?;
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
        self.movie = Some(Playing {
            item: item.into(),
            source: sid.into(),
            session,
            sound: sound.map(|s| s.number),
            method,
        });
        Ok(data)
    }

    pub(super) fn report(
        &mut self,
        moment: Moment,
        position: Duration,
        until: Instant,
    ) -> Result<()> {
        let movie = self.movie.as_ref().ok_or(GONE)?;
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
            self.movie = None;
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
        let v = profile(false, None);
        assert_eq!(v["CodecProfiles"][0]["Codec"], "h264");
        assert_eq!(v["CodecProfiles"][0]["Conditions"][1]["Property"], "Height");
        assert_eq!(v["CodecProfiles"][0]["Conditions"][1]["Value"], "1080");
        assert!(profile(true, None).get("CodecProfiles").is_none());
        assert!(profile(true, Some("mp4")).get("CodecProfiles").is_none());
    }
    #[test]
    fn only_the_current_film_with_its_own_clock() {
        let here = "/media/Videos/abcd/stream.mkv";
        let dashed = "/videos/00000000-1111-2222-3333-444444444444/stream.mkv?Tag=abc";
        let item = "00000000111122223333444444444444";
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
}
