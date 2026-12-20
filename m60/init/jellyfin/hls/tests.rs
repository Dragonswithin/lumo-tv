// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;

const DIR: &str = "/videos/ab-cd/";
const LIST: &str = "#EXTM3U
#EXT-X-PLAYLIST-TYPE:VOD
#EXT-X-VERSION:7
#EXT-X-TARGETDURATION:3
#EXT-X-MEDIA-SEQUENCE:0
#EXT-X-MAP:URI=\"hls1/main/-1.mp4?clip=1\"
#EXTINF:3.000000, nodesc
hls1/main/0.mp4
#EXTINF:3.000000, nodesc
hls1/main/1.mp4
#EXTINF:2.000000, nodesc
hls1/main/2.mp4
#EXT-X-ENDLIST
";

#[test]
fn single_rendition_only_for_matching_item_and_verified_output_profile() {
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=2000000,VIDEO-RANGE=SDR,CODECS=\"avc1.424029,mp4a.40.2\",RESOLUTION=1280x720,FRAME-RATE=24\nmain.m3u8?item=1\n";
    assert_eq!(directory("/videos/ab-cd/master.m3u8", "abcd").unwrap(), DIR);
    assert!(directory("/videos/abcd/master.m3u8", "abce").is_err());
    assert_eq!(
        variant(DIR, master).unwrap().as_str(),
        "/videos/ab-cd/main.m3u8?item=1"
    );
    for (from, to) in [
        ("SDR", "PQ"),
        ("avc1", "hvc1"),
        ("1280x720", "1920x1080"),
        ("main.m3u8", "/videos/abcd/main.m3u8"),
        ("main.m3u8", "https://example.com/main.m3u8"),
    ] {
        assert!(variant(DIR, &master.replace(from, to)).is_err());
    }
    let profile = profile("viewer", "source");
    assert_eq!(profile["EnableTranscoding"], true);
    assert_eq!(profile["EnableDirectPlay"], false);
    assert_eq!(profile["AllowVideoStreamCopy"], false);
}

#[test]
fn complete_short_vod_rejects_gaps_duplicates_discontinuities_and_partial_tail() {
    let queue = playlist(DIR, LIST).unwrap();
    assert_eq!(queue.len(), 4);
    assert_eq!(queue[0].as_str(), "/videos/ab-cd/hls1/main/-1.mp4?clip=1");
    for (from, to) in [
        ("#EXT-X-ENDLIST", ""),
        ("#EXT-X-MAP", "ignored"),
        ("main/1", "main/0"),
        ("main/1", "main/2"),
        ("2.000000", "0.021"),
        ("2.000000", "1.000000"),
        ("#EXT-X-ENDLIST", "#EXT-X-DISCONTINUITY\n#EXT-X-ENDLIST"),
    ] {
        assert!(playlist(DIR, &LIST.replace(from, to)).is_err());
    }
}

#[test]
fn convertible_original_is_not_mixed_with_direct_play_profiles() {
    let hdr = json!({"Id":"abcd","Container":"mp4","RunTimeTicks":80_000_000,
        "MediaStreams":[{"Type":"Video","Codec":"hevc","Width":3840,"Height":2160,
                         "BitDepth":10,"AverageFrameRate":24.0,"VideoRangeType":"HDR10"},
                        {"Type":"Audio","Channels":2,"SampleRate":48000}]});
    assert!(candidate(std::slice::from_ref(&hdr)).is_some());
    assert!(candidate(&[hdr.clone(), hdr.clone()]).is_none());
    let mut longer = hdr;
    longer["RunTimeTicks"] = json!(3600_000_000_u64);
    assert!(candidate(&[longer]).is_none());
}
