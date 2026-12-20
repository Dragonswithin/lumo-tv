// SPDX-License-Identifier: GPL-2.0-or-later
//! Single-rendition fragmented MP4 on the fixed lab Jellyfin server.
//! A short synthetic original allows us to exercise actual server
//! conversion and delivery separately from Direct Play.
use super::{BAD_REPLY, UNSUPPORTED, identifier, wire::Request};
use crate::Result;
use serde_json::{Value, json};
use std::{collections::VecDeque, ops::Range};
use zeroize::Zeroizing;

const PLAYLIST: usize = 48 * 1024;
const MAX_CLIP: usize = 12 * 1024 * 1024;
const BAD_LIST: &str = "Unsupported conversion playlist.";
const BAD_MEDIA: &str = "Incomplete conversion segment.";
pub(super) const REASON: &str = "4K HDR10 requires conversion to SDR.";

// Never use a transcode in preference to an edition we can play locally.
// The first conversion profile only covers the eight-second lab original.
pub(super) fn candidate(sources: &[Value]) -> Option<&Value> {
    let [s] = sources else {
        return None;
    };
    let streams = s["MediaStreams"].as_array()?;
    let video = streams.iter().find(|v| v["Type"] == "Video")?;
    (s["RunTimeTicks"] == 80_000_000
        && s["Container"] == "mp4"
        && video["Codec"] == "hevc"
        && video["Width"] == 3840
        && video["Height"] == 2160
        && video["VideoRangeType"] == "HDR10"
        && video["BitDepth"] == 10
        && video["AverageFrameRate"].as_f64() == Some(24.0)
        && video["IsInterlaced"] != true
        && streams
            .iter()
            .any(|a| a["Type"] == "Audio" && a["Channels"] == 2 && a["SampleRate"] == 48000)
        && identifier(&s["Id"]).is_ok())
    .then_some(s)
}

pub(super) fn profile(user: &str, id: &str) -> Value {
    let mut request = super::profile(user);
    request["MediaSourceId"] = json!(id);
    request["EnableDirectPlay"] = json!(false);
    request["EnableTranscoding"] = json!(true);
    request["AllowVideoStreamCopy"] = json!(false);
    request["AllowAudioStreamCopy"] = json!(false);
    request["MaxAudioChannels"] = json!(2);
    request["MaxStreamingBitrate"] = json!(6_000_000);
    let device = &mut request["DeviceProfile"];
    device["MaxStreamingBitrate"] = json!(6_000_000);
    device["TranscodingProfiles"] = json!([{
        "Type":"Video","Context":"Streaming","Container":"mp4",
        "Protocol":"hls","AudioCodec":"aac","VideoCodec":"h264",
        "MaxAudioChannels":"2","SegmentLength":3,"MinSegments":1
    }]);
    if let Some(rules) = device["CodecProfiles"][0]["Conditions"].as_array_mut() {
        for rule in rules {
            match rule["Property"].as_str() {
                Some("Width") => rule["Value"] = json!("1280"),
                Some("Height") => rule["Value"] = json!("720"),
                _ => {}
            }
        }
    }
    request
}

type Path = Zeroizing<String>;

// The server may use dashed IDs in its paths and plain hexadecimal in
// PlaybackInfo. No foreign origin, parent directory, redirect or key URL.
fn directory(path: &str, item: &str) -> Result<String> {
    let id = path
        .strip_prefix("/videos/")
        .and_then(|s| s.split_once('/'))
        .map(|(id, _)| id)
        .ok_or(BAD_LIST)?;
    if id.is_empty() || id.len() > 36 || id.replace('-', "") != item.replace('-', "") {
        return Err(BAD_LIST);
    }
    Ok(format!("/videos/{id}/"))
}

fn resource(directory: &str, value: &str, expected: &str) -> Result<Path> {
    if value.len() > 4096
        || !value
            .bytes()
            .all(|c| c.is_ascii_graphic() && !matches!(c, b'#' | b'\\' | b'"'))
    {
        return Err(BAD_LIST);
    }
    let local = value.strip_prefix(directory).unwrap_or(value);
    if local.split('?').next() != Some(expected) {
        return Err(BAD_LIST);
    }
    Ok(Zeroizing::new(format!("{directory}{local}")))
}

fn variant(directory: &str, list: &str) -> Result<Path> {
    let mut lines = list.lines().filter(|line| !line.is_empty());
    if lines.next() != Some("#EXTM3U") {
        return Err(BAD_LIST);
    }
    let attrs = lines
        .next()
        .and_then(|line| line.strip_prefix("#EXT-X-STREAM-INF:"))
        .ok_or(BAD_LIST)?;
    if !["VIDEO-RANGE=SDR", "RESOLUTION=1280x720", "FRAME-RATE=24"]
        .iter()
        .all(|a| attrs.split(',').any(|field| field == *a))
        || !attrs.contains("CODECS=\"avc1.")
        || !attrs.contains(",mp4a.40.2\"")
    {
        return Err(BAD_LIST);
    }
    let path = resource(directory, lines.next().ok_or(BAD_LIST)?, "main.m3u8")?;
    if lines.next().is_some() {
        return Err(BAD_LIST);
    }
    Ok(path)
}

