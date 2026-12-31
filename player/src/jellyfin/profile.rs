// SPDX-License-Identifier: GPL-2.0-or-later
//! What Jellyfin hears about the TV: the files that it may send as they are, and what to make of all
//! others. `delivery` decides which of it to ask for, and checks what comes back.
use serde_json::{Value, json};

/// The cable of the TV carries about 90 Mbit/s. The server refuses to send a larger file as it is.
pub(super) const LIMIT: u32 = 100_000_000;

/// Pictures that the server makes anew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Made {
    /// Up to 4K. The decoder takes that only in HEVC, and not every server is fast enough for it.
    Large,
    /// Up to 1080p in H.264, for which every server has an encoder.
    Full,
}

impl Made {
    /// One codec at a time. Jellyfin 12.4 applies the smallest bounds of all listed codecs to the
    /// picture, whichever it then uses. With H.264 beside it, HEVC would shrink to 1080p.
    fn codec(self) -> &'static str {
        match self {
            Self::Large => "hevc",
            Self::Full => "h264",
        }
    }

    /// The visible size and the rate. H.264 rounds 1080 lines to 1088 coded ones, the last size that
    /// the TV accepts at 60 pictures per second.
    pub fn bounds(self) -> [u32; 3] {
        match self {
            Self::Large => [3840, 2160, 60],
            Self::Full => [1920, 1080, 60],
        }
    }

    /// Two thirds of the cable for 4K. An encoder in a graphics chip uses all of it, and the peaks
    /// and the sound need room, too.
    pub fn limit(self) -> u32 {
        match self {
            Self::Large => 60_000_000,
            Self::Full => LIMIT,
        }
    }
}

/// For a film. `made` is nothing if its own pictures stay, and `direct` is the container in which it
/// may come as it is.
pub(super) fn film(made: Option<Made>, direct: Option<&str>, vp9: bool) -> Value {
    let original = if vp9 { "vp9" } else { "h264,hevc" };
    let offered = match (made, vp9) {
        (Some(made), _) => made.codec(),
        (None, true) => "h264,vp9",
        (None, false) => original,
    };
    let limit = made.map_or(LIMIT, Made::limit);
    let mut result = json!({
        "Name":"Lumo Player", "MaxStaticBitrate":limit, "MaxStreamingBitrate":limit,
        "SubtitleProfiles":[{"Format":"srt","Method":"External"}],
        "DirectPlayProfiles":[],
        "TranscodingProfiles":[{
            "Type":"Video","Context":"Streaming","Container":"mkv","Protocol":"http",
            "AudioCodec":"ac3,aac,eac3","VideoCodec":offered,
            "MaxAudioChannels":"6","CopyTimestamps":true
        }]
    });
    if let Some(made) = made {
        // Jellyfin 12.4 uses codec conditions to constrain the actual
        // stream URL. PlaybackInfo's MaxHeight alone left 1280 rows.
        let names = ["Width", "Height", "VideoFramerate"];
        let limits = names
            .iter()
            .zip(made.bounds())
            .map(|(name, bound)| {
                json!({
                    "Condition":"LessThanEqual", "Property":name,
                    "Value":bound.to_string(), "IsRequired":true
                })
            })
            .collect::<Vec<_>>();
        result["CodecProfiles"] =
            json!([{"Type":"Video","Codec":made.codec(),"Conditions":limits}]);
    }
    if let Some(container) = direct {
        result["DirectPlayProfiles"] = json!([{"Type":"Video","Container":container,"VideoCodec":original,"AudioCodec":"aac,ac3,eac3"}]);
    }
    result
}

/// For unsupported formats and books, keep requesting a stereo AAC stream.
pub(super) fn song(rate: u32, direct: bool) -> Value {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_new_picture_has_bounds_and_only_for_its_own_codec() {
        for (made, codec, sides, limit) in [
            (Made::Full, "h264", ["1920", "1080"], 100_000_000),
            (Made::Large, "hevc", ["3840", "2160"], 60_000_000),
        ] {
            let v = film(Some(made), None, false);
            assert_eq!(v["TranscodingProfiles"][0]["VideoCodec"], codec);
            assert_eq!(v["CodecProfiles"].as_array().unwrap().len(), 1);
            let rule = &v["CodecProfiles"][0];
            assert_eq!(rule["Codec"], codec);
            for (n, (name, side)) in ["Width", "Height"].iter().zip(sides).enumerate() {
                assert_eq!(rule["Conditions"][n]["Property"], *name);
                assert_eq!(rule["Conditions"][n]["Value"], side);
            }
            assert_eq!(v["MaxStreamingBitrate"], limit);
        }
        for direct in [None, Some("mp4")] {
            let v = film(None, direct, false);
            assert!(v.get("CodecProfiles").is_none());
            assert_eq!(v["MaxStaticBitrate"], LIMIT);
        }
        assert_eq!(song(128_000, false)["DirectPlayProfiles"], json!([]));
    }

    #[test]
    fn the_decoder_takes_what_the_server_is_asked_for() {
        use lumo_line::cast::video::Code;
        for (made, code) in [(Made::Full, Code::H264), (Made::Large, Code::Hevc)] {
            let [width, height, rate] = made.bounds().map(|n| n as u16);
            assert_eq!(code.rate([width, height]), Some(rate));
        }
    }
}
