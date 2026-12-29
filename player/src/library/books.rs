// SPDX-License-Identifier: GPL-2.0-or-later
//! An audiobook as a list of chapters, with one place in it.
//!
//! A book is one long file with marks in it, a folder with a file for each chapter, or both. Nobody who
//! listens cares which. So the list of a book has its chapters, and `Item::id` says where each one is:
//! the file and a number behind it, such as `0123…-754000` for 12 min 34 s. No entry of a server has
//! such a name, and `lumo_line::hub::valid` allows it.
//!
//! A server has an entry for each file. The files of one folder are a book if the tag for the album is
//! the same in all of them, or missing in all of them. In every other list `merge` leaves one entry for
//! each book.
//!
//! A server keeps a place for each file, but a person has one for the whole book: everything before it
//! counts as heard and nothing after it, also for somebody who hears the book again. `chapters` makes
//! that from what the server knows, and `stop` keeps it when the playback ends.
use super::{Item, Kind};
use std::collections::HashSet;
use std::time::Duration;

/// A chapter that is shorter than this is a mistake in the file.
const SHORTEST: Duration = Duration::from_secs(1);

/// One file of a book, as the server knows it.
pub struct File {
    /// Its `position` and `is_seen` are about this file alone.
    pub item: Item,
    /// Its number on a disc and the one of the disc, if somebody has written them down.
    pub number: Option<(u32, u32)>,
    /// Where the chapters in it begin, and what they are called.
    pub marks: Vec<(Duration, Option<String>)>,
    /// When somebody has heard it last. A later time is a greater text.
    pub heard: Option<String>,
}

/// The name of the chapter that begins there.
pub fn name(file: &str, start: Duration) -> String {
    format!("{file}-{}", start.as_millis())
}

/// The file in this name, and where the chapter begins in it. Any other entry is a file from its
/// beginning.
pub fn read(name: &str) -> (&str, Option<Duration>) {
    let is_number = |s: &&str| (1..=12).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    let parts = name.rsplit_once('-');
    let found = parts.and_then(|(file, start)| {
        let start = Some(start).filter(is_number)?.parse().ok()?;
        Some((file, Some(Duration::from_millis(start))))
    });
    found.unwrap_or((name, None))
}

/// Whether these files of a folder are one book.
pub fn is_one(items: &[Item]) -> bool {
    let is_file = |item: &Item| item.kind == Kind::Book && item.album == items[0].album;
    items.len() > 1 && items.iter().all(is_file)
}

/// One entry for each book. What the server knows about a single file says little about a book of
/// several files, so that is left out.
pub fn merge(items: Vec<Item>) -> Vec<Item> {
    let mut seen = HashSet::new();
    let one = |mut item: Item| {
        let Some(book) = item.album.take_if(|_| item.kind == Kind::Book) else {
            return Some(item);
        };
        if book != item.name {
            (item.length, item.position) = Default::default();
            item.is_seen = false;
        }
        item.name = book;
        let is_new = seen.insert((item.name.clone(), item.artist.clone()));
        is_new.then_some(item)
    };
    items.into_iter().filter_map(one).collect()
}

/// Where the chapters of this file begin. The first one always has the beginning of the file.
fn starts(file: &File) -> Vec<(Duration, Option<String>)> {
    let end = file.item.length;
    let mut starts: Vec<(Duration, Option<String>)> = Vec::new();
    for (at, name) in &file.marks {
        let is_after = starts
            .last()
            .is_none_or(|(last, _)| *at >= *last + SHORTEST);
        if is_after && *at + SHORTEST <= end {
            starts.push((*at, name.clone()));
        }
    }
    if starts.len() < 2 {
        return vec![(Duration::ZERO, None)];
    }
    starts[0].0 = Duration::ZERO;
    starts
}

/// All chapters of a book in their order, with its place. The files come as the server sorts them.
pub fn chapters(book: &str, mut files: Vec<File>) -> Vec<Item> {
    if files.iter().all(|file| file.number.is_some()) {
        files.sort_by_key(|file| file.number);
    }
    // In which file somebody is, and where. The end of one is the beginning of the next one.
    let last = (0..files.len())
        .filter(|&at| files[at].heard.is_some())
        .max_by(|&a, &b| files[a].heard.cmp(&files[b].heard));
    let place = match last {
        Some(at) if files[at].item.is_seen && files[at].item.position.is_zero() => {
            (at + 1, Duration::ZERO)
        }
        Some(at) => (at, files[at].item.position),
        None => (0, Duration::ZERO),
    };
    let mut chapters = Vec::new();
    for (at, file) in files.iter().enumerate() {
        let starts = starts(file);
        let count = starts.len();
        for (number, (start, name)) in starts.iter().enumerate() {
            let end = starts
                .get(number + 1)
                .map_or(file.item.length, |next| next.0);
            let is_here =
                at == place.0 && *start <= place.1 && (place.1 < end || number + 1 == count);
            // Some people give all files the name of the book.
            let is_named = count == 1 && (files.len() == 1 || file.item.name != book);
            let title = name
                .clone()
                .or_else(|| is_named.then(|| file.item.name.clone()));
            let number_of_all = chapters.len() + 1;
            chapters.push(Item {
                id: self::name(&file.item.id, *start),
                kind: Kind::Chapter,
                name: title.unwrap_or_else(|| format!("Chapter {number_of_all}")),
                album: (files.len() > 1 || count > 1).then(|| book.into()),
                length: end.saturating_sub(*start),
                position: if is_here {
                    place.1 - *start
                } else {
                    Duration::ZERO
                },
                is_seen: at < place.0 || at == place.0 && !is_here && *start < place.1,
                ..file.item.clone()
            });
        }
    }
    chapters
}

