// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
mod unplayed;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct Sparse {
    file: Cursor<Vec<u8>>,
    seeks: Arc<AtomicUsize>,
}
impl Read for Sparse {
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        self.file.read(out)
    }
}
impl Seek for Sparse {
    fn seek(&mut self, how: SeekFrom) -> Result<u64> {
        self.seeks.fetch_add(1, Ordering::Relaxed);
        self.file.seek(how)
    }
}

fn atom(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    [&((data.len() + 8) as u32).to_be_bytes()[..], name, data].concat()
}
fn field(name: &[u8; 4], nums: &[u32]) -> Vec<u8> {
    atom(
        name,
        &nums
            .iter()
            .flat_map(|n| n.to_be_bytes())
            .collect::<Vec<_>>(),
    )
}

#[test]
fn size_arithmetic_and_duplicate_metadata_are_checked() {
    let len = u64::MAX.to_be_bytes();
    assert!(Boxes::read(&[&1u32.to_be_bytes()[..], b"free", &len].concat()).is_err());
    assert!(Boxes::read(&[&4u32.to_be_bytes()[..], b"free"].concat()).is_err());
    assert!(Boxes::read(&atom(b"free", &[])[..7]).is_err());
    let repeated = atom(b"stts", &[]).repeat(2);
    assert!(Boxes::read(&repeated).unwrap().get(b"stts").is_err());
    let valid = [&1u32.to_be_bytes()[..], b"free", &17u64.to_be_bytes(), &[7]].concat();
    assert_eq!(
        Boxes::read(&valid).unwrap().only().unwrap(),
        (*b"free", &[7][..])
    );
}

fn header(n: usize, at: usize) -> Vec<u8> {
    let mut data = vec![0; n];
    for (i, val) in [(at, 1u32 << 16), (at + 16, 1 << 16), (at + 32, 1 << 30)] {
        data[i..i + 4].copy_from_slice(&val.to_be_bytes());
    }
    data
}

// A file with two multi-sample chunks separated by padding. The
// table covers a signed composition offset and a 64-bit chunk index.
fn example() -> Vec<u8> {
    with_sound(None)
}

fn with_sound(codec: Option<&[u8; 4]>) -> Vec<u8> {
    timed(codec, &[0, 1, 4, 40])
}

pub(crate) fn timed(codec: Option<&[u8; 4]>, steps: &[u32]) -> Vec<u8> {
    configured(codec, steps, b"avc1", b"avcC", &[1, 100, 0, 31])
}

