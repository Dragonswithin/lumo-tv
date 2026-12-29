// SPDX-License-Identifier: GPL-2.0-or-later
//! HEVC, VP9 and VP8 besides H.264: what an app hears before it chooses a stream, and what the
//! player gets of one.
use super::*;
use lumo_line::cast::video::Code;
use video::size::tests::{HD, UHD};

/// Codec and profile as the receiver names them.
const H264_HIGH: (i32, i32) = (1, 4);
const VP9_0: (i32, i32) = (7, 13);
/// The question about "vp9" with a size and a rate.
const VP9: (i32, i32) = (7, 0);
const VP9_2: (i32, i32) = (7, 15);
const VP8: (i32, i32) = (6, 12);
const HEVC_MAIN: (i32, i32) = (8, 21);
const HEVC_MAIN_10: (i32, i32) = (8, 22);

/// A key picture of 3840x2160 with 8 bits, up to its size.
const KEY: [u8; 9] = [0x82, 0x49, 0x83, 0x42, 0x00, 0xef, 0xf0, 0x86, 0xf0];

fn configure(t: &Trial, (codec, profile): (i32, i32)) -> bool {
    let mut config = video::Config {
        id: 0,
        codec,
        profile,
        additional: null_mut(),
        extra: Bytes::default(),
        encryption: 0,
    };
    unsafe { picture_config(t.video, ptr(&mut config)) }
}

/// A running stream with pictures of this code. The player has heard of it.
fn play(kind: (i32, i32), code: Code) -> Trial {
    let mut t = Trial::new();
    unsafe { stop(t.backend) };
    assert_eq!(t.take().kind, Kind::Stop);
    assert!(configure(&t, kind));
    assert!(unsafe { start(t.backend, 0) });
    let mut next = || t.base.take().unwrap().unwrap();
    assert_eq!(next(), Message::new(2, Kind::Start, 0));
    // It goes on with the same backend, so this is a seek.
    assert_eq!(next(), Message::of_code_since(2, 1, code));
    t.shapes.clear();
    t
}

fn send(t: &mut Trial, pts: i64, bytes: &[u8]) -> i32 {
    unsafe { push(t.video, ptr(&mut Packet::new(pts, bytes))) }
}

#[test]
fn an_app_hears_which_levels_of_a_code_play() {
    let can = |(codec, profile), level| supports_video(codec, profile, level);
    for (kind, levels, too_high) in [
        (H264_HIGH, [0, 40, 42], 50),
        (VP9_0, [0, 50, 51], 52),
        // It has no levels.
        (VP8, [0, 0, 0], 1),
        ((6, 0), [0, 0, 0], 1),
        // An ordinary movie in 4K can be called 5.2 or 6.2.
        (HEVC_MAIN, [0, 120, 153], 255),
        (HEVC_MAIN_10, [0, 156, 186], 255),
    ] {
        assert!(levels.iter().all(|&level| can(kind, level)), "{kind:?}");
        assert!(!can(kind, too_high), "{kind:?}");
        assert!(!can(kind, -1), "{kind:?}");
    }
    // VP9 with other colors or 10 bits, HEVC as a single picture, AV1, Dolby Vision, nothing.
    let others = [(7, 14), VP9_2, (8, 0), (8, 23), (11, 24), (9, 17), (0, 0)];
    for kind in others {
        assert!(!can(kind, 0), "{kind:?}");
    }
    // A profile only counts together with its own codec.
    assert!(!can((1, 21), 0) && !can((8, 4), 0) && !can((7, 21), 0) && !can((6, 13), 0));
}

