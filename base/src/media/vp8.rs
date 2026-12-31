// SPDX-License-Identifier: GPL-2.0-or-later
//! A VP8 movie in the queue of the main video decoder: the heads that this code needs there, and the
//! pictures that nobody sees.
//!
//! The decoder's first core finds everything in a stream by its start codes. VP8 has none. So a head
//! with one goes in front of every picture, and says how long it is, because the same bytes can also
//! be inside. Another head begins the stream. The size of the pictures comes from that one and not
//! from the picture itself, so there is a new one wherever the size changes. Linux has a driver for
//! the same core ("amphion", `vpu_malone.c`), which writes these heads, too.
//!
//! The times go into the list of `pictures`, as for H.264, with one entry for every picture that is
//! shown. A hidden one is only there for later ones. The decoder does not ask for its time, so it
//! waits here and goes into the queue together with the next one that is shown.
//!
//! The decoder hands on each picture when it has finished the next one. At the end nothing follows,
//! and then the head of another stream does the same.
//!
//! The decoder takes every VP8 movie for one with 30 pictures per second, whatever its heads say.
use super::pictures::Pictures;
use super::stream::{self, HEAD};
use lumo_line::cast::media::PICTURE;
use lumo_line::cast::video::Code;
use std::io::{Error, ErrorKind, Result};

/// The kinds of heads, behind the start code.
const BEGIN: u8 = 0x31;
const NEXT: u8 = 0x32;
/// In front of a picture there is room for its time, as in an IVF file. Nobody reads it.
const NO_TIME: [u8; 8] = [0; 8];

/// What a picture says in its first bytes (RFC 6386, 9.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Picture {
    /// The width and the height, if it stands for itself.
    size: Option<[u16; 2]>,
    is_shown: bool,
}

impl Picture {
    fn read(bytes: &[u8]) -> Result<Self> {
        let [form, _, _, rest @ ..] = bytes else {
            return Err(ErrorKind::InvalidData.into());
        };
        let size = match rest {
            _ if form & 1 != 0 => None,
            // The upper two bits of both are a wish for the display. Nobody follows it.
            &[0x9d, 0x01, 0x2a, a, b, c, d, ..] => {
                Some([[a, b], [c, d]].map(|side| u16::from_le_bytes(side) & 0x3fff))
            }
            _ => return Err(ErrorKind::InvalidData.into()),
        };
        let is_shown = form & 0x10 != 0;
        Ok(Self { size, is_shown })
    }
}

/// Whether the decoder can begin with this picture, and whether somebody sees it. Nothing if it is
/// none.
pub(super) fn nature(data: &[u8]) -> Option<[bool; 2]> {
    let picture = Picture::read(data).ok()?;
    Some([picture.size.is_some(), picture.is_shown])
}

/// The width and height that a picture names, if it stands for itself.
pub(super) fn size(data: &[u8]) -> Option<[u16; 2]> {
    Picture::read(data).ok()?.size
}

/// A head with its start code: the kind, the length of everything behind that, and the size. The
/// other bytes never change. One of them names the code.
fn head(kind: u8, [width, height]: [u16; 2], content: usize) -> [u8; 16] {
    let [_, high, middle, low] = (content as u32 + 12).to_be_bytes();
    let ([w, x], [h, y]) = (width.to_be_bytes(), height.to_be_bytes());
    [
        0, 0, 1, kind, high, middle, 0x4e, low, 0x36, 1, w, x, 0x58, h, y, 0x50,
    ]
}

/// The begin of a stream: such a head, and in it that of an IVF file.
fn begin(size: [u16; 2]) -> Vec<u8> {
    let file = stream::head(b"VP80", size, 30);
    let mut bytes = head(BEGIN, size, 4 * HEAD).to_vec();
    bytes.extend(file.iter().flat_map(|word| word.to_le_bytes()));
    bytes
}

pub(super) struct Vp8 {
    pub pictures: Pictures,
    /// What the last begin of a stream said. There is none before the first picture of a movie.
    size: Option<[u16; 2]>,
    /// The hidden pictures since the last one that is shown, with their heads.
    hidden: Vec<u8>,
    waiting: u32,
    /// All pictures that are in the queue or were there, also the hidden ones.
    written: u32,
}

impl Vp8 {
    pub fn new(pictures: Pictures) -> Self {
        Self {
            pictures,
            size: None,
            hidden: Vec::new(),
            waiting: 0,
            written: 0,
        }
    }

