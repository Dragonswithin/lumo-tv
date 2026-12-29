// SPDX-License-Identifier: GPL-2.0-or-later
//! Library information, subject to the same video limits as Cast.
//! Keep only fields used by a page or the selected media source.
use super::*;
use lumo_line::cast::video::{Code, DOLBY_VISION};
use std::collections::HashSet;

fn number(n: &Value) -> Option<u32> {
    u32::try_from(n.as_u64()?).ok()
}

fn item(data: &Value) -> Option<Item> {
    let kind = match data["Type"].as_str()? {
        "Movie" => Kind::Film,
        "Episode" => Kind::Episode,
        "Series" => Kind::Show,
        "Season" => Kind::Season,
        "Folder" | "UserView" | "CollectionFolder" | "BoxSet" => Kind::Folder,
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
    let medium = match data["Type"].as_str()? {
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
    })
}

fn details(data: &Value) -> Option<(Value, Title)> {
    let item = item(data)?;
    if !item.kind.plays() {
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
        },
    ))
}

fn pages(max: usize, mut fetch: impl FnMut(usize, usize) -> Result<Value>) -> Result<Vec<Item>> {
    let mut start = 0;
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    let mut unnumbered = Vec::new();
    while start < max {
        let count = (max - start).min(64);
        let answer = fetch(start, count)?;
        let list = answer["Items"].as_array().ok_or(BAD)?;
        if list.is_empty() {
            break;
        }
        // A full page of albums or duplicate films can still be followed
        // by a movie. Measure progress in server rows, before filtering.
        match &answer["StartIndex"] {
            Value::Null => {
                // Some servers omit the position. Stop if they ignore
                // StartIndex and return the same page over and over.
                let ids: Vec<_> = list
                    .iter()
                    .take(count)
                    .map(|v| identifier(&v["Id"]).ok().map(str::to_owned))
                    .collect();
                if ids == unnumbered {
                    break;
                }
                unnumbered = ids;
            }
            offset if offset.as_u64() == Some(start as u64) => unnumbered.clear(),
            _ => return Err(BAD),
        }
        result.extend(
            list.iter()
                .take(max - start)
                .filter_map(item)
                .filter(|v| seen.insert(v.id.clone())),
        );
        start += list.len();
        if answer["TotalRecordCount"]
            .as_u64()
            .is_none_or(|n| n <= start as u64)
        {
            break;
        }
    }
    Ok(result)
}

impl Active {
    fn entries(&self, api: &str, max: usize, until: Instant) -> Result<Vec<Item>> {
        pages(max, |start, count| {
            let path = format!(
                "{api}UserId={}&StartIndex={start}&Limit={count}&EnableImages=false&EnableUserData=true",
                self.user_id
            );
            self.client.json(&path, None, until).map_err(error)
        })
    }
    pub(super) fn home(&self, until: Instant) -> Result<Home> {
        let folders = self.entries("/UserViews?", 60, until)?;
        let begun = self.entries("/UserItems/Resume?MediaTypes=Video&", 12, until)?;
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
                "/Items?Recursive=true&IncludeItemTypes=Movie,Series&SearchTerm={}&",
                quote(words)
            ),
            MOST_ITEMS,
            until,
        )
    }
    fn get(&self, name: &str, until: Instant) -> Result<Value> {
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
        let data = self.get(name, until)?;
        let path = match item(&data).ok_or(GONE)?.kind {
            Kind::Season => {
                let series = identifier(&data["SeriesId"])?;
                format!("/Shows/{series}/Episodes?SeasonId={name}&")
            }
            Kind::Show => format!("/Shows/{name}/Seasons?"),
            Kind::Folder => format!("/Items?ParentId={name}&SortBy=SortName&SortOrder=Ascending&"),
            _ => return Err(GONE),
        };
        self.entries(&path, MOST_ITEMS, until)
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
            .any(|t| t.medium == Medium::Subtitles && t.number == number)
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
    fn a_mixed_library_keeps_films_after_pages_with_no_new_rows() {
        let mut requests = Vec::new();
        let result = pages(193, |start, count| {
            requests.push((start, count));
            let items: Vec<_> = (start..start + count)
                .map(|i| {
                    let kind = if i < 64 { "MusicAlbum" } else { "Movie" };
                    // An entire page of duplicate titles can also appear while a library changes.
                    let id = if (128..192).contains(&i) { i - 64 } else { i };
                    json!({"Id":format!("{id:032x}"),"Type":kind,"Name":format!("Item {id}")})
                })
                .collect();
            Ok(json!({"StartIndex":start,"Items":items,"TotalRecordCount":10000}))
        })
        .unwrap();
        assert_eq!(requests, [(0, 64), (64, 64), (128, 64), (192, 1)]);
        assert_eq!(result.len(), 65);
        assert_eq!(result[0].name, "Item 64");
        assert_eq!(result.last().unwrap().name, "Item 192");
    }

    #[test]
    fn missing_offsets_allow_skipped_items_but_a_repeated_page_stops() {
        let mut requests = Vec::new();
        let result = pages(MOST_ITEMS, |start, _| {
            requests.push(start);
            assert!(requests.len() <= 3);
            let (kind, id) = if start == 0 {
                ("MusicAlbum", 1)
            } else {
                ("Movie", 2)
            };
            Ok(
                json!({"Items":[{"Id":format!("{id:032x}"),"Type":kind,"Name":"Film"}],
                       "TotalRecordCount":5000}),
            )
        })
        .unwrap();
        assert_eq!(requests, [0, 1, 2]);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].name, "Film");
    }

    #[test]
    fn a_wrong_offset_never_labels_one_part_of_a_library_as_another() {
        for offset in [json!(0), json!(-1), json!("0")] {
            let result = pages(128, |start, _| {
                let at = if start == 0 { json!(0) } else { offset.clone() };
                Ok(json!({"StartIndex":at,"Items":[{"Type":"MusicAlbum"}],"TotalRecordCount":2}))
            });
            assert_eq!(result, Err(BAD));
        }
    }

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
    #[test]
    fn server_text_cannot_choose_a_page_or_expand_a_query() {
        assert!(id("../../control").is_err());
        assert!(item(&json!({"Id":"home","Name":"A","Type":"Movie"})).is_none());
        assert_eq!(quote("a /&é"), "a%20%2F%26%C3%A9");
        assert_eq!(text(&json!(" A\u{202e}\nB "), 3).unwrap(), "AB");
    }
}
