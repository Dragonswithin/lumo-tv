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
