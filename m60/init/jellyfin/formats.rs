// SPDX-License-Identifier: GPL-2.0-or-later
//! Advertise only formats the guest can play. Check media properties
//! again for every edition returned by Jellyfin, regardless of order.
use super::{UNSUPPORTED, identifier};
use crate::{Result, avc, avi, media};
use serde_json::{Value, json};

const MAX_MOVIE: u64 = 4 * 1024 * 1024;
const MAX_BITRATE: u64 = 20_000_000;

pub(super) fn profile(user: &str) -> Value {
    json!({
        "UserId":user, "EnableDirectPlay":true, "EnableDirectStream":false, "EnableTranscoding":false,
        "MaxStreamingBitrate":MAX_BITRATE,
        "DeviceProfile":{"Name":"Lumo SDR player","MaxStaticBitrate":MAX_BITRATE,"MaxStreamingBitrate":MAX_BITRATE,
            "SubtitleProfiles":[{"Format":"srt","Method":"External"}],
            "DirectPlayProfiles":[
                {"Type":"Video","Container":"avi","VideoCodec":"msrle","AudioCodec":"pcm_s16le"},
                {"Type":"Video","Container":"mp4","VideoCodec":"h264","AudioCodec":"aac"}],
            "CodecProfiles":[{"Type":"Video","Codec":"h264","Conditions":[
                {"Condition":"Equals","Property":"VideoRangeType","Value":"SDR","IsRequired":true},
                {"Condition":"LessThanEqual","Property":"VideoBitDepth","Value":"8","IsRequired":true},
                {"Condition":"LessThanEqual","Property":"Width","Value":"1920","IsRequired":true},
                {"Condition":"LessThanEqual","Property":"Height","Value":"1080","IsRequired":true},
                {"Condition":"Equals","Property":"VideoFramerate","Value":"24","IsRequired":true}]}]}
    })
}

// Only the opt-in virtual engine exposes both a decoder and a 10-bit
// plane. A conventional browser capability or source tag is insufficient.
#[derive(Clone, Copy, Default)]
pub(super) struct Player(pub(super) Option<u64>);

impl Player {
    pub fn profile(self, user: &str) -> Value {
        let mut request = profile(user);
        let Some(cap) = self.0 else { return request };
        request["MaxStreamingBitrate"] = json!(cap);
        let device = &mut request["DeviceProfile"];
        device["Name"] = json!("Lumo virtual HDR10 player");
        device["MaxStaticBitrate"] = json!(cap);
        device["MaxStreamingBitrate"] = json!(cap);
        device["DirectPlayProfiles"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "Type":"Video","Container":"mp4","VideoCodec":"hevc","AudioCodec":"aac"
            }));
        device["CodecProfiles"].as_array_mut().unwrap().push(json!({
            "Type":"Video","Codec":"hevc","Conditions":[
                {"Condition":"Equals","Property":"VideoRangeType","Value":"HDR10","IsRequired":true},
                {"Condition":"Equals","Property":"VideoBitDepth","Value":"10","IsRequired":true},
                {"Condition":"Equals","Property":"Width","Value":"3840","IsRequired":true},
                {"Condition":"Equals","Property":"Height","Value":"2160","IsRequired":true},
                {"Condition":"Equals","Property":"VideoFramerate","Value":"24","IsRequired":true}]
        }));
        request
    }

    pub fn choose(self, sources: &[Value], lower: bool) -> Result<&Value> {
        self.best(
            sources
                .iter()
                .filter(|s| s["SupportsDirectPlay"] == true && (!lower || height(s) == 720)),
        )
        .ok_or(UNSUPPORTED)
    }

    pub fn best<'a>(self, sources: impl Iterator<Item = &'a Value>) -> Option<&'a Value> {
        sources
            .filter(|s| supported(s) || self.0.is_some_and(|cap| hdr(s, cap)))
            .max_by_key(|s| (height(s), s["Bitrate"].as_u64()))
    }

    pub fn note(self, selected: &Value, sources: &[Value]) -> Option<&'static str> {
        if height(selected) != 2160 {
            return selection_note(sources);
        }
        let cap = self.0?;
        sources
            .iter()
            .any(|s| s["Bitrate"].as_u64().is_some_and(|b| b > cap))
            .then_some(if cap == 40_000_000 {
                "Original exceeds the 40 Mbps limit"
            } else {
                "Original exceeds the 100 Mbps limit"
            })
    }
}