fn configured(
    codec: Option<&[u8; 4]>,
    steps: &[u32],
    kind: &[u8; 4],
    record: &[u8; 4],
    config: &[u8],
) -> Vec<u8> {
    let mut mvhd = header(100, 36);
    mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
    mvhd[20..24].copy_from_slice(&(1u32 << 16).to_be_bytes());
    let mut tkhd = header(84, 40);
    tkhd[3] = 3;
    tkhd[15] = 1;
    let mut entry = vec![0; 78];
    entry[7] = 1;
    entry[24..28].copy_from_slice(&[1, 64, 0, 180]);
    entry.extend(atom(record, config));
    let count = 1u64.to_be_bytes();
    let stsd = atom(b"stsd", &[&count[..], &atom(kind, &entry)].concat());
    let ftyp = atom(b"ftyp", b"isom\0\0\0\0isom");
    let start = ftyp.len() as u32 + 8;
    let stbl = atom(
        b"stbl",
        &[
            stsd,
            field(b"stsz", &[0, 2, 4]),
            field(b"stsc", &[0, 1, 1, 2, 1]),
            field(b"co64", &[0, 2, 0, start, 0, start + 6]),
            field(b"stts", steps),
            field(
                b"ctts",
                &[1 << 24, 4, 1, 0, 1, 40, 1, (-40i32) as u32, 1, 0],
            ),
            field(b"stss", &[0, 2, 1, 4]),
        ]
        .concat(),
    );
    let dref = atom(b"dref", &[&count[..], &field(b"url ", &[1])].concat());
    let minf = atom(b"minf", &[atom(b"dinf", &dref), stbl].concat());
    let mdia = atom(
        b"mdia",
        &[
            field(b"mdhd", &[0, 0, 0, 1000, 160, 0]),
            atom(b"hdlr", b"\0\0\0\0\0\0\0\0vide"),
            minf,
        ]
        .concat(),
    );
    let trak = atom(b"trak", &[atom(b"tkhd", &tkhd), mdia].concat());
    let mut tracks = vec![atom(b"mvhd", &mvhd), trak];
    if let Some(codec) = codec {
        tkhd[15] = 2;
        let mut entry = vec![0; 28];
        entry[7] = 1;
        if codec == b"mp4a" {
            quicktime_sound(&mut entry);
        } else {
            entry.extend(atom(b"dOps", &[0, 2, 0, 0, 0, 0, 187, 128, 0, 0, 0]));
        }
        // One sample occupies the padding between the two picture chunks.
        let stbl = atom(
            b"stbl",
            &[
                atom(b"stsd", &[&count[..], &atom(codec, &entry)].concat()),
                field(b"stsz", &[0, 2, 1]),
                field(b"stsc", &[0, 1, 1, 1, 1]),
                field(b"stco", &[0, 1, start + 4]),
                field(b"stts", &[0, 1, 1, 40]),
            ]
            .concat(),
        );
        let minf = atom(b"minf", &[atom(b"dinf", &dref), stbl].concat());
        let mdia = atom(
            b"mdia",
            &[
                field(b"mdhd", &[0, 0, 0, 1000, 40, 0]),
                atom(b"hdlr", b"\0\0\0\0\0\0\0\0soun"),
                minf,
            ]
            .concat(),
        );
        tracks.push(atom(b"trak", &[atom(b"tkhd", &tkhd), mdia].concat()));
    }
    let moov = atom(b"moov", &tracks.concat());
    [ftyp, atom(b"mdat", b"abcd--efgh"), moov].concat()
}