    /// Hand over one picture with its time. The answer is false if there is no room for it yet.
    pub fn put(&mut self, data: &[u8], ticks: u64) -> Result<bool> {
        let picture = Picture::read(data)?;
        let size = picture.size.or(self.size);
        let size = size.ok_or_else(|| Error::other("the movie begins in the middle"))?;
        if size.contains(&0) || Code::Vp8.rate(size).is_none() {
            // The decoder passes over such a head and takes the picture for one of the old size.
            return Err(Error::new(ErrorKind::Unsupported, format!("{size:?} dots")));
        }
        let mut bytes = self.hidden.clone();
        if self.size != Some(size) {
            bytes.extend(begin(size));
        }
        bytes.extend(head(NEXT, size, NO_TIME.len() + data.len()));
        bytes.extend(NO_TIME);
        bytes.extend_from_slice(data);
        if picture.is_shown {
            if !self.pictures.put(&mut bytes, ticks)? {
                return Ok(false);
            }
            self.hidden.clear();
            self.written += std::mem::take(&mut self.waiting) + 1;
        } else if bytes.len() <= PICTURE {
            self.hidden = bytes;
            self.waiting += 1;
        } else {
            // Together with the next one they would not fit into the queue.
            return Err(Error::other("too many hidden pictures"));
        }
        self.size = Some(size);
        Ok(true)
    }

    /// How many pictures the decoder has got, with the hidden ones.
    pub fn written(&self) -> u32 {
        self.written
    }

    /// No picture comes after this. The answer is false if there is no room yet to say so.
    pub fn end(&mut self) -> Result<bool> {
        match self.size {
            Some(size) => self.pictures.add(&mut begin(size)),
            None => Ok(true),
        }
    }

    /// Another movie begins, and nothing of the last one is left.
    pub fn restart(&mut self) {
        self.pictures.restart();
        self.hidden.clear();
        (self.waiting, self.written) = (0, 0);
        self.size = None;
    }
}

#[cfg(test)]
mod tests {
    use super::super::feed::Feed;
    use super::super::pictures::Order;
    use super::super::pictures::tests::{bytes, entry, finish, pictures};
    use super::super::ring::Table;
    use super::*;

    const HD: [u16; 2] = [1280, 720];
    /// Two that need others. Nobody sees the second one.
    const LATER: [u8; 7] = [0x91, 1, 0, 7, 7, 7, 7];
    const HIDDEN: [u8; 5] = [0x81, 2, 0, 8, 8];

    /// Small ones that stand for themselves.
    fn key([width, height]: [u16; 2]) -> Vec<u8> {
        let sides = [width.to_le_bytes(), height.to_le_bytes()].concat();
        [&[0x90, 3, 0, 0x9d, 0x01, 0x2a][..], &sides, &[9; 2]].concat()
    }

    fn movie(size: u32) -> (Vp8, Table) {
        let (pictures, seen) = pictures(size, 16, Order::Display);
        (Vp8::new(pictures), seen)
    }

    /// The begin of a stream of `HD`, byte for byte. Behind the first 16 are the version and the
    /// length of the file's head, its code, the size, the rate and its scale. The rest is unused.
    fn hd() -> Vec<u8> {
        let head = b"\0\0\x01\x31\0\0\x4e\x2c\x36\x01\x05\0\x58\x02\xd0\x50";
        let file: [&[u8]; 6] = [b"DKIF", &[0, 0, 32, 0], b"VP80", &[0, 5], &[0xd0, 2], &[30]];
        [head, &file.concat()[..], &[0, 0, 0, 1], &[0; 11]].concat()
    }

    /// A picture of `HD` with its head.
    fn one(picture: &[u8]) -> Vec<u8> {
        let length = 20 + picture.len() as u8;
        let mut bytes = b"\0\0\x01\x32\0\0\x4e\0\x36\x01\x05\0\x58\x02\xd0\x50".to_vec();
        bytes[7] = length;
        [&bytes[..], &[0; 8], picture].concat()
    }

    /// Zeros fill the last word of what goes into the queue at once.
    fn whole(parts: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = parts.concat();
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes
    }