fn hdr(s: &Value, cap: u64) -> bool {
    let Some(duration) = timeline(s) else {
        return false;
    };
    let Some(streams) = s["MediaStreams"].as_array() else {
        return false;
    };
    let mut internal = streams
        .iter()
        .filter(|v| v["Type"] != "Subtitle" || v["IsExternal"] != true);
    let (Some(video), Some(audio), None) = (internal.next(), internal.next(), internal.next())
    else {
        return false;
    };
    identifier(&s["Id"]).is_ok()
        && s["Container"] == "mp4"
        && s["Bitrate"]
            .as_u64()
            .is_some_and(|b| (1..=cap).contains(&b))
        && s["Size"].as_u64().is_some_and(|bytes| {
            (1..=avc::MAX_BYTES).contains(&bytes) && bytes * 8 <= cap * duration.seconds() as u64
        })
        && video["Type"] == "Video"
        && video["IsExternal"] != true
        && video["Codec"] == "hevc"
        && video["BitDepth"] == 10
        && video["VideoRangeType"] == "HDR10"
        && video["VideoRange"] == "HDR"
        && video["Width"] == 3840
        && video["Height"] == 2160
        && video["ColorPrimaries"] == "bt2020"
        && video["ColorTransfer"] == "smpte2084"
        && video["ColorSpace"] == "bt2020nc"
        && video["IsInterlaced"] != true
        && video["AverageFrameRate"].as_f64() == Some(24.0)
        && audio["Type"] == "Audio"
        && audio["Codec"] == "aac"
        && audio["IsExternal"] != true
        && audio["Channels"] == 2
        && audio["SampleRate"] == media::RATE
}

pub(super) fn height(source: &Value) -> u64 {
    source["MediaStreams"]
        .as_array()
        .and_then(|tracks| tracks.iter().find(|s| s["Type"] == "Video"))
        .and_then(|v| v["Height"].as_u64())
        .unwrap_or(0)
}

pub(super) fn selection_note(sources: &[Value]) -> Option<&'static str> {
    for other in sources {
        let Some(video) = other["MediaStreams"]
            .as_array()
            .and_then(|streams| streams.iter().find(|s| s["Type"] == "Video"))
        else {
            continue;
        };
        if video["VideoRangeType"] == "HDR10" {
            return Some("HDR10 playback unavailable");
        }
        if video["VideoRange"] == "HDR" {
            return Some("HDR playback unavailable");
        }
        if other["Bitrate"].as_u64().is_some_and(|b| b > MAX_BITRATE) {
            return Some("Above the bitrate limit");
        }
        if video["Codec"] == "hevc" {
            return Some("HEVC playback unavailable");
        }
        if video["Width"].as_u64().is_some_and(|w| w > 1920) {
            return Some("Resolution unsupported");
        }
    }
    None
}

pub(super) fn timeline(source: &Value) -> Option<media::Timeline> {
    media::Timeline::from_ticks(source["RunTimeTicks"].as_u64()?)
}

// Order the two in-file tracks by their Jellyfin stream indices. A
// separate subtitle can occupy index zero in the server's listing.
pub(super) fn audio_pair(source: &Value) -> Option<[u16; 2]> {
    let mut audio = source["MediaStreams"]
        .as_array()?
        .iter()
        .filter(|s| s["Type"] == "Audio");
    let mut index = || u16::try_from(audio.next()?["Index"].as_u64()?).ok();
    let mut pair = [index()?, index()?];
    if pair[0] == pair[1] || audio.next().is_some() {
        return None;
    }
    pair.sort_unstable();
    Some(pair)
}