/// Which chapter goes on, if somebody has begun with the book and is not through.
pub fn resume(chapters: &[Item]) -> Option<usize> {
    let at = chapters.iter().position(|item| !item.is_seen)?;
    (chapters[at].kind == Kind::Chapter && (at > 0 || !chapters[at].position.is_zero()))
        .then_some(at)
}

/// Somebody has stopped in this chapter, or has heard all of the book.
pub fn stop(chapters: &mut [Item], at: usize, position: Duration, finished: bool) {
    for (number, item) in chapters.iter_mut().enumerate() {
        let is_here = number == at && !finished;
        item.is_seen = finished || number < at;
        item.position = if is_here { position } else { Duration::ZERO };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3600;

    fn file(id: char, name: &str, seconds: u64) -> File {
        File {
            item: Item {
                id: id.to_string().repeat(32),
                kind: Kind::Book,
                name: name.into(),
                show: None,
                season: None,
                episode: None,
                artist: Some("Ada Reed".into()),
                album: None,
                year: None,
                length: Duration::from_secs(seconds),
                position: Duration::ZERO,
                is_seen: false,
                art: None,
            },
            number: None,
            marks: Vec::new(),
            heard: None,
        }
    }

    fn marked(seconds: &[u64]) -> File {
        let mut book = file('a', "Harbor", 3 * HOUR);
        let mark = |at: &u64| (Duration::from_secs(*at), Some(format!("At {at}")));
        book.marks = seconds.iter().map(mark).collect();
        book
    }

    fn state(chapters: &[Item]) -> Vec<(&str, u64, bool)> {
        let one = |item: &Item| (item.position.as_secs(), item.is_seen);
        let all = chapters.iter().map(|item| (item, one(item)));
        all.map(|(item, (at, seen))| (item.name.as_str(), at, seen))
            .collect()
    }

    #[test]
    fn the_tag_says_which_files_are_one_book() {
        let entry = |name: &str, album: Option<&str>| Item {
            album: album.map(Into::into),
            position: Duration::from_secs(600),
            ..file('a', name, HOUR).item
        };
        let [one, two] = ["Chapter 1", "Chapter 2"].map(|name| entry(name, Some("Long Road")));
        let other = entry("Harbor", Some("Harbor"));
        assert!(is_one(&[one.clone(), two.clone()]));
        assert!(is_one(&["01", "02"].map(|name| entry(name, None))));
        let film = Item {
            kind: Kind::Film,
            ..one.clone()
        };
        for others in [
            &[][..],
            std::slice::from_ref(&one),
            &[one.clone(), other.clone()],
            &[one.clone(), film],
        ] {
            assert!(!is_one(others));
        }
        let loose = entry("Loose", None);
        let books = merge(vec![one, other, two, loose]);
        let known = |item: &Item| {
            (
                item.name.clone(),
                item.position.as_secs(),
                item.album.clone(),
            )
        };
        let known: Vec<_> = books.iter().map(known).collect();
        let expected = [("Long Road", 0), ("Harbor", 600), ("Loose", 600)];
        assert_eq!(known, expected.map(|(name, at)| (name.into(), at, None)));
        assert_eq!(books[0].artist.as_deref(), Some("Ada Reed"));
    }

    #[test]
    fn a_name_leads_to_a_place_in_a_file() {
        let file = "0123456789abcdef0123456789abcdef";
        let long = Duration::from_millis(754_000);
        assert!(lumo_line::hub::valid(&name(file, long)));
        assert_eq!(read(&name(file, long)), (file, Some(long)));
        assert_eq!(
            read(&name(file, Duration::ZERO)),
            (file, Some(Duration::ZERO))
        );
        for other in [file, "0123-songs", "0123-", "0123-1234567890123", "-+1"] {
            assert_eq!(read(other), (other, None));
        }
    }

    #[test]
    fn one_file_has_its_marks_as_chapters() {
        let mut book = marked(&[5, HOUR, HOUR, 2 * HOUR, 4 * HOUR]);
        book.item.position = Duration::from_secs(HOUR + 60);
        book.heard = Some("2026".into());
        let list = chapters("Harbor", vec![book]);
        assert_eq!(
            state(&list),
            [
                ("At 5", 0, true),
                ("At 3600", 60, false),
                ("At 7200", 0, false)
            ]
        );
        assert_eq!(list[0].id, format!("{}-0", "a".repeat(32)));
        assert!(
            list.iter()
                .all(|item| item.length == Duration::from_secs(HOUR))
        );
        assert_eq!(list[1].album.as_deref(), Some("Harbor"));
        assert_eq!(resume(&list), Some(1));
        // One mark is none, and the book has the name of its file.
        let list = chapters("Harbor", vec![marked(&[0])]);
        assert_eq!(
            (state(&list), resume(&list)),
            (vec![("Harbor", 0, false)], None)
        );
        assert_eq!(
            (list[0].album.as_deref(), list[0].artist.as_deref()),
            (None, Some("Ada Reed"))
        );
    }

    #[test]
    fn many_files_have_the_place_of_the_last_one() {
        let book = |heard: [(&str, u64, bool); 3]| {
            let files = ["Two", "One", "Three"]
                .iter()
                .zip([2, 1, 3])
                .zip(['b', 'a', 'c']);
            let files = files.zip([heard[1], heard[0], heard[2]]);
            let files = files.map(|(((name, number), id), (when, at, seen))| {
                let mut file = file(id, name, HOUR);
                file.number = Some((1, number));
                file.heard = (!when.is_empty()).then(|| when.into());
                file.item.position = Duration::from_secs(at);
                file.item.is_seen = seen;
                file
            });
            chapters("Long Road", files.collect())
        };
        let nobody = book([("", 0, false); 3]);
        assert_eq!(
            state(&nobody),
            [("One", 0, false), ("Two", 0, false), ("Three", 0, false)]
        );
        assert_eq!(resume(&nobody), None);
        let second = book([("1", 0, true), ("2", 600, false), ("", 0, false)]);
        assert_eq!(
            state(&second),
            [("One", 0, true), ("Two", 600, false), ("Three", 0, false)]
        );
        // The server forgets a place in the first minutes, but not when that was.
        let third = book([("1", 0, true), ("2", 600, false), ("3", 0, false)]);
        assert_eq!(
            (state(&third)[1], resume(&third)),
            (("Two", 0, true), Some(2))
        );
        // At the end of a file the next one is due, and after the last one nothing is.
        let border = book([("1", 0, true), ("", 0, false), ("", 0, false)]);
        assert_eq!(resume(&border), Some(1));
        let all = book([("1", 0, true), ("2", 0, true), ("3", 0, true)]);
        assert!(all.iter().all(|item| item.is_seen) && resume(&all).is_none());
        // Somebody hears it again.
        let again = book([("4", 1200, true), ("2", 0, true), ("3", 0, true)]);
        assert_eq!(
            state(&again),
            [("One", 1200, false), ("Two", 0, false), ("Three", 0, false)]
        );
    }

    #[test]
    fn chapters_without_a_name_have_a_number() {
        let files = ["a", "b"].map(|id| {
            let mut file = marked(&[0, HOUR]);
            file.item.id = id.repeat(32);
            file.marks[1].1 = None;
            file
        });
        let names = |chapters: &[Item]| chapters.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        let list = chapters("Harbor", files.into());
        assert_eq!(names(&list), ["At 0", "Chapter 2", "At 0", "Chapter 4"]);
        let same = ['a', 'b'].map(|id| file(id, "Harbor", HOUR));
        let list = chapters("Harbor", same.into());
        assert_eq!(names(&list), ["Chapter 1", "Chapter 2"]);
        assert_eq!(list[0].album.as_deref(), Some("Harbor"));
    }

    #[test]
    fn a_stop_moves_the_one_place() {
        let mut list = chapters("Harbor", vec![marked(&[0, HOUR, 2 * HOUR])]);
        stop(&mut list, 2, Duration::from_secs(9), false);
        assert_eq!(
            state(&list),
            [
                ("At 0", 0, true),
                ("At 3600", 0, true),
                ("At 7200", 9, false)
            ]
        );
        stop(&mut list, 0, Duration::from_secs(5), false);
        assert_eq!(
            state(&list),
            [
                ("At 0", 5, false),
                ("At 3600", 0, false),
                ("At 7200", 0, false)
            ]
        );
        stop(&mut list, 2, Duration::from_secs(HOUR), true);
        assert!(
            list.iter()
                .all(|item| item.is_seen && item.position.is_zero())
        );
        assert_eq!(resume(&list), None);
    }
}
