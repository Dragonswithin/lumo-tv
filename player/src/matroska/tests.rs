// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use std::io::{Cursor, Read};

fn field(id: u32, bytes: &[u8]) -> Vec<u8> {
    let mut data = id
        .to_be_bytes()
        .into_iter()
        .skip_while(|b| *b == 0)
        .collect::<Vec<_>>();
    assert!(bytes.len() < 127);
    data.push(0x80 | bytes.len() as u8);
    data.extend(bytes);
    data
}

fn cluster(time: u8, unknown: bool) -> Vec<u8> {
    let timestamp = field(0xe7, &[time]);
    let first = field(0xa3, &[0x81, 0, 1, 0x80, b'a']);
    let second = field(
        0xa0,
        &[
            field(0xa1, &[0x81, 0xff, 0xfe, 0, b'b']),
            field(0xfb, &[0xff]),
        ]
        .concat(),
    );
    let ignored = field(0xa3, &[0x82, 0, 1, 0x80, b'c']);
    let mut result = field(CLUSTER, &[timestamp, first, ignored, second].concat());
    if unknown {
        result[4] = 0xff;
    }
    result
}

fn document(extra: &[u8]) -> Vec<u8> {
    let header = field(0x1a45dfa3, &field(0x4282, b"matroska"));
    let video = field(0xe0, &[field(0xb0, &[1, 64]), field(0xba, &[180])].concat());
    let track = field(
        0xae,
        &[
            field(0xd7, &[1]),
            field(0x83, &[1]),
            field(0x86, b"V_MPEG4/ISO/AVC"),
            video,
            extra.to_vec(),
        ]
        .concat(),
    );
    let tracks = field(TRACKS, &track);
    let mut segment = field(SEGMENT, &[]);
    segment[4] = 0xff;
    [
        header,
        segment,
        tracks,
        cluster(10, true),
        cluster(20, false),
    ]
    .concat()
}

fn stream(source: impl Read + Send + 'static) -> Data {
    Data::Stream {
        stream: Box::new(source),
        video_converted: false,
        zero: Duration::from_secs(1),
    }
}
#[test]
fn unknown_sizes_and_signed_timestamps_keep_file_order() {
    let mut film = Movie::open(stream(Cursor::new(document(&[])))).unwrap();
    assert!(!film.can_seek());
    assert_eq!(
        film.seek(Duration::ZERO).unwrap_err().kind(),
        ErrorKind::Unsupported
    );
    for (mark, key, byte) in [
        (11, true, b'a'),
        (8, false, b'b'),
        (21, true, b'a'),
        (18, false, b'b'),
    ] {
        let data = film.packet().unwrap().unwrap();
        assert_eq!(data.key, key);
        assert_eq!(data.bytes(), [byte]);
        assert_eq!(data.pts, 1_000_000_000 + mark * 1_000_000);
    }
    assert!(film.packet().unwrap().is_none());
}
#[test]
fn sizes_and_track_transforms_cannot_escape_their_parent() {
    for data in [
        field(0x6d80, &[]),
        field(0x23e383, &[0, 1]),
        field(0x23314f, &2_f32.to_be_bytes()),
    ] {
        assert!(Movie::open(stream(Cursor::new(document(&data)))).is_err());
    }
    let mut data = document(&[]);
    data.pop();
    let mut film = Movie::open(stream(Cursor::new(data))).unwrap();
    for _ in 0..3 {
        film.packet().unwrap().unwrap();
    }
    assert!(film.packet().is_err());
    for bytes in [&[0][..], &[0xff, 0xff], &[0xa3, 0x82, 0], &[0xa3, 0x40]] {
        assert!(Fields::read(bytes).is_err());
    }
    let mut film = Movie::open(Data::File {
        file: Box::new(Cursor::new(document(&[]))),
        sound: None,
    })
    .unwrap();
    assert!(film.can_seek());
    assert!(film.seek(Duration::from_secs(60)).is_err());
    film.seek(Duration::ZERO).unwrap();
    assert_eq!(film.packet().unwrap().unwrap().bytes(), b"a");
}
#[test]
fn a_broken_http_stream_is_not_a_clean_movie_end() {
    struct Cut;
    impl Read for Cut {
        fn read(&mut self, _: &mut [u8]) -> Result<usize> {
            Err(ErrorKind::UnexpectedEof.into())
        }
    }
    let mut movie = Movie::open(stream(Cursor::new(document(&[])).chain(Cut))).unwrap();
    for _ in 0..4 {
        movie.packet().unwrap().unwrap();
    }
    assert!(movie.packet().is_err());
}
#[test]
fn cues_only_point_to_the_selected_video() {
    let point = |n: u8, t: u8, offset: u8| {
        let places = field(0xb7, &[field(0xf7, &[n]), field(0xf1, &[offset])].concat());
        field(0xbb, &[field(0xb3, &[t]), places].concat())
    };
    let data = [point(2, 5, 7), point(1, 10, 9), point(1, 25, 50)].concat();
    assert_eq!(index(&data, 1).unwrap(), [(10, 9), (25, 50)]);
    assert!(index(&[data, point(1, 1, 5)].concat(), 1).is_err());
}