fn set(file: &mut [u8], name: &[u8; 4], index: usize, value: u32) {
    let at = file.windows(4).position(|w| w == name).unwrap() + 4 + index * 4;
    file[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

fn open(file: Vec<u8>) -> Result<Movie> {
    let size = file.len() as u64;
    Movie::open(Box::new(Cursor::new(file)), size, None)
}

fn inspect(file: Vec<u8>) -> Result<crate::library::VideoInfo> {
    let size = file.len() as u64;
    Movie::video_info(Box::new(Cursor::new(file)), size, Brand::Iso)
}

// Baseline SPS, 128 by 68 macroblocks, three references, eight rows cropped.
const AVC: &[u8] = &[
    1, 66, 0, 42, 255, 225, 0, 11, 103, 66, 0, 42, 242, 0, 64, 1, 19, 242, 160, 0,
];

#[test]
fn video_info_uses_coded_size_and_all_intervals_even_when_play_is_refused() -> Result<()> {
    let mut data = configured(None, &[0, 2, 3, 33, 1, 35], b"avc1", b"avcC", AVC);
    set(&mut data, b"avc1", 6, (2048 << 16) | 1080);
    for (i, n) in [(10, 0), (11, 1 << 16), (13, (-65536i32) as u32), (14, 0)] {
        set(&mut data, b"tkhd", i, n);
    }
    assert!(open(data.clone()).is_err());
    let info = inspect(data)?;
    assert_eq!(
        (info.codec, info.coded, info.references),
        ("H264", [2048, 1088], Some(3))
    );
    assert_eq!(info.milli_fps, 29_851); // Four pictures in 134 ms.
    assert!(info.turned);
    Ok(())
}

#[test]
fn video_info_reports_hevc_without_guessing_an_avc_reference_count() -> Result<()> {
    // One HEVC sequence, a single temporal layer and no display crop.
    let mut config = [0; 23].to_vec();
    config[0] = 1;
    config[21] = 3;
    config[22] = 1;
    config.extend([
        33, 0, 1, 0, 24, 66, 1, 1, 1, 96, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 90, 160, 5, 162, 0,
        80, 23,
    ]);
    let mut data = configured(None, &[0, 1, 4, 40], b"hvc1", b"hvcC", &config);
    set(&mut data, b"hvc1", 6, (720 << 16) | 1280);
    let info = inspect(data)?;
    assert_eq!(
        (info.codec, info.coded, info.references),
        ("HEVC", [720, 1280], None)
    );
    assert_eq!(info.milli_fps, 25_000);
    assert!(!info.turned);
    Ok(())
}

#[test]
fn video_info_refuses_incomplete_timing_headers_and_protected_entries() {
    assert!(inspect(example()).is_err());
    for steps in [&[0, 1, 4, 0], &[0, 1, 3, 33], &[0, 2, 4, 33]] {
        assert!(inspect(configured(None, steps, b"avc1", b"avcC", AVC)).is_err());
    }
    for data in [
        configured(None, &[0, 1, 4, 40], b"encv", b"avcC", AVC),
        configured(Some(b"enca"), &[0, 1, 4, 40], b"avc1", b"avcC", AVC),
    ] {
        assert_eq!(inspect(data).err().unwrap().kind(), ErrorKind::InvalidInput);
    }
}

#[test]
fn signed_presentation_times_file_order_gaps_and_sync_samples() -> Result<()> {
    let file = example();
    let size = file.len() as u64;
    let seeks = Arc::new(AtomicUsize::new(0));
    let mut movie = Movie::open(
        Box::new(Sparse {
            file: Cursor::new(file),
            seeks: seeks.clone(),
        }),
        size,
        None,
    )?;
    assert_eq!(movie.tracks.video.duration, Some(40_000_000));
    for (i, time) in [0, 80, 40, 120].into_iter().enumerate() {
        let packet = movie.packet()?.unwrap();
        assert_eq!(packet.pts, time * 1_000_000);
        assert_eq!(packet.key, i == 0 || i == 3);
        assert_eq!(packet.bytes(), &b"abcdefgh"[i * 2..i * 2 + 2]);
    }
    assert!(movie.packet()?.is_none());
    assert_eq!(seeks.load(Ordering::Relaxed), 1);
    movie.seek(Duration::from_millis(120))?;
    assert_eq!(movie.packet()?.unwrap().bytes(), b"gh");
    movie.seek(Duration::from_millis(119))?;
    assert_eq!(movie.packet()?.unwrap().bytes(), b"ab");
    Ok(())
}

#[test]
fn the_last_display_interval_can_precede_the_last_packet() -> Result<()> {
    // Presentation times in decode order are 0, 120, 40 and 80 ms.
    let mut file = example();
    set(&mut file, b"ctts", 5, 80);
    set(&mut file, b"ctts", 9, (-40i32) as u32);
    let mut movie = open(file)?;
    assert_eq!(movie.video_end()?, 160_000);
    movie.seek(Duration::from_millis(140))?;
    assert_eq!(movie.video_end()?, 160_000);
    Ok(())
}

#[test]
fn offset_runs_keep_their_sign_and_cover_the_whole_film() {
    use super::table::steady;
    // A shared origin need not coincide with a decode step. Offsets
    // can cross the sign bit in version zero without going backwards.
    let d = 1001;
    let start = i32::MAX as u32 - 1;
    let runs = [[2, start + 2 * d], [2, start - 2 * d], [16, start]];
    assert!(steady(20, d, &runs, false));
    assert!(!steady(20, d, &runs, true));
    let tail = [[1_499_996, 0], [2, 2 * d], [2, (-2002i32) as u32]];
    assert!(steady(1_500_000, d, &tail, true));
    let mut late = tail;
    late[2][1] += 1;
    assert!(!steady(1_500_000, d, &late, true));
    let repeated = [[10, 0], [3, 0], [4, (-1001i32) as u32], [1, 0]];
    assert!(!steady(18, d, &repeated, true));
}

#[test]
fn only_a_steady_presentation_can_request_film_cadence() -> Result<()> {
    // Each file declares four 40 ms decode steps. Only the first two
    // have one picture at each 40 ms presentation time.
    for (version, offsets, steady) in [
        (1, [0, 40, -40, 0], true),
        (0, [57, 97, 17, 57], true),
        (1, [0, 20, -40, 0], false),  // 0, 40, 60, 120
        (1, [0, 40, 0, 0], false),    // 0, 80, 80, 120
        (1, [0, 40, -40, 40], false), // 0, 40, 80, 160
    ] {
        let mut bytes = example();
        set(&mut bytes, b"ctts", 0, version << 24);
        for (i, offset) in offsets.iter().enumerate() {
            set(&mut bytes, b"ctts", 3 + 2 * i, *offset as u32);
        }
        let mut movie = open(bytes)?;
        assert_eq!(movie.tracks.video.duration, steady.then_some(40_000_000));
        for (i, offset) in offsets.into_iter().enumerate() {
            let pts = i as i64 * 40 + i64::from(offset);
            assert_eq!(movie.packet()?.unwrap().pts, pts * 1_000_000);
        }
    }
    Ok(())
}

#[test]
fn reject_outside_media_overlap_rotation_incorrect_counts_and_external_references() {
    for (tag, index, value) in [
        (b"co64", 2, 1),
        (b"co64", 3, 0),
        (b"co64", 5, 31),
        (b"stsz", 1, u32::MAX),
        (b"stsz", 2, u32::MAX),
        (b"stts", 2, 0),
        (b"ctts", 2, 2),
        (b"stsc", 2, 2),
        (b"stsc", 3, 3),
        (b"stsc", 4, 2),
        (b"stss", 3, 5),
        (b"stss", 3, 1),
        (b"tkhd", 10, 0),
        (b"url ", 0, 0),
        (b"mdhd", 3, 0),
        (b"stts", 3, 1),
    ] {
        let mut file = example();
        set(&mut file, tag, index, value);
        assert!(open(file).is_err(), "{tag:?} {index} {value}");
    }
    for len in 0..example().len() {
        assert!(open(example()[..len].to_vec()).is_err());
    }
}

#[test]
fn only_a_checked_moving_picture_can_request_a_turn() {
    let direct = |file: Vec<u8>| {
        let size = file.len() as u64;
        Movie::direct(Box::new(Cursor::new(file)), size, None)
    };
    assert!(direct(example()).unwrap().is_some());
    let plus = 1 << 16;
    let minus = (-65536i32) as u32;
    for (values, clockwise) in [
        ([0, minus, plus, 0], 270),
        ([0, plus, minus, 0], 90),
        ([minus, 0, 0, minus], 180),
    ] {
        let mut file = example();
        for (i, n) in [10, 11, 13, 14].into_iter().zip(values) {
            set(&mut file, b"tkhd", i, n);
        }
        set(&mut file, b"tkhd", 16, 320 << 16);
        assert_eq!(direct(file.clone()).unwrap().unwrap().rotation(), clockwise);
        assert_eq!(open(file.clone()).unwrap().rotation(), clockwise);
        let mut unusual = file.clone();
        set(&mut unusual, b"stsd", 1, 2);
        assert_eq!(
            direct(unusual).err().unwrap().kind(),
            ErrorKind::InvalidData
        );
        let mut invalid = file.clone();
        set(&mut invalid, b"co64", 3, 0);
        assert_eq!(
            direct(invalid).err().unwrap().kind(),
            ErrorKind::InvalidData
        );
        let at = file.windows(4).position(|w| w == b"avc1").unwrap();
        file[at..at + 4].copy_from_slice(b"encv");
        assert_eq!(direct(file).err().unwrap().kind(), ErrorKind::InvalidInput);
    }
    // The same without a list of the tracks from the server.
    let first = |file: Vec<u8>| {
        let size = file.len() as u64;
        Movie::home(Box::new(Cursor::new(file)), size, Brand::Iso, false)
    };
    let silent = first(example()).unwrap().unwrap();
    assert!(silent.tracks.sound.is_none());
    let mut file = example();
    for (i, n) in [(10, 0), (11, plus), (13, minus), (14, 0), (16, 320 << 16)] {
        set(&mut file, b"tkhd", i, n);
    }
    assert_eq!(first(file).unwrap().unwrap().rotation(), 90);
    let mut perspective = example();
    set(&mut perspective, b"tkhd", 12, 1);
    assert_eq!(
        direct(perspective).err().unwrap().kind(),
        ErrorKind::InvalidData
    );
    let mut unrelated = example();
    unrelated.extend(atom(b"moof", &[]));
    assert_eq!(
        direct(unrelated).err().unwrap().kind(),
        ErrorKind::Unsupported
    );
}

#[test]
fn bytes_behind_a_complete_movie_do_not_matter_but_a_cut_file_says_so() {
    let whole = look(example()).0.unwrap();
    // What some phones append to a clip, an old tag of a song, filling, and a box that is too long.
    let long = [&99u32.to_be_bytes()[..], b"free"].concat();
    for more in [
        &b"SEFH\x6b\0\0\0\x01SEFT"[..],
        b"TAG",
        &[0; 7],
        &[0; 40],
        &long,
    ] {
        let file = [&example()[..], more].concat();
        assert_eq!(look(file.clone()).0.unwrap(), whole, "{more:?}");
        let mut movie = open(file).unwrap();
        for i in 0..4 {
            let packet = movie.packet().unwrap().unwrap();
            assert_eq!(packet.bytes(), &b"abcdefgh"[i * 2..i * 2 + 2]);
        }
        assert!(movie.packet().unwrap().is_none());
    }
    // Media without a byte in front of the real ones, and the index once more behind them.
    let normal = example();
    let (first, rest) = normal.split_at(20);
    let mut empty = [first, &atom(b"mdat", &[])[..], rest].concat();
    set(&mut empty, b"co64", 3, 36);
    set(&mut empty, b"co64", 5, 42);
    let again = [&example()[..], &example()[38..]].concat();
    for file in [empty, again] {
        assert_eq!(look(file.clone()).0.unwrap(), whole);
        assert_eq!(
            open(file).unwrap().packet().unwrap().unwrap().bytes(),
            b"ab"
        );
    }
    let pieces = [example(), atom(b"mdat", b"more")].concat();
    let refused = |kind: ErrorKind, step| (Err(kind), step);
    assert_eq!(look(pieces), refused(ErrorKind::Unsupported, Step::Pieces));
    let mut kind = example();
    kind[4] = b'F';
    assert_eq!(look(kind), refused(ErrorKind::Unsupported, Step::FileType));
    // The movie's own boxes still have to be complete. The example has its index at the end.
    let whole = example();
    for end in [30, 45, 60, whole.len() - 1] {
        let answer = look(whole[..end].to_vec());
        assert_eq!(
            answer,
            refused(ErrorKind::InvalidData, Step::Ending),
            "{end}"
        );
    }
    // Neither does a stray byte hide a protected or a fragmented movie.
    for (tag, kind) in [
        (b"pssh", ErrorKind::InvalidInput),
        (b"moof", ErrorKind::Unsupported),
    ] {
        let file = [example(), atom(tag, &[]), vec![1]].concat();
        assert_eq!(look(file).0.unwrap_err(), kind);
    }
}

#[test]
fn a_second_index_must_agree_and_an_incomplete_movie_box_is_not_a_tag() {
    let mut second = example()[38..].to_vec();
    assert_eq!(&second[4..8], b"moov");
    *second.last_mut().unwrap() ^= 1;
    let mut files = vec![second, atom(b"moov", &[]), atom(b"ftyp", b"isom0000")];
    for tag in [
        b"moov", b"mdat", b"ftyp", b"moof", b"sidx", b"mfra", b"pssh",
    ] {
        for length in [1_u32, 4, 256] {
            files.push([&length.to_be_bytes()[..], tag].concat());
        }
    }
    for extra in files {
        let file = [example(), extra.clone()].concat();
        let size = file.len() as u64;
        let mut step = Step::default();
        let result = Movie::preview(
            Box::new(Cursor::new(file.clone())),
            size,
            Brand::Iso,
            &mut step,
        );
        assert!(result.is_err(), "accepted {:?}", &extra[..8]);
        assert!(open(file).is_err());
        if &extra[4..8] == b"ftyp" {
            assert_eq!(step, Step::FileType);
        }
    }
}

#[test]
fn protected_inputs_are_distinct_from_an_unsupported_container() {
    let mut data = example();
    data.extend(atom(b"pssh", &[]));
    assert_eq!(open(data).err().unwrap().kind(), ErrorKind::InvalidInput);
    let mut data = example();
    data.extend(atom(b"moof", &[]));
    assert_eq!(open(data).err().unwrap().kind(), ErrorKind::Unsupported);
}

#[test]
fn allow_explicit_progressive_scan_only() {
    let mut data = example();
    for tag in [
        b"avc1", b"stsd", b"stbl", b"minf", b"mdia", b"trak", b"moov",
    ] {
        let start = data.windows(4).position(|w| w == tag).unwrap() - 4;
        let n = boxes::word(&data, start).unwrap();
        data[start..start + 4].copy_from_slice(&(n + 10).to_be_bytes());
    }
    let place = data.windows(4).position(|w| w == b"avcC").unwrap() - 4;
    data.splice(place..place, atom(b"fiel", &[1, 0]));
    assert!(open(data.clone()).is_ok());
    data[place + 8] = 2;
    assert_eq!(open(data).err().unwrap().kind(), ErrorKind::Unsupported);
}

// Synthetic two-hour sample table after a virtual 4 GiB free box.
// Store just the bytes near the movie. No large file is created.
struct Large {
    prefix: Vec<u8>,
    film: Vec<u8>,
    at: u64,
}
const GAP: u64 = 1u64 << 32;

impl Read for Large {
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        let data = if self.at >= GAP {
            self.film.get((self.at - GAP) as usize..)
        } else {
            self.prefix.get(self.at as usize..)
        };
        let mut data = data.ok_or_else(bad)?;
        let n = data.read(out)?;
        self.at += n as u64;
        Ok(n)
    }
}
impl Seek for Large {
    fn seek(&mut self, how: SeekFrom) -> Result<u64> {
        let SeekFrom::Start(at) = how else {
            return Err(bad());
        };
        self.at = at;
        Ok(at)
    }
}
#[test]
fn long_film_seeks_across_32_bit_offsets_and_sparse_cursors() -> Result<()> {
    let mut prefix = atom(b"ftyp", b"isom\0\0\0\0isom");
    let size = GAP - prefix.len() as u64;
    prefix.extend(1u32.to_be_bytes());
    prefix.extend(b"free");
    prefix.extend(size.to_be_bytes());
    let mut meta = example()[38..].to_vec();
    assert_eq!(&meta[4..8], b"moov");
    for tag in [b"ctts", b"stss"] {
        let i = meta.windows(4).position(|w| w == tag).unwrap();
        meta[i..i + 4].copy_from_slice(b"free");
    }
    const COUNT: u32 = 180_000;
    for (tag, i, val) in [
        (b"mdhd", 4, COUNT * 40),
        (b"stts", 2, COUNT),
        (b"stsz", 2, COUNT),
        (b"stsc", 3, COUNT / 2),
        (b"co64", 2, 1),
        (b"co64", 3, 8),
        (b"co64", 4, 1),
        (b"co64", 5, 8 + COUNT),
    ] {
        set(&mut meta, tag, i, val);
    }
    let media: Vec<_> = (0..COUNT).flat_map(|n| (n as u16).to_be_bytes()).collect();
    let film = [atom(b"mdat", &media), meta].concat();
    let length = GAP + film.len() as u64;
    let mut movie = Movie::open(
        Box::new(Large {
            prefix,
            film,
            at: 0,
        }),
        length,
        None,
    )?;
    for n in [179_999, 89_999, 90_000, 513, 511, 0] {
        movie.seek(Duration::from_millis(n * 40 + 39))?;
        let packet = movie.packet()?.unwrap();
        assert_eq!(packet.pts, n as i64 * 40_000_000);
        assert_eq!(packet.bytes(), (n as u16).to_be_bytes());
        if n == 179_999 {
            assert!(movie.packet()?.is_none());
        }
    }
    Ok(())
}

#[test]
fn the_video_preview_can_offer_a_soundless_copy_only_for_unsupported_audio() {
    let length = Duration::from_millis(160);
    let preview = |data| look(data).0;
    let good = preview(example()).unwrap().unwrap();
    assert_eq!((good.only_picture, good.length), (false, length));
    let audio = with_sound(Some(b"Opus"));
    let quiet = preview(audio.clone()).unwrap().unwrap();
    assert_eq!((quiet.only_picture, quiet.length), (true, length));
    let len = audio.len() as u64;
    assert_eq!(
        Movie::home(Box::new(Cursor::new(audio.clone())), len, Brand::Iso, false)
            .err()
            .unwrap()
            .kind(),
        ErrorKind::Unsupported
    );
    assert!(open(audio.clone()).unwrap().tracks.sound.is_none());
    let mut bad_description = audio.clone();
    let last = bad_description
        .windows(4)
        .rposition(|w| w == b"stsd")
        .unwrap();
    bad_description[last + 11] = 2;
    assert_eq!(
        preview(bad_description).unwrap_err(),
        ErrorKind::Unsupported
    );
    assert_eq!(
        preview(with_sound(Some(b"????"))).unwrap_err(),
        ErrorKind::Unsupported
    );
    let mut bad_picture = audio.clone();
    set(&mut bad_picture, b"co64", 3, 0);
    assert_eq!(preview(bad_picture).unwrap_err(), ErrorKind::InvalidData);
    // The room for a soundless action must not also admit a protected entry.
    assert_eq!(
        preview(with_sound(Some(b"enca"))).unwrap_err(),
        ErrorKind::InvalidInput
    );
    let mut rotated = audio;
    for (i, n) in [(10, 0), (11, 1 << 16), (13, (-65536i32) as u32), (14, 0)] {
        set(&mut rotated, b"tkhd", i, n);
    }
    let turned = preview(rotated).unwrap().unwrap();
    assert_eq!((turned.only_picture, turned.length), (true, length));
}

/// What the title check says, and the step at which it stopped.
fn look(file: Vec<u8>) -> (std::result::Result<Option<Preview>, ErrorKind>, Step) {
    let (size, mut step) = (file.len() as u64, Step::default());
    let answer = Movie::preview(Box::new(Cursor::new(file)), size, Brand::Iso, &mut step);
    (answer.map_err(|e| e.kind()), step)
}

const VP9: [u8; 12] = [1, 0, 0, 0, 0, 50, 0x82, 2, 2, 2, 0, 0];

#[test]
fn vp9_with_eight_bits_in_an_mp4_is_a_picture_for_the_tv() {
    let film = |record: &[u8]| configured(None, &[0, 1, 4, 40], b"vp09", b"vpcC", record);
    let movie = open(film(&VP9)).unwrap();
    let format = Format::Video(lumo_line::cast::video::Code::Vp9, [320, 180]);
    assert_eq!(movie.tracks.video.format, format);
    // Version, profile, ten bits, all colours, BT.2020, the curves of HDR10 and HLG, its matrix.
    for (at, wrong) in [
        (0, 0),
        (4, 2),
        (6, 0xa2),
        (6, 0x86),
        (7, 9),
        (8, 16),
        (8, 18),
        (9, 9),
    ] {
        let mut record = VP9;
        record[at] = wrong;
        let refusal = open(film(&record)).err().unwrap();
        assert_eq!(refusal.kind(), ErrorKind::Unsupported, "{at} {wrong}");
    }
}

#[test]
fn a_dolby_vision_record_only_refuses_a_picture_that_needs_it() {
    // Profile, level and three flags in two bytes, then the kind of the ordinary picture.
    let film = |flags: u8, compatible: u8| {
        let mut data = example();
        let at = data.windows(4).position(|w| w == b"avcC").unwrap() - 4;
        let record = atom(b"dvvC", &[1, 0, 16, 0x30 | flags, compatible << 4, 0, 0, 0]);
        data.splice(at..at, record.iter().copied());
        for name in [
            b"avc1", b"stsd", b"stbl", b"minf", b"mdia", b"trak", b"moov",
        ] {
            let at = data.windows(4).position(|w| w == name).unwrap() - 4;
            let size = data[at..].first_chunk_mut().unwrap();
            *size = (u32::from_be_bytes(*size) + record.len() as u32).to_be_bytes();
        }
        data
    };
    for compatible in [1, 2, 4, 6] {
        assert!(open(film(5, compatible)).is_ok(), "{compatible}");
    }
    for (flags, compatible) in [(5, 0), (4, 1)] {
        let (found, step) = look(film(flags, compatible));
        assert_eq!((found, step), (Err(ErrorKind::Unsupported), Step::Vision));
    }
}

#[test]
fn title_reports_size_and_rate_separately_and_keeps_phone_packet_times() {
    let mut stage = Step::default();
    let mut check = |data: Vec<u8>| {
        let length = data.len() as u64;
        let result = Movie::preview(Box::new(Cursor::new(data)), length, Brand::Iso, &mut stage);
        assert_eq!(result.unwrap_err().kind(), ErrorKind::Unsupported);
        stage
    };
    for (width, height) in [(1920, 1089), (1921, 1080), (3840, 2160)] {
        let mut data = example();
        set(&mut data, b"avc1", 6, (width << 16) | height);
        assert_eq!(check(data), Step::AvcSize);
    }
    assert_eq!(check(timed(None, &[0, 1, 4, 15])), Step::Rate);
    let mut data = timed(None, &[0, 4, 1, 8, 1, 26, 1, 8, 1, 26]);
    for i in [3, 5, 7, 9] {
        set(&mut data, b"ctts", i, 0);
    }
    let mut movie = open(data).unwrap();
    assert_eq!(movie.tracks.video.duration, None);
    for ms in [0, 8, 34, 42] {
        assert_eq!(movie.packet().unwrap().unwrap().pts, ms * 1_000_000);
    }
    assert!(movie.packet().unwrap().is_none());
    assert_eq!(movie.video_end().unwrap(), 68_000);
}

// MPEG-4 AAC-LC, 48 kHz, stereo. Wrap the ordinary decoder
// description inside a version 1 QuickTime sound description.
fn quicktime_sound(entry: &mut Vec<u8>) {
    entry[9] = 1;
    entry.extend([1024u32, 0, 0, 2].into_iter().flat_map(u32::to_be_bytes));
    let mut descriptor = vec![0, 0, 0, 0, 3, 22, 0, 2, 0, 4, 17, 0x40, 0x15];
    descriptor.extend([0; 11]);
    descriptor.extend([5, 2, 0x11, 0x90]);
    let wave = [
        atom(b"frma", b"mp4a"),
        atom(b"mp4a", &[0; 4]),
        atom(b"esds", &descriptor),
        atom(&[0; 4], &[]),
    ]
    .concat();
    entry.extend(atom(b"wave", &wave));
}

#[test]
fn quicktime_sound_and_video_stay_inside_the_home_video_reader() {
    let mut movie = with_sound(Some(b"mp4a"));
    let read = |file: Vec<u8>, brand| {
        let length = file.len() as u64;
        Movie::home(Box::new(Cursor::new(file)), length, brand, false)
    };
    assert!(read(movie.clone(), Brand::Iso).is_err());
    assert!(read(movie.clone(), Brand::QuickTime).is_err());
    movie[8..12].copy_from_slice(b"qt  ");
    assert!(open(movie.clone()).is_err());
    let mut checked = read(movie.clone(), Brand::QuickTime).unwrap().unwrap();
    let audio = checked.tracks.sound.as_ref().unwrap();
    assert_eq!(audio.private, [0x11, 0x90]);
    assert_eq!(checked.packet().unwrap().unwrap().bytes(), b"ab");
    assert_eq!(checked.packet().unwrap().unwrap().bytes(), b"cd");
    assert_eq!(checked.packet().unwrap().unwrap().bytes(), b"--");
    for (tag, delta) in [
        (b"url ", 7),  // external data
        (b"mp4a", 13), // unsupported version
        (b"frma", 4),  // describes a different codec
        (b"frma", 19), // unexpected decoder settings
        (b"esds", 9),  // incomplete descriptor
        (b"esds", 37), // missing end marker
    ] {
        let mut invalid = movie.clone();
        let pos = invalid.windows(4).position(|bytes| bytes == tag).unwrap();
        invalid[pos + delta] ^= 1;
        assert!(
            read(invalid, Brand::QuickTime).is_err(),
            "{tag:?} + {delta}"
        );
    }
    let wave = movie.windows(4).position(|bytes| bytes == b"frma").unwrap();
    movie[wave..wave + 4].copy_from_slice(b"sinf");
    assert_eq!(
        read(movie, Brand::QuickTime).err().unwrap().kind(),
        ErrorKind::InvalidInput
    );
}