#[test]
fn only_a_tv_with_dolby_vision_promises_it() {
    let (uhd, hd) = ([3840, 2160], [1920, 1080]);
    // Up to 4K with 30 pictures per second, by a level and by numbers.
    for level in [0, 1, 6, 7] {
        assert!(reaches(DOLBY_VISION, level, true), "{level}");
    }
    assert!(!reaches(DOLBY_VISION, 8, true) && !reaches(DOLBY_VISION, 0, false));
    let can = |size, rate, tv| keeps_up(DOLBY_VISION, size, rate, tv);
    assert!(can(uhd, 23.976, true) && can(uhd, 30.0, true) && can(hd, 29.97, true));
    assert!(!can(uhd, 50.0, true) && !can(hd, 50.0, true) && !can(hd, 59.94, true));
    assert!(!can(uhd, 23.976, false));
    assert_eq!(code(DOLBY_VISION, true), Some(Code::Hevc));
    // Those with another picture below, and the ones in H.264. Another codec stays what it is.
    for kind in [(10, 17), (10, 18), (10, 20), (9, 19), (9, 17)] {
        assert_eq!(code(kind, true), None, "{kind:?}");
    }
    assert!(reaches(HEVC_MAIN_10, 156, true) && keeps_up(HEVC_MAIN_10, uhd, 60.0, true));
    assert!(!keeps_up(HEVC_MAIN_10, uhd, 120.0, true));
    // Nobody has said so here, so the receiver hears no.
    assert!(!supports_video(10, 19, 6) && !configure(&Trial::new(), DOLBY_VISION));
}

#[test]
fn an_app_hears_how_many_pictures_of_a_size_play() {
    let can = |(codec, profile), size, rate| plays_smoothly(codec, profile, size, rate);
    let (uhd, hd) = ([3840, 2160], [1920, 1080]);
    // The receiver has asked for level 5.1 before the second and the third of these.
    for vp9 in [VP9, VP9_0] {
        for rate in [23.976, 25.0, 29.97, 30.0] {
            assert!(can(vp9, uhd, rate));
        }
        for rate in [50.0, 59.94, 60.0] {
            assert!(can(vp9, [2560, 1440], rate));
            assert!(!can(vp9, uhd, rate));
        }
        assert!(!can(vp9, uhd, 30.01));
        assert!(!can(vp9, [2560, 1440], 60.01));
        assert!(!can(vp9, [2560, 1441], 60.0));
        assert!(can(vp9, hd, 60.0));
    }
    assert!(can(HEVC_MAIN_10, uhd, 23.976) && can(HEVC_MAIN, uhd, 60.0));
    assert!(can(H264_HIGH, hd, 60.0) && !can(H264_HIGH, uhd, 24.0));
    assert!(can(VP8, hd, 30.0) && !can(VP8, hd, 60.0) && !can(VP8, uhd, 24.0));
    // A movie from a phone may stand upright, but not in H.264, and in HEVC not in 4K.
    assert!(can(VP9, [1080, 1920], 60.0) && !can(H264_HIGH, [1080, 1920], 30.0));
    assert!(can(HEVC_MAIN, [1440, 2560], 30.0) && !can(HEVC_MAIN, [2160, 3840], 24.0));
    // Many questions name no size.
    assert!(can(VP9, [0, 0], 0.0) && can(H264_HIGH, [0, 0], 0.0));
    assert!(!can(HEVC_MAIN, uhd, 9999.0) && !can(HEVC_MAIN, hd, f64::NAN));
    // These do not even fit into the numbers of a message.
    assert!(!can(HEVC_MAIN, [99_999, 2160], 24.0) && !can(HEVC_MAIN, [-1, 2160], 24.0));
    for rate in [-1.0, f64::NEG_INFINITY, f64::INFINITY] {
        assert!(!can(VP9, hd, rate));
    }
    assert!(!can(VP9_2, hd, 24.0) && !can(VP9_2, uhd, 30.0));
}

#[test]
fn the_player_hears_the_code_first_and_a_size_before_its_picture() {
    let mut t = play(HEVC_MAIN_10, Code::Hevc);
    let picture = [UHD, &[0, 0, 1, 38, 1, 9]].concat();
    assert_eq!(send(&mut t, 0, &picture), SUCCESS);
    let sent = t.take();
    assert_eq!((sent.kind, &sent.data), (Kind::Picture, &picture));
    assert_eq!(t.shapes, [Some([3840, 2160])]);
    tick(&mut t.tasks);
    assert_eq!(t.picture.data.events, [Event::Size([3840, 2160])]);

    let mut t = play(VP9_0, Code::Vp9);
    assert_eq!(send(&mut t, 0, &KEY), SUCCESS);
    // This one only shows an earlier picture. The connection carries no less than four bytes.
    assert_eq!(send(&mut t, 33_333, &[0x88]), SUCCESS);
    assert_eq!(t.take().data, KEY);
    assert_eq!(t.take().data, [0x88, 0, 0, 0]);
    assert_eq!(t.shapes, [Some([3840, 2160])]);
    // A guess about the profile that turns out wrong.
    assert_eq!(send(&mut t, 66_667, &[0x92, 0x49, 0x83, 0x42]), FAILED);
    assert_eq!(t.take(), Message::new(2, Kind::Failed, 0));
}

