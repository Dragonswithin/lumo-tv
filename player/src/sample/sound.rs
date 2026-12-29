// SPDX-License-Identifier: GPL-2.0-or-later
//! What somebody can listen to in the sample: two artists with their albums, and two audiobooks.
//!
//! One book is a file with three marks in it, and the other one a folder with a file for each
//! chapter. `files` gives them as a server keeps them, so the stand-in server needs no list of its
//! own. Every sound is as long as it says, and silent.
use super::{Entry, GONE, Sample, sorted_as};
use crate::library::{Item, Kind, Result, Song, books, music::Part};
use std::io::Cursor;
use std::time::Duration;

/// A frame of stereo in AAC at 48 kHz with nothing to hear, and how many samples it lasts.
const SILENCE: [u8; 13] = [
    0xff, 0xf1, 0x4c, 0x80, 0x01, 0xbf, 0xfc, 0x21, 0x10, 0x04, 0x60, 0x8c, 0x1c,
];
const SAMPLES: u128 = 1024;
const BAND: &str = "The Lanterns";
const SINGER: &str = "Nora Vale";
const READER: &str = "Ines Hart";
/// The book in several files, and its folder.
pub const FOLDER: &str = "Long Winter";

impl Sample {
    /// Two artists, one with two albums, and a song that nobody has given a tag.
    pub(super) fn music(&mut self, root: usize) {
        let music = self.add(root, Kind::Folder, "Music");
        let guest = format!("{SINGER}, {BAND}");
        let band = self.add(music, Kind::Artist, BAND);
        let singer = self.add(music, Kind::Artist, SINGER);
        for (artist, name, year, songs) in [
            (
                band,
                "Low Water",
                2023,
                &[
                    ("Morning Ferry", BAND, 221),
                    ("Harbor Wall", BAND, 252),
                    ("Tide Table", BAND, 178),
                    ("The Long Way Round", BAND, 320),
                ][..],
            ),
            (
                band,
                "Second Wind",
                2025,
                &[("Kite Season", BAND, 205), ("Upstairs", BAND, 187)],
            ),
            (
                singer,
                "Paper Maps",
                2024,
                &[("Unfolded", SINGER, 233), ("North of Here", &guest, 264)],
            ),
        ] {
            let album = self.add(artist, Kind::Album, name);
            let owner = self.entries[artist].item.name.clone();
            let item = &mut self.entries[album].item;
            (item.artist, item.year) = (Some(owner), Some(year));
            for (song, artist, seconds) in songs {
                let song = self.song_of(album, song, *seconds);
                let item = &mut self.entries[song].item;
                (item.artist, item.year) = (Some((*artist).into()), Some(year));
                item.album = Some(name.into());
            }
        }
        self.song_of(music, "Street Recording", 95);
    }

    fn song_of(&mut self, parent: usize, name: &str, seconds: u64) -> usize {
        let song = self.add(parent, Kind::Song, name);
        self.entries[song].item.length = Duration::from_secs(seconds);
        song
    }

    /// One of the lists that a server makes from the tags.
    pub(super) fn part(&self, of: usize, part: Part) -> Result<Vec<Item>> {
        let owner = &self.entries[of].item;
        let kind = match part {
            Part::Artists => Kind::Artist,
            Part::Albums => Kind::Album,
            Part::Songs => Kind::Song,
        };
        let plays_in = |item: &Item| {
            let artists = item.artist.as_deref().unwrap_or_default();
            artists.split(", ").any(|name| name == owner.name)
        };
        let items = self.entries.iter().skip(1).map(|entry| &entry.item);
        let items = items.filter(|item| item.kind == kind);
        Ok(match owner.kind {
            Kind::Folder if self.is_music(of) => {
                let mut items: Vec<_> = items.cloned().collect();
                items.sort_by_key(|item| sorted_as(&item.name));
                items
            }
            Kind::Artist if part == Part::Songs => {
                let mut items: Vec<_> = items.filter(|item| plays_in(item)).cloned().collect();
                items.sort_by_key(|item| item.album.clone());
                items
            }
            _ => return Err(GONE),
        })
    }