    #[test]
    fn a_stream_and_every_picture_in_it_have_a_head() {
        let (mut movie, seen) = movie(1 << 12);
        assert!(movie.put(&key(HD), 3000).unwrap() && movie.put(&LATER, 6000).unwrap());
        let first = whole(&[hd(), one(&key(HD))]);
        let file = [first.clone(), whole(&[one(&LATER)])].concat();
        assert_eq!(
            bytes(&seen, 0, file.len() + 4),
            [&file[..], &[0; 4]].concat()
        );
        // Each has its time beside all of its bytes, as far as the decoder reads ahead.
        assert_eq!(movie.pictures.counts(0), [2, 0]);
        assert_eq!(entry(&movie.pictures, 0), (3000, [0, 576]));
        assert_eq!(entry(&movie.pictures, 1), (6000, [first.len() as u32, 576]));
        // The length has three bytes, with another one between the second and the third.
        let head = head(NEXT, [640, 360], 0x01_02_03 - 12);
        assert_eq!(head[3..8], [0x32, 1, 2, 0x4e, 3]);
    }

    #[test]
    fn a_hidden_picture_goes_in_with_the_next_one_and_has_no_time() {
        let (mut movie, seen) = movie(1 << 12);
        assert!(movie.put(&key(HD), 3000).unwrap());
        let first = whole(&[hd(), one(&key(HD))]).len();
        // In a file its time is nearly that of the next one.
        for ticks in [5900, 5910] {
            assert!(movie.put(&HIDDEN, ticks).unwrap());
        }
        assert_eq!(bytes(&seen, first, 8), [0; 8]);
        assert_eq!(movie.pictures.counts(0), [1, 0]);
        assert!(movie.put(&LATER, 6000).unwrap() && movie.put(&LATER, 9000).unwrap());
        let second = whole(&[one(&HIDDEN), one(&HIDDEN), one(&LATER)]);
        let file = [second.clone(), whole(&[one(&LATER)])].concat();
        assert_eq!(bytes(&seen, first, file.len()), file);
        assert_eq!(movie.pictures.counts(0), [3, 0]);
        assert_eq!(entry(&movie.pictures, 1), (6000, [first as u32, 576]));
        let third = (first + second.len()) as u32;
        assert_eq!(entry(&movie.pictures, 2), (9000, [third, 576]));
        // They cannot fill the memory of the base.
        let mut large = HIDDEN.to_vec();
        large.resize(PICTURE / 2, 5);
        assert!(movie.put(&large, 1).unwrap() && movie.put(&large, 2).is_err());
    }

    #[test]
    fn a_hidden_picture_is_none_of_those_that_have_come_out() {
        let (mut movie, _) = movie(1 << 12);
        for picture in [&key(HD)[..], &HIDDEN, &LATER, &LATER] {
            assert!(movie.put(picture, 1).unwrap());
        }
        let feed = Feed::Vp8(movie);
        // The decoder counts three. The first two that somebody could see need not be out yet.
        for (taken, is_past) in [(1, false), (2, false), (3, true)] {
            let Feed::Vp8(movie) = &feed else { continue };
            finish(&movie.pictures, taken);
            assert_eq!(feed.is_past(2, 3), is_past, "{taken}");
        }
    }

    #[test]
    fn the_decoder_works_on_hidden_pictures_too() {
        let (mut movie, _) = movie(1 << 12);
        for picture in [&key(HD)[..], &HIDDEN, &HIDDEN] {
            assert!(movie.put(picture, 1).unwrap());
        }
        let feed = Feed::Vp8(movie);
        // The hidden ones wait outside of the queue.
        assert_eq!((feed.work(1), feed.counts(1)), ([1, 1], [1, 0]));
        let Feed::Vp8(mut movie) = feed else { return };
        assert!(movie.put(&LATER, 2).unwrap());
        let feed = Feed::Vp8(movie);
        assert_eq!((feed.work(3), feed.counts(3)), ([4, 3], [2, 0]));
        let Feed::Vp8(mut movie) = feed else { return };
        finish(&movie.pictures, 2);
        movie.restart();
        assert!(movie.put(&key(HD), 1).unwrap());
        assert_eq!(Feed::Vp8(movie).work(0), [1, 0]);
    }

    #[test]
    fn a_picture_says_whether_it_needs_others_and_whether_somebody_sees_it() {
        for (picture, nature) in [
            (&key(HD)[..], [true, true]),
            (&LATER, [false, true]),
            (&HIDDEN, [false, false]),
        ] {
            assert_eq!(super::nature(picture), Some(nature));
        }
        assert_eq!(super::nature(&LATER[..2]), None);
    }