#[test]
fn the_sound_next_to_4k_may_be_further_ahead() {
    let mut t = play(VP9_0, Code::Vp9);
    assert_eq!(send(&mut t, 0, &KEY), SUCCESS);
    assert_eq!(t.take().kind, Kind::Picture);
    // Each has 20 ms.
    for (pts, expected) in [(400_000, SUCCESS), (680_000, SUCCESS), (681_000, PENDING)] {
        let mut sound = Packet::new(pts, &[0; 3840]);
        assert_eq!(unsafe { push(t.audio, ptr(&mut sound)) }, expected);
        assert_eq!(t.take().kind, Kind::Sound);
    }
    t.tell(2, Kind::Clock, 1_000);
    tick(&mut t.tasks);
    assert_eq!(t.sound.data.events, [Event::Complete(SUCCESS)]);
}

#[test]
fn a_mirrored_screen_changes_its_size_with_a_picture_that_stands_for_itself() {
    let mut t = play(VP8, Code::Vp8);
    let key = |[width, height]: [u16; 2]| {
        let sides = [width.to_le_bytes(), height.to_le_bytes()].concat();
        [&[0x10, 2, 0, 0x9d, 0x01, 0x2a][..], &sides, &[7; 3]].concat()
    };
    let later = vec![0x31, 1, 0, 9, 9];
    let pictures = [key([1280, 720]), later, key([1280, 720]), key([854, 480])];
    for (i, picture) in (0..).zip(pictures) {
        assert_eq!(send(&mut t, i * 33_333, &picture), SUCCESS);
        assert_eq!(t.take().data, picture);
    }
    assert_eq!(t.shapes, [Some([1280, 720]), Some([854, 480])]);
}

#[test]
fn a_size_beyond_the_decoder_reaches_the_base_and_an_impossible_one_ends_the_movie() {
    let key = |size: [u8; 5]| [&KEY[..4], &size].concat();
    let mut t = play(VP9_0, Code::Vp9);
    // 4096x2304. The base knows its limits.
    assert_eq!(
        send(&mut t, 0, &key([0x00, 0xff, 0xf0, 0x8f, 0xf0])),
        SUCCESS
    );
    assert_eq!(t.take().kind, Kind::Picture);
    assert_eq!(t.shapes, [Some([4096, 2304])]);
    // 7680x4320. No message can say that, and only the base would have a decoder.
    assert_eq!(
        send(&mut t, 33_333, &key([0x01, 0xdf, 0xf1, 0x0d, 0xf0])),
        FAILED
    );
    assert_eq!(t.take(), Message::new(2, Kind::Failed, 0));
    assert_eq!(send(&mut t, 66_666, &KEY), FAILED);
    assert!(t.takes_nothing() && t.shapes.len() == 1);
    unsafe { stop(t.backend) };
    assert_eq!(t.take(), Message::new(2, Kind::Stop, 0));
    assert!(unsafe { start(t.backend, 0) });
    assert_eq!(t.take(), Message::new(3, Kind::Start, 0));
    assert_eq!(send(&mut t, 0, &KEY), SUCCESS);
    assert_eq!(t.take().kind, Kind::Picture);
}

#[test]
fn another_code_needs_another_stream() {
    let mut t = Trial::new();
    // The stream is H.264. Its next part can have other parameter sets.
    assert!(configure(&t, H264_HIGH));
    assert!(!configure(&t, HEVC_MAIN) && !configure(&t, VP9_0));
    assert_eq!(send(&mut t, 0, HD), SUCCESS);
    assert_eq!(t.take().kind, Kind::Picture);
    unsafe { stop(t.backend) };
    assert!(configure(&t, VP9_0));
    // Never one that the decoder does not have, whatever comes with it.
    assert!(!configure(&t, VP9_2) && !configure(&t, (11, 24)));
}