    pub(super) fn is_music(&self, number: usize) -> bool {
        let entry = &self.entries[number];
        entry.item.kind == Kind::Folder && entry.item.name == "Music"
    }

    /// A book in one file and one in three.
    pub(super) fn books(&mut self, root: usize) {
        let all = self.add(root, Kind::Folder, "Books");
        let salt = self.file(all, "The Salt Road", READER, 7_260);
        self.entries[salt].marks = &[(0, "Cast Off"), (1_830, "The Narrows"), (4_200, "Landfall")];
        let folder = self.add(all, Kind::Folder, FOLDER);
        // By name, the last one would be the first.
        for (at, name) in ["Snow", "Thaw", "After"].into_iter().enumerate() {
            let file = self.file(folder, name, SINGER, 1_500 + 300 * at as u64);
            let item = &mut self.entries[file].item;
            (item.episode, item.album) = (Some(at as u32 + 1), Some(FOLDER.into()));
        }
    }

    fn file(&mut self, parent: usize, name: &str, author: &str, seconds: u64) -> usize {
        let file = self.song_of(parent, name, seconds);
        let item = &mut self.entries[file].item;
        (item.kind, item.artist) = (Kind::Book, Some(author.into()));
        file
    }

    /// The files of books in this folder, or this one.
    pub fn files(&self, id: &str) -> Result<Vec<books::File>> {
        let of = self.find(id)?;
        let is_there = |(at, entry): &(usize, &Entry)| {
            (*at == of || entry.parent == of) && entry.item.kind == Kind::Book
        };
        let entries = self.entries.iter().enumerate().filter(is_there);
        let file = |(_, entry): (usize, &Entry)| books::File {
            item: Item {
                episode: None,
                ..entry.item.clone()
            },
            number: entry.item.episode.map(|number| (1, number)),
            marks: entry
                .marks
                .iter()
                .map(|(at, name)| (Duration::from_secs(*at), Some((*name).into())))
                .collect(),
            heard: (entry.heard > 0).then(|| format!("2026-12-28T12:{:02}", entry.heard)),
        };
        Ok(entries.map(file).collect())
    }

    /// The list of a book, or of the folder that is one.
    pub(super) fn chapters(&self, of: usize) -> Option<Vec<Item>> {
        let item = &self.entries[of].item;
        let folder = match item.kind {
            Kind::Folder if item.name == FOLDER => of,
            Kind::Book if item.album.is_some() => self.entries[of].parent,
            Kind::Book => of,
            _ => return None,
        };
        let name = &self.entries[folder].item.name;
        let files = self.files(&self.entries[folder].item.id).ok()?;
        Some(books::chapters(name, files))
    }