fn supported(source: &Value) -> bool {
    let Some(streams) = source["MediaStreams"].as_array() else {
        return false;
    };
    let is_mp4 = source["Container"] == "mp4";
    let mut video = None;
    let mut audio = None;
    let mut count = 0;
    for stream in streams {
        match stream["Type"].as_str() {
            Some("Video") if video.is_none() => video = Some(stream),
            Some("Audio") => {
                count += 1;
                if count > if is_mp4 { 2 } else { 1 }
                    || stream["IsExternal"] == true
                    || stream["SampleRate"] != media::RATE
                    || stream["Channels"] != 2
                    || (is_mp4 && stream["Codec"] != "aac")
                {
                    return false;
                }
                audio = Some(stream);
            }
            Some("Subtitle") if stream["IsExternal"] == true => {}
            _ => return false,
        }
    }
    let (Some(v), Some(a)) = (video, audio) else {
        return false;
    };
    if count == 2 && audio_pair(source).is_none() {
        return false;
    }
    let limit = if is_mp4 { avc::MAX_BYTES } else { MAX_MOVIE };
    let valid = identifier(&source["Id"]).is_ok()
        && source["Bitrate"]
            .as_u64()
            .is_some_and(|b| (1..=MAX_BITRATE).contains(&b))
        && timeline(source).is_some()
        && source["Size"].as_u64().is_some_and(|n| n > 0 && n <= limit)
        && v["VideoRangeType"] == "SDR"
        && (v["VideoRange"].is_null() || v["VideoRange"] == "SDR")
        && v["AverageFrameRate"].as_f64() == Some(media::FPS as f64);
    if is_mp4 {
        valid
            && v["Codec"] == "h264"
            && v["BitDepth"] == 8
            && v["IsInterlaced"] != true
            && ((v["Width"] == 1280 && v["Height"] == 720)
                || (v["Width"] == 1920 && v["Height"] == 1080))
    } else {
        valid
            && timeline(source) == Some(media::Timeline::CLIP)
            && source["Container"] == "avi"
            && v["Codec"] == "msrle"
            && v["Width"] == avi::WIDTH
            && v["Height"] == avi::HEIGHT
            && a["Codec"] == "pcm_s16le"
            && a["BitDepth"] == 16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr10_edition_respects_the_plane_and_the_limit_in_any_order() {
        let original = json!({"Id":"ad","Container":"mp4","RunTimeTicks":80_000_000,"SupportsDirectPlay":true,
            "Bitrate":63_183_012, "Size":63_183_012,
            "MediaStreams":[
                {"Type":"Subtitle","IsExternal":true},
                {"Type":"Video","Width":3840,"Height":2160,"VideoRangeType":"HDR10","VideoRange":"HDR",
                 "Codec":"hevc","BitDepth":10,"AverageFrameRate":24,"ColorPrimaries":"bt2020",
                 "ColorTransfer":"smpte2084","ColorSpace":"bt2020nc"},
                {"Type":"Audio","Codec":"aac","Channels":2,"SampleRate":48000}]});
        let mut smaller = original.clone();
        smaller["Id"] = json!("ae");
        smaller["Bitrate"] = json!(25_577_480);
        smaller["Size"] = json!(25_577_480);
        let sdr = json!({"Id":"af","Container":"mp4","RunTimeTicks":80_000_000,"SupportsDirectPlay":true,
            "Bitrate":4_000_000,"Size":4_000_000,
            "MediaStreams":[{"Type":"Video","Codec":"h264","VideoRangeType":"SDR",
                "Width":1920,"Height":1080,"AverageFrameRate":24,"BitDepth":8},
                {"Type":"Audio","Codec":"aac","Channels":2,"SampleRate":48000}]});
        let low = Player(Some(40_000_000));
        let full = Player(Some(100_000_000));
        let mut editions = [original.clone(), smaller.clone(), sdr.clone()];
        for _ in 0..3 {
            assert_eq!(low.choose(&editions, false), Ok(&smaller));
            assert_eq!(full.choose(&editions, false), Ok(&original));
            assert_eq!(Player(None).choose(&editions, false), Ok(&sdr));
            assert!(low.note(&smaller, &editions).unwrap().contains("40 Mbps"));
            assert_eq!(full.note(&original, &editions), None);
            editions.rotate_left(1);
        }
        assert_eq!(
            low.choose(&[original.clone(), sdr.clone()], false),
            Ok(&sdr)
        );
        let p = low.profile("viewer");
        assert_eq!(p["MaxStreamingBitrate"], 40_000_000);
        assert_eq!(
            p["DeviceProfile"]["DirectPlayProfiles"][2]["VideoCodec"],
            "hevc"
        );
        assert_eq!(p["EnableTranscoding"], false);
        for (field, invalid) in [
            ("/SupportsDirectPlay", json!(false)),
            ("/Size", json!(70_000_000)),
            ("/MediaStreams/1/ColorPrimaries", json!("bt709")),
            ("/MediaStreams/1/ColorTransfer", json!("bt709")),
            ("/MediaStreams/1/BitDepth", json!(8)),
            ("/MediaStreams/1/AverageFrameRate", json!(30)),
            ("/MediaStreams/1/VideoRangeType", json!("HLG")),
            ("/MediaStreams/2/Codec", json!("dts")),
        ] {
            let mut candidate = smaller.clone();
            *candidate.pointer_mut(field).unwrap() = invalid;
            assert_eq!(
                low.choose(&[candidate, sdr.clone()], false),
                Ok(&sdr),
                "{field}"
            );
        }
    }

    #[test]
    fn never_advertise_or_accept_hdr_in_the_sdr_guest() {
        let request = profile("guest");
        let formats = &request["DeviceProfile"]["DirectPlayProfiles"];
        assert_eq!(formats.as_array().unwrap().len(), 2);
        assert_eq!(formats[0]["VideoCodec"], "msrle");
        assert_eq!(formats[1]["VideoCodec"], "h264");
        assert_eq!(request["EnableTranscoding"], false);
        let original = json!({
            "Id":"aaaa","SupportsDirectPlay":true,"Container":"avi","RunTimeTicks":80_000_000,
            "Bitrate":3_000_000,"Size":3_000_000,
            "MediaStreams":[
                {"Type":"Video","Codec":"msrle","VideoRange":"SDR","VideoRangeType":"SDR","Width":640,"Height":360,"AverageFrameRate":24},
                {"Type":"Audio","Codec":"pcm_s16le","SampleRate":48000,"Channels":2,"BitDepth":16}
            ]
        });
        assert!(supported(&original));
        let mut with_subs = original.clone();
        let streams = with_subs["MediaStreams"].as_array_mut().unwrap();
        streams.reverse();
        streams.insert(
            0,
            json!({"Type":"Subtitle","Codec":"subrip","IsExternal":true,"Index":0}),
        );
        assert!(supported(&with_subs));
        with_subs["MediaStreams"][0]["IsExternal"] = json!(false);
        assert!(!supported(&with_subs));
        with_subs["MediaStreams"][0] = original["MediaStreams"][1].clone();
        assert!(!supported(&with_subs));
        for (path, value) in [
            ("/SupportsDirectPlay", json!(false)),
            ("/Id", json!("")),
            ("/Bitrate", json!(MAX_BITRATE + 1)),
            ("/Size", json!(MAX_MOVIE + 1)),
            ("/MediaStreams/0/VideoRange", json!("HDR")),
            ("/MediaStreams/0/VideoRangeType", json!("HDR10")),
            ("/MediaStreams/0/Width", json!(3840)),
            ("/MediaStreams/0/Codec", json!("hevc")),
            ("/MediaStreams/1/SampleRate", json!(44100)),
        ] {
            let mut source = original.clone();
            *source.pointer_mut(path).unwrap() = value;
            assert!(
                source["SupportsDirectPlay"] != true || !supported(&source),
                "{path}"
            );
            assert!(
                Player(None)
                    .choose(std::slice::from_ref(&source), false)
                    .is_err()
            );
            assert_eq!(
                Player(None).choose(&[source, original.clone()], false),
                Ok(&original)
            );
        }
        let mut other = original.clone();
        other["Id"] = json!("bbbb");
        other["Bitrate"] = json!(2_000_000);
        assert_eq!(
            Player(None).choose(&[original.clone(), other.clone()], false),
            Ok(&original)
        );
        assert_eq!(
            Player(None).choose(&[other, original.clone()], false),
            Ok(&original)
        );
        assert!(Player(None).choose(&[], false).is_err());
    }

    #[test]
    fn prefer_the_largest_compatible_copy_and_allow_an_explicit_720p_choice() {
        let full = json!({"Id":"aa","SupportsDirectPlay":true,"Container":"mp4","RunTimeTicks":80_000_000,
            "Bitrate":3_000_000,"Size":3000000,
            "MediaStreams":[{"Type":"Subtitle","IsExternal":true},{"Type":"Video","Codec":"h264","VideoRangeType":"SDR","Width":1920,"Height":1080,"AverageFrameRate":24,"BitDepth":8,"IsInterlaced":false},
            {"Type":"Audio","Codec":"aac","SampleRate":48000,"Channels":2}]});
        let mut hd = full.clone();
        hd["Id"] = json!("bb");
        hd["MediaStreams"][1]["Width"] = json!(1280);
        hd["MediaStreams"][1]["Height"] = json!(720);
        hd["Bitrate"] = json!(4_000_000);
        let copies = [hd.clone(), full.clone()];
        assert_eq!(Player(None).choose(&copies, false), Ok(&full));
        assert_eq!(Player(None).choose(&copies, true), Ok(&hd));
        assert!(
            Player(None)
                .choose(std::slice::from_ref(&full), true)
                .is_err()
        );
        let mut long = full.clone();
        long["RunTimeTicks"] = json!(108_000_000_000_u64);
        long["Size"] = json!(5_130_791_587_u64);
        assert!(supported(&long));
        assert_eq!(timeline(&long).unwrap().seconds(), 10_800);
        for (path, value) in [
            ("/Size", json!(avc::MAX_BYTES + 1)),
            ("/RunTimeTicks", json!(0)),
            ("/RunTimeTicks", json!(80_000_001)),
            ("/RunTimeTicks", json!(108_010_000_000_u64)),
            ("/MediaStreams/1/BitDepth", json!(10)),
            ("/MediaStreams/1/IsInterlaced", json!(true)),
            ("/MediaStreams/1/VideoRangeType", json!("HDR10")),
            ("/MediaStreams/1/AverageFrameRate", json!(60)),
            ("/MediaStreams/2/Codec", json!("ac3")),
        ] {
            let mut other = full.clone();
            *other.pointer_mut(path).unwrap() = value;
            assert_eq!(Player(None).choose(&[other, hd.clone()], false), Ok(&hd));
        }
    }

    #[test]
    fn two_stereo_tracks_need_distinct_indices_and_compatible_audio() {
        let file = json!({"Id":"aa","Container":"mp4","RunTimeTicks":80_000_000,
            "Bitrate":3_000_000,"Size":3000000,"SupportsDirectPlay":true,
            "MediaStreams":[{"Type":"Subtitle","Index":0,"IsExternal":true},
                {"Type":"Audio","Index":3,"Codec":"aac","SampleRate":48000,"Channels":2},
                {"Type":"Video","Index":1,"Codec":"h264","VideoRangeType":"SDR","Width":1920,
                 "Height":1080,"AverageFrameRate":24,"BitDepth":8},
                {"Type":"Audio","Index":2,"Codec":"aac","SampleRate":48000,"Channels":2}]});
        assert!(supported(&file));
        assert_eq!(audio_pair(&file), Some([2, 3]));
        for (field, value) in [
            ("Index", json!(2)),
            ("Index", Value::Null),
            ("Channels", json!(6)),
            ("Codec", json!("ac3")),
            ("IsExternal", json!(true)),
            ("SampleRate", json!(44100)),
        ] {
            let mut other = file.clone();
            other["MediaStreams"][1][field] = value;
            assert!(!supported(&other));
        }
        let mut third = file.clone();
        third["MediaStreams"]
            .as_array_mut()
            .unwrap()
            .push(file["MediaStreams"][1].clone());
        assert!(!supported(&third));
    }

    #[test]
    fn explain_incompatible_versions_using_their_own_metadata() {
        let mut other = json!({"MediaStreams":[{"Type":"Video","Codec":"hevc","Width":1920}]});
        assert_eq!(
            selection_note(std::slice::from_ref(&other)),
            Some("HEVC playback unavailable")
        );
        other["Bitrate"] = json!(MAX_BITRATE + 1);
        assert_eq!(
            selection_note(std::slice::from_ref(&other)),
            Some("Above the bitrate limit")
        );
        other["MediaStreams"][0]["VideoRangeType"] = json!("HDR10");
        assert_eq!(selection_note(&[other]), Some("HDR10 playback unavailable"));
        assert_eq!(selection_note(&[]), None);
    }
}