fn playlist(directory: &str, list: &str) -> Result<VecDeque<Path>> {
    let mut lines = list.lines().filter(|line| !line.is_empty());
    if lines.next() != Some("#EXTM3U") {
        return Err(BAD_LIST);
    }
    let mut queue = VecDeque::new();
    let mut duration = 0u32;
    let mut segment = None;
    let mut ended = false;
    let mut vod = false;
    for line in lines {
        if ended {
            return Err(BAD_LIST);
        }
        if let Some(url) = line
            .strip_prefix("#EXT-X-MAP:URI=\"")
            .and_then(|v| v.strip_suffix('"'))
        {
            if !queue.is_empty() || segment.is_some() {
                return Err(BAD_LIST);
            }
            queue.push_back(resource(directory, url, "hls1/main/-1.mp4")?);
        } else if let Some(value) = line.strip_prefix("#EXTINF:") {
            if segment.is_some() || queue.is_empty() || queue.len() > 8 {
                return Err(BAD_LIST);
            }
            let (value, _) = value.split_once(',').ok_or(BAD_LIST)?;
            let seconds = value.parse::<f64>().map_err(|_| BAD_LIST)?;
            if !matches!(seconds, 1.0 | 2.0 | 3.0) {
                return Err(BAD_LIST);
            }
            segment = Some(seconds as u32);
        } else if !line.starts_with('#') {
            duration += segment.take().ok_or(BAD_LIST)?;
            let filename = format!("hls1/main/{}.mp4", queue.len() - 1);
            queue.push_back(resource(directory, line, &filename)?);
        } else {
            match line {
                "#EXT-X-PLAYLIST-TYPE:VOD" => vod = true,
                "#EXT-X-VERSION:7" | "#EXT-X-TARGETDURATION:3" | "#EXT-X-MEDIA-SEQUENCE:0" => {}
                "#EXT-X-ENDLIST" => ended = true,
                _ => return Err(BAD_LIST),
            }
        }
    }
    if !ended || !vod || segment.is_some() || duration != 8 {
        return Err(BAD_LIST);
    }
    Ok(queue)
}

fn list(req: &Request, token: &str, path: &Path) -> Result<Zeroizing<String>> {
    let data = req.http(token, path, None, PLAYLIST)?;
    Ok(Zeroizing::new(
        String::from_utf8(data).map_err(|_| BAD_LIST)?,
    ))
}

pub(super) struct Stream {
    queue: VecDeque<Path>,
    cached: Vec<u8>,
    received: usize,
}

impl Stream {
    pub(super) fn open(req: &Request, token: &str, item: &str, source: &Value) -> Result<Self> {
        if source["SupportsTranscoding"] != true
            || source["TranscodingContainer"] != "mp4"
            || source["TranscodingSubProtocol"] != "hls"
        {
            return Err(UNSUPPORTED);
        }
        let url = source["TranscodingUrl"].as_str().ok_or(BAD_REPLY)?;
        let dir = directory(url, item)?;
        let master = resource(&dir, url, "master.m3u8")?;
        let path = variant(&dir, &list(req, token, &master)?)?;
        let queue = playlist(&dir, &list(req, token, &path)?)?;
        println!("LUMO HLS 4K HDR10 to 720p SDR {} segments", queue.len() - 1);
        Ok(Self {
            queue,
            cached: Vec::new(),
            received: 0,
        })
    }

    // Download only when the demuxer reaches the next boundary. Keep the
    // compressed prefix of this short clip for seeking. Check the actual
    // samples, frame timestamps and color metadata in the ARM decoder.
    pub(super) fn read(&mut self, req: &Request, token: &str, span: Range<u64>) -> Result<Vec<u8>> {
        let start = usize::try_from(span.start).map_err(|_| BAD_MEDIA)?;
        let end = usize::try_from(span.end).map_err(|_| BAD_MEDIA)?;
        if start > self.cached.len() || end <= start {
            return Err(BAD_MEDIA);
        }
        if start == self.cached.len()
            && let Some(path) = self.queue.pop_front()
        {
            let init = self.received == 0;
            let limit = if init { 64 * 1024 } else { 4 * 1024 * 1024 };
            let data = req.http(token, &path, None, limit.min(MAX_CLIP - self.cached.len()))?;
            let tag = if init { b"ftyp" } else { b"styp" };
            if data.get(4..8) != Some(tag.as_slice()) {
                return Err(BAD_MEDIA);
            }
            self.cached.extend_from_slice(&data);
            if !init {
                println!("LUMO HLS segment {} {} bytes", self.received, data.len());
            }
            self.received += 1;
        }
        Ok(self.cached[start..end.min(self.cached.len())].to_vec())
    }
}

#[cfg(test)]
mod tests;