#[test]
fn vp9_track_checks_size_speed_crop_and_colour() {
    let check = |more: Vec<u8>, ns: u32| {
        let video = field(
            0xe0,
            &[
                field(0xb0, &3840u16.to_be_bytes()),
                field(0xba, &2160u16.to_be_bytes()),
                more,
            ]
            .concat(),
        );
        let track = field(
            0xae,
            &[
                field(0xd7, &[1]),
                field(0x83, &[1]),
                field(0x86, b"V_VP9"),
                field(0x23e383, &ns.to_be_bytes()),
                video,
            ]
            .concat(),
        );
        Tracks::read(&track, Selection::File(None))
    };
    let normal = 33_333_333;
    assert!(check(vec![], normal).is_ok());
    assert!(check(field(0x55b0, &field(0x55ba, &[1])), normal).is_ok());
    assert!(check(vec![], 16_666_667).is_err());
    for extra in [
        field(0x54b0, &[1]),
        field(0x54bb, &[1]),
        field(0x7670, &[]),
        field(0x55b0, &field(0x55b2, &[10])),
        field(0x55b0, &field(0x55ba, &[16])),
        field(0x55b0, &field(0x55ba, &[18])),
        field(0x55b0, &field(0x55bb, &[9])),
    ] {
        assert_eq!(
            check(extra, normal).unwrap_err().kind(),
            ErrorKind::Unsupported
        );
    }
}

fn camera_file(webm: bool, audio: &[u8], extra: &[u8]) -> Vec<u8> {
    let header = field(
        0x1a45dfa3,
        &field(0x4282, if webm { b"webm" } else { b"matroska" }),
    );
    let mut segment = field(SEGMENT, &[]);
    segment[4] = 0xff;
    let track = |n, codec: &[u8], more: &[u8]| {
        field(
            0xae,
            &[
                field(0xd7, &[n]),
                field(0x83, &[n]),
                field(0x86, codec),
                more.to_vec(),
            ]
            .concat(),
        )
    };
    let video = field(
        0xe0,
        &[field(0xb0, &[1, 64]), field(0xba, &[180]), extra.to_vec()].concat(),
    );
    let video = track(1, if webm { b"V_VP9" } else { b"V_MPEG4/ISO/AVC" }, &video);
    let tracks = field(TRACKS, &[track(2, audio, &[]), video].concat());
    [header, segment, tracks, cluster(10, false)].concat()
}

#[test]
fn home_video_uses_the_first_sound_only_when_requested() {
    let file = || Box::new(Cursor::new(camera_file(false, b"A_AAC", &[])));
    for sound in [HomeSound::Preview, HomeSound::First, HomeSound::None] {
        let (mut m, unheard) = Movie::home(file(), sound).unwrap();
        assert!(!unheard);
        assert_eq!(m.tracks.sound.is_none(), sound == HomeSound::None);
        let mut heard = Vec::new();
        while let Some(p) = m.packet().unwrap() {
            heard.extend_from_slice(p.bytes());
        }
        assert_eq!(
            heard,
            if sound == HomeSound::None {
                &b"ab"[..]
            } else {
                &b"acb"[..]
            }
        );
    }
}

#[test]
fn home_webm_keeps_the_picture_without_trying_to_play_opus() {
    let file = || Box::new(Cursor::new(camera_file(true, b"A_OPUS", &[])));
    let (movie, unheard) = Movie::home(file(), HomeSound::Preview).unwrap();
    assert!(unheard && movie.tracks.sound.is_none());
    assert!(Movie::home(file(), HomeSound::First).is_err());
    let (movie, _) = Movie::home(file(), HomeSound::None).unwrap();
    assert!(movie.tracks.sound.is_none());
    for webm in [true, false] {
        let transformed = camera_file(webm, b"A_AAC", &field(0x7670, &[]));
        assert!(Movie::home(Box::new(Cursor::new(transformed)), HomeSound::None).is_err());
    }
}