    pub(super) fn sound(&mut self, id: &str, from: Duration) -> Result<Song> {
        let number = self.find(books::read(id).0)?;
        let item = &self.entries[number].item;
        if !matches!(item.kind, Kind::Song | Kind::Book) {
            return Err(GONE);
        }
        let frames = |time: Duration| time.as_millis() * 48 / SAMPLES;
        let first = frames(from.min(item.length));
        let count = usize::try_from(frames(item.length) - first).map_err(|_| GONE)?;
        self.opened = Some(number);
        Ok(Song {
            stream: Box::new(Cursor::new(SILENCE.repeat(count))),
            from: Duration::from_micros((first * SAMPLES * 1000 / 48) as u64),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{MINUTE, id};
    use super::*;
    use crate::library::{Library, Moment};
    use std::io::Read;

    #[test]
    fn music_has_lists_of_artists_albums_and_songs() {
        let mut sample = Sample::default();
        let mut list = |id: &str| sample.list(id).unwrap();
        let names = |items: &[Item]| -> Vec<String> {
            items.iter().map(|item| item.name.clone()).collect()
        };
        let music = list(&id(0)).remove(2);
        let lists = list(&music.id);
        assert_eq!(names(&lists), ["Artists", "Albums", "Songs"]);
        let [artists, albums, songs] = [0, 1, 2].map(|at| list(&lists[at].id));
        assert_eq!(names(&artists), ["The Lanterns", "Nora Vale"]);
        assert_eq!(names(&albums), ["Low Water", "Paper Maps", "Second Wind"]);
        assert_eq!(songs.len(), 9);
        let of_band = list(&artists[0].id);
        assert_eq!(names(&of_band), ["Low Water", "Second Wind", "Songs"]);
        assert_eq!(list(&of_band[0].id)[1].name, "Harbor Wall");
        // The song on the album of somebody else counts too.
        let all = list(&of_band[2].id);
        assert_eq!((all.len(), &*all[4].name), (7, "North of Here"));
        assert_eq!(sample.title(&all[0].id), Err(GONE));
        assert_eq!(sample.list(&format!("{}-songs", all[0].id)), Err(GONE));
    }

    #[test]
    fn the_next_song_is_open_while_the_last_one_plays() {
        let mut sample = Sample::default();
        let mut find = |name| sample.search(name).unwrap().remove(0).id;
        let [first, second] = ["Morning Ferry", "Harbor Wall"].map(&mut find);
        assert!(sample.song(&second[..31], Duration::ZERO).is_err());
        sample.song(&first, Duration::ZERO).unwrap();
        sample.report(Moment::Begins, Duration::ZERO).unwrap();
        let mut late = sample.song(&second, Duration::from_secs(250)).unwrap();
        assert!(late.from <= Duration::from_secs(250));
        let mut data = Vec::new();
        late.stream.read_to_end(&mut data).unwrap();
        // Two seconds of 47 frames.
        assert_eq!(data.len() / SILENCE.len(), 94);
        sample.report(Moment::Ends, MINUTE).unwrap();
        let is_seen = |id: &str| sample.item(id).unwrap().is_seen;
        assert_eq!([&first, &second].map(|id| is_seen(id)), [true, false]);
        assert_eq!(sample.begun.len(), 2);
        sample.report(Moment::Begins, Duration::ZERO).unwrap();
        assert!(sample.item(&second).unwrap().is_seen);
    }

    #[test]
    fn a_book_has_chapters_from_one_file_or_from_many() {
        let mut sample = Sample::default();
        let shelf = sample.list(&id(0)).unwrap().remove(3);
        let books = sample.list(&shelf.id).unwrap();
        let names = |items: &[Item]| -> Vec<String> {
            items.iter().map(|item| item.name.clone()).collect()
        };
        assert_eq!(names(&books), ["The Salt Road", FOLDER]);
        let salt = sample.list(&books[0].id).unwrap();
        assert_eq!(names(&salt), ["Cast Off", "The Narrows", "Landfall"]);
        assert_eq!(salt[2].length, 51 * MINUTE);
        let winter = sample.list(&books[1].id).unwrap();
        assert_eq!(names(&winter), ["Snow", "Thaw", "After"]);
        // What the server knows about a file moves the place in the book.
        for (chapter, at) in [(&salt[1], 1_900), (&winter[1], 600)] {
            let at = Duration::from_secs(at);
            sample.song(&chapter.id, at).unwrap();
            sample.report(Moment::Begins, at).unwrap();
            sample.report(Moment::Ends, at).unwrap();
        }
        let salt = sample.list(&books[0].id).unwrap();
        assert!(salt[0].is_seen && salt[1].position == Duration::from_secs(70));
        let begun = sample.home().unwrap().begun;
        assert_eq!(names(&begun)[..2], [FOLDER, "The Salt Road"]);
        // The entry of one file leads to all of the book.
        let again = sample.list(&begun[0].id).unwrap();
        assert_eq!(names(&again), names(&winter));
        assert_eq!(books::resume(&again), Some(1));
        assert_eq!(names(&sample.search("salt").unwrap()), ["The Salt Road"]);
        assert!(sample.search("thaw").unwrap().is_empty());
    }
}