    #[test]
    fn another_size_begins_another_stream() {
        let (mut movie, seen) = movie(1 << 12);
        let small = [854, 480];
        for picture in [&key(HD)[..], &LATER, &key(HD), &key(small), &LATER] {
            assert!(movie.put(picture, 1).unwrap());
        }
        let begins: Vec<_> = (0..512)
            .filter(|at| bytes(&seen, *at, 4) == [0, 0, 1, BEGIN])
            .map(|at| bytes(&seen, at + 24, 8))
            .collect();
        assert_eq!(begins, [b"VP80\0\x05\xd0\x02", b"VP80\x56\x03\xe0\x01"]);
        // Every head has the size of its own stream.
        let sizes: Vec<_> = (0..512)
            .filter(|at| bytes(&seen, *at, 4) == [0, 0, 1, NEXT])
            .map(|at| [10, 11, 13, 14].map(|i| bytes(&seen, at + i, 1)[0]))
            .collect();
        let [hd, small] = [[5, 0, 2, 0xd0], [3, 0x56, 1, 0xe0]];
        assert_eq!(sizes, [hd, hd, hd, small, small]);
    }

    #[test]
    fn a_movie_begins_with_a_picture_that_says_a_possible_size() {
        let (mut movie, seen) = movie(1 << 12);
        assert!(movie.put(&LATER, 0).is_err() && movie.put(&HIDDEN, 0).is_err());
        for size in [[0, 720], [1280, 0], [2064, 1080]] {
            assert!(movie.put(&key(size), 0).is_err(), "{size:?}");
        }
        // Cut off, or without the three fixed bytes.
        let mut broken = key(HD);
        broken[4] = 0;
        for picture in [&key(HD)[..9], &broken, &LATER[..2], &[]] {
            assert!(movie.put(picture, 0).is_err());
        }
        assert_eq!(
            (bytes(&seen, 0, 4), movie.pictures.is_at_start()),
            (vec![0; 4], true)
        );
        // The upper two bits are no part of the size.
        let wish = key([1280 | 1 << 14, 720 | 3 << 14]);
        assert!(movie.put(&wish, 0).unwrap());
        assert_eq!(bytes(&seen, 0, 48), hd());
    }

    #[test]
    fn everything_waits_for_room_and_is_written_only_once() {
        const SIZE: usize = 136;
        let first = whole(&[hd(), one(&key(HD))]).len();
        let (mut movie, seen) = movie(SIZE as u32);
        assert!(movie.put(&key(HD), 1).unwrap() && movie.put(&HIDDEN, 2).unwrap());
        // Without the hidden one there would be room.
        assert!(first + whole(&[one(&LATER)]).len() + 16 <= SIZE);
        for _ in 0..2 {
            assert!(!movie.put(&LATER, 3).unwrap());
        }
        finish(&movie.pictures, 1);
        assert!(movie.put(&LATER, 3).unwrap() && movie.put(&LATER, 4).unwrap());
        let file = [whole(&[one(&HIDDEN), one(&LATER)]), whole(&[one(&LATER)])].concat();
        for (i, byte) in file.into_iter().enumerate() {
            assert_eq!(bytes(&seen, (first + i) % SIZE, 1), [byte], "{i}");
        }
        assert_eq!(movie.pictures.counts(0), [3, 1]);
        assert!(!movie.end().unwrap());
        finish(&movie.pictures, 3);
        assert!(movie.end().unwrap());
    }

    #[test]
    fn the_begin_of_another_stream_brings_out_the_last_picture() {
        let (mut movie, seen) = movie(1 << 12);
        // Nothing has come, so nothing is left in the decoder.
        assert!(movie.end().unwrap() && movie.pictures.is_at_start());
        assert!(movie.put(&key(HD), 1).unwrap() && movie.put(&HIDDEN, 2).unwrap());
        let first = whole(&[hd(), one(&key(HD))]);
        assert!(movie.end().unwrap());
        // Nobody needs the hidden one any more.
        let file = [&first[..], &hd(), &[0; 8]].concat();
        assert_eq!(bytes(&seen, 0, file.len()), file);
        assert_eq!(movie.pictures.counts(0), [1, 0]);
        // The next movie begins from the start, also with the same size.
        finish(&movie.pictures, 1);
        movie.restart();
        assert!(movie.put(&LATER, 0).is_err() && movie.put(&key(HD), 0).unwrap());
        assert_eq!(bytes(&seen, file.len() - 8, first.len()), first);
        assert_eq!(movie.pictures.counts(0), [1, 0]);
    }
}
