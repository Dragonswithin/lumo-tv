// SPDX-License-Identifier: GPL-2.0-or-later
//! Films whose index is too large for Player only because of tracks that
//! are not played. Their sample tables are left out while the index is
//! read, whatever they hold, and everything else stays as it was.
use super::*;

const LARGE: usize = boxes::METADATA;

/// A track whose tables are `tables` bytes that nobody can read.
fn track(kind: &[u8; 4], tables: usize, kind_first: bool) -> Vec<u8> {
    let mut tkhd = header(84, 40);
    tkhd[3] = 3;
    tkhd[15] = 9;
    let handler = atom(b"hdlr", &[&[0; 8][..], kind].concat());
    let tables = atom(b"minf", &vec![0xff; tables]);
    let order = if kind_first {
        [handler, tables]
    } else {
        [tables, handler]
    };
    let media = atom(
        b"mdia",
        &[field(b"mdhd", &[0, 0, 0, 1000, 160, 0]), order.concat()].concat(),
    );
    atom(b"trak", &[atom(b"tkhd", &tkhd), media].concat())
}

/// The same box with its size in 64 bits, as the standard allows for any.
fn wide(data: &[u8]) -> Vec<u8> {
    let size = data.len() as u64 + 8;
    [
        &[0, 0, 0, 1][..],
        &data[4..8],
        &size.to_be_bytes(),
        &data[8..],
    ]
    .concat()
}

/// The index is the last box of `film`. Add tracks behind those it has.
fn add(film: &[u8], more: &[Vec<u8>]) -> Vec<u8> {
    let at = film.windows(4).position(|w| w == b"moov").unwrap() - 4;
    let index = atom(b"moov", &[&film[at + 8..], &more.concat()].concat());
    [&film[..at], &index].concat()
}

fn packets(mut movie: Movie) -> Vec<(i64, Vec<u8>)> {
    let mut all = Vec::new();
    while let Some(packet) = movie.packet().unwrap() {
        all.push((packet.pts, packet.bytes().to_vec()));
    }
    all
}

fn refusal<T>(result: Result<T>) -> ErrorKind {
    result.err().unwrap().kind()
}

#[test]
fn a_track_that_is_not_played_takes_no_room() {
    let film = example();
    let plain = packets(open(film.clone()).unwrap());
    let lossless = track(b"soun", LARGE, true);
    for more in [
        vec![lossless.clone()],
        vec![wide(&lossless)],
        vec![lossless.clone(), track(b"soun", 70_000, true)],
        vec![track(b"text", LARGE, true), track(b"soun", 9, true)],
        // It may stand in any order, as long as it fits.
        vec![track(b"soun", 9, false)],
    ] {
        assert_eq!(packets(open(add(&film, &more)).unwrap()), plain);
    }
}

#[test]
fn what_is_played_still_has_a_limit() {
    let lossless = add(&example(), &[track(b"soun", LARGE, true)]);
    let size = lossless.len() as u64;
    let chosen = Movie::open(Box::new(Cursor::new(lossless.clone())), size, Some(1));
    assert_eq!(refusal(chosen), ErrorKind::Unsupported);
    // Pictures are never left out, and the kind has to be known in time.
    for more in [track(b"vide", LARGE, true), track(b"soun", LARGE, false)] {
        assert_eq!(
            refusal(open(add(&example(), &[more]))),
            ErrorKind::Unsupported
        );
    }
    // Two copies of an index can only be compared where all of it was kept.
    let index = lossless.windows(4).position(|w| w == b"moov").unwrap() - 4;
    let twice = [&lossless[..], &lossless[index..]].concat();
    assert_eq!(refusal(open(twice)), ErrorKind::Unsupported);
}

#[test]
fn a_damaged_size_is_found_in_every_track() {
    let film = add(&example(), &[track(b"soun", 64, true)]);
    for tag in [b"trak", b"mdia", b"hdlr", b"minf"] {
        let at = film.windows(4).rposition(|w| w == tag).unwrap() - 4;
        for size in [0, 1, 7, 1 << 20, u32::MAX] {
            let mut bad = film.clone();
            bad[at..at + 4].copy_from_slice(&u32::to_be_bytes(size));
            assert_eq!(
                refusal(open(bad)),
                ErrorKind::InvalidData,
                "{} {size}",
                String::from_utf8_lossy(tag)
            );
        }
    }
}

#[test]
fn a_home_video_plays_the_first_sound_that_can_be_decoded() {
    let home = |file: Vec<u8>| {
        let size = file.len() as u64;
        Movie::home(Box::new(Cursor::new(file)), size, Brand::QuickTime, false)
    };
    let mut film = with_sound(Some(b"mp4a"));
    film[8..12].copy_from_slice(b"qt  ");
    let plain = packets(home(film.clone()).unwrap().unwrap());
    assert_eq!(plain.len(), 5); // Four pictures and one sound.
    let behind = add(&film, &[track(b"soun", LARGE, true)]);
    assert_eq!(packets(home(behind).unwrap().unwrap()), plain);
}
