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
        pace: None,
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

/// The number of the sound track for Play, if there is one, and whether the title offers it at all.
fn heard(sounds: &[(&[u8], &[Vec<u8>])]) -> (Option<u64>, bool) {
    let picture = [field(0xb0, &[1, 64]), field(0xba, &[180])].concat();
    let mut entries = [
        field(0xd7, &[1]),
        field(0x83, &[1]),
        field(0x86, b"V_MPEG4/ISO/AVC"),
        field(0xe0, &picture),
    ]
    .concat();
    entries = field(0xae, &entries);
    for (n, (codec, more)) in (2..).zip(sounds) {
        let entry = [field(0xd7, &[n]), field(0x83, &[2]), field(0x86, codec)];
        entries.extend(field(0xae, &[entry.concat(), more.concat()].concat()));
    }
    let (tracks, only_picture) =
        Tracks::read(&entries, Selection::Home(HomeSound::Preview)).unwrap();
    let play = Tracks::read(&entries, Selection::Home(HomeSound::First));
    assert_eq!(play.is_err(), only_picture);
    (tracks.sound.map(|sound| sound.number), only_picture)
}

#[test]
fn a_disc_copy_plays_the_same_sound_in_a_format_with_a_decoder() {
    let language = |code: &[u8; 3]| field(0x22b59c, code);
    let french = [language(b"fre")];
    let english = [language(b"eng")];
    for main in [&b"A_TRUEHD"[..], b"A_DTS", b"A_PCM/INT/LIT", b"A_FLAC"] {
        assert_eq!(heard(&[(main, &[]), (b"A_AC3", &[])]), (Some(3), false));
        assert_eq!(heard(&[(main, &[])]), (None, true));
    }
    // Without a language it is English (RFC 9559, section 5.1.4.1.19).
    let film = [
        (&b"A_TRUEHD"[..], &[][..]),
        (b"A_AC3", &french),
        (b"A_EAC3", &english),
    ];
    assert_eq!(heard(&film), (Some(4), false));
    assert_eq!(heard(&film[..2]), (Some(3), false));
    // The first one stays the first one, whatever comes behind it.
    let plain = [(&b"A_AC3"[..], &french[..]), (b"A_AAC", &english)];
    assert_eq!(heard(&plain), (Some(2), false));
    // People who talk about the film are no replacement for it.
    for note in [field(0x55af, &[1]), field(0x536e, b"Director's Commentary")] {
        let note = [note];
        let film = [(&b"A_DTS"[..], &[][..]), (b"A_AC3", &note[..])];
        assert_eq!(heard(&film), (None, true));
        let film = [film[0], film[1], (b"A_AC3", &[])];
        assert_eq!(heard(&film), (Some(4), false));
    }
    // One that is off does not count.
    let off = [field(0xb9, &[0])];
    let film = [(&b"A_TRUEHD"[..], &off[..]), (b"A_AAC", &[])];
    assert_eq!(heard(&film), (Some(3), false));
}

#[test]
fn a_file_on_a_drive_has_a_length_only_with_an_index_for_jumps() {
    let file = |duration: &[u8], index: &[u8]| {
        let mut data = camera_file(false, b"A_AAC", &[]);
        let start = data.windows(4).position(|w| w == TRACKS.to_be_bytes());
        let more = [field(INFO, &field(0x4489, duration)), field(CUES, index)].concat();
        data.splice(start.unwrap()..start.unwrap(), more);
        Movie::preview(Box::new(Cursor::new(data)), &mut Step::default()).unwrap()
    };
    let places = field(0xb7, &[field(0xf7, &[1]), field(0xf1, &[99])].concat());
    let point = field(0xbb, &[field(0xb3, &[0]), places].concat());
    let ticks = 5_400_000f64.to_be_bytes();
    assert_eq!(file(&ticks, &point).length, Duration::from_secs(5400));
    assert_eq!(file(&ticks, &[]).length, Duration::ZERO);
    for wrong in [0f64, -1., f64::NAN, 1e300] {
        assert_eq!(file(&wrong.to_be_bytes(), &point).length, Duration::ZERO);
    }
    assert_eq!(file(&[1], &point).length, Duration::ZERO);
}

#[test]
fn a_picture_that_is_too_large_says_so() {
    let look = |size: [u16; 2], codec: &[u8], extra: &[u8]| {
        let [w, h] = size.map(u16::to_be_bytes);
        let picture = field(0xe0, &[field(0xb0, &w), field(0xba, &h)].concat());
        let entry = [field(0xd7, &[1]), field(0x83, &[1]), field(0x86, codec)];
        let entry = field(0xae, &[&entry.concat()[..], &picture, extra].concat());
        let e = Tracks::read(&entry, Selection::Home(HomeSound::Preview)).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Unsupported);
        e.get_ref().unwrap().downcast_ref::<Refused>().unwrap().0
    };
    let avc = b"V_MPEG4/ISO/AVC";
    let hevc = b"V_MPEGH/ISO/HEVC";
    assert_eq!(look([3840, 2160], avc, &[]), Step::AvcSize);
    assert_eq!(look([7680, 4320], hevc, &[]), Step::HevcSize);
    let fast = field(0x23e383, &8_333_333u32.to_be_bytes());
    assert_eq!(look([3840, 2160], hevc, &fast), Step::Rate);
}
