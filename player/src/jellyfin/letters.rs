// SPDX-License-Identifier: GPL-2.0-or-later
//! The artists, albums and songs of a large music library, a part of them at a time.
//!
//! Reading a list costs the TV about 0.3 s for each 256 entries, again on the way back to it, and
//! `MOST_ITEMS` ends it. Artists and albums of a library with more than `LONG` have a page of letters
//! for that reason, and only the chosen letter is read. Its page has a name like those of
//! `library::music`: the one of the list and a word behind it, such as `0123…-albums-in-b`.
//!
//! The letters are those of the server. It sorts without "The", accents and capitals, and it writes
//! most other alphabets in Latin letters, so "Кино" is at K. Digits and signs come first. A few signs
//! and the alphabets that it writes with such a sign, as Arabic, come after Z.
//!
//! The server cannot look for songs in this way. It puts the number on the record before the title
//! in the name that it compares, "0007 - The Bells". Reading tens of thousands of them takes longer
//! than a call has. So a library with more than `LONG` songs offers a few by chance, for listening.
//! Each of the others is on the page of its artist and its album, and Search finds it.
//!
//! Folders of films have no letters. The server compares their names in another way than those of
//! music, and signs between Z and a would be at no letter.
use super::*;
use crate::library::music::Part;

/// More entries than this have letters. They come in eight answers, about two seconds on the TV.
const LONG: usize = 2048;
/// As many as one page shows without groups. That is music for some hours.
const CHANCE: usize = 56;
const IN: &str = "-in-";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Letter {
    Signs,
    One(char),
    Other,
}

impl Letter {
    fn all() -> impl Iterator<Item = Self> {
        let letters = ('a'..='z').map(Self::One);
        [Self::Signs]
            .into_iter()
            .chain(letters)
            .chain([Self::Other])
    }

    /// The word in the name of its page, and its title.
    fn names(self) -> (String, String) {
        match self {
            Self::Signs => ("signs".into(), "0 – 9 and Signs".into()),
            Self::One(letter) => (letter.into(), letter.to_ascii_uppercase().into()),
            Self::Other => ("other".into(), "Other".into()),
        }
    }

    /// The list in the name of a page, and which letter of it is meant.
    pub(super) fn read(name: &str) -> (&str, Option<Self>) {
        let find = || {
            let (list, word) = name.rsplit_once(IN)?;
            let letter = Self::all().find(|letter| letter.names().0 == word)?;
            Some((list, Some(letter)))
        };
        find().unwrap_or((name, None))
    }

    fn page(self, list: &str) -> Item {
        let (word, title) = self.names();
        Item::new(format!("{list}{IN}{word}"), Kind::Folder, title)
    }

    /// The part of a question that limits its answer to this letter.
    fn filter(self) -> String {
        match self {
            Self::Signs => "NameLessThan=a&".into(),
            Self::One(letter) => format!("NameStartsWith={letter}&"),
            // The sign after "z".
            Self::Other => "NameStartsWithOrGreater=%7B&".into(),
        }
    }
}

impl Active {
    /// The lists of a library with music. The row for the songs says it if there are too many.
    pub(super) fn music(&self, name: &str, until: Instant) -> Result<Vec<Item>> {
        let mut lists = Part::all(name);
        let songs = music::place(Kind::Folder, name, Some(Part::Songs))?;
        // Without an answer in time, the row has only its usual name.
        let until = until.min(Instant::now() + Duration::from_secs(2));
        match self.count(&songs, until) {
            Err(EXPIRED) => return Err(EXPIRED),
            Ok(all) if all > LONG => {
                let row = &mut lists[Part::Songs as usize];
                row.name = "Random Songs".into();
                row.note = Some(format!("{CHANCE} of {all} songs"));
            }
            _ => {}
        }
        Ok(lists)
    }

    /// One of these lists, which the server has at this place. `list` is the name of its page.
    pub(super) fn of_music(
        &self,
        list: &str,
        (name, part): (&str, Part),
        letter: Option<Letter>,
        until: Instant,
    ) -> Result<Vec<Item>> {
        let place = music::place(Kind::Folder, name, Some(part))?;
        match (part, letter) {
            (Part::Songs, Some(_)) => Err(GONE),
            (_, Some(letter)) => {
                self.entries(&format!("{place}{}", letter.filter()), MOST_ITEMS, until)
            }
            (_, None) => match self.unless_longer(&place, LONG, until)? {
                Some(items) => Ok(items),
                None if part == Part::Songs => self.entries(&music::by_chance(name), CHANCE, until),
                None => {
                    // Most libraries have nothing there, and an empty page helps nobody.
                    let other = format!("{place}{}", Letter::Other.filter());
                    let has_other = !self.entries(&other, 1, until)?.is_empty();
                    let letters = Letter::all().filter(|one| *one != Letter::Other || has_other);
                    Ok(letters.map(|letter| letter.page(list)).collect())
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::checks::{library, serve};
    use super::*;

    const MUSIC: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    // A library with this many artists, albums and songs. Four names in thirteen have a letter
    // of their own, the first one a sign, and `other` names are behind Z.
    fn answer(path: &str, count: usize, other: usize) -> Value {
        let value = |key: &str| {
            let (_, rest) = path.split_once(&format!("{key}="))?;
            Some(rest.split(['&', ' ']).next().unwrap())
        };
        if path.contains(&format!("/Items/{MUSIC}")) {
            return json!({"Id":MUSIC,"Name":"Music","Type":"CollectionFolder","CollectionType":"music"});
        }
        let kind = value("IncludeItemTypes").unwrap_or("MusicArtist");
        let is_song = kind == "Audio";
        // The names as the server compares them, in its order.
        let names = (0..count).map(|i| match i {
            _ if is_song => format!("{:04} - song {i:05}", i % 12 + 1),
            _ if i < 40 => format!("#{i:05}"),
            _ if i >= count - other => format!("~{i:05}"),
            _ => format!("{}{i:05}", char::from(b'a' + ((i - 40) * 26 / count) as u8)),
        });
        let names: Vec<_> = names
            .filter(|name| value("NameLessThan").is_none_or(|end| &**name < end))
            .filter(|name| value("NameStartsWith").is_none_or(|start| name.starts_with(start)))
            .filter(|name| value("NameStartsWithOrGreater").is_none_or(|_| &**name >= "{"))
            .collect();
        let [start, limit] =
            ["StartIndex", "Limit"].map(|key| value(key).unwrap().parse().unwrap());
        let items = names.iter().skip(start).take(limit).map(|name| {
            let id = name
                .bytes()
                .fold(7_u128, |sum, byte| sum * 131 + byte as u128);
            json!({"Id":format!("{id:032x}"),"Name":name,"Type":kind})
        });
        json!({"Items":items.collect::<Vec<_>>(),"StartIndex":start,"TotalRecordCount":names.len()})
    }

    fn open(address: &str, name: &str) -> Vec<Item> {
        library(address, "12.4.0").list(name, end()).unwrap()
    }

    #[test]
    fn a_long_list_has_letters_which_together_are_the_whole_of_it() {
        let count = 6000;
        for (list, other) in [("albums", 3), ("artists", 0)] {
            let list = format!("{MUSIC}-{list}");
            let calls = serve(
                |path| answer(path, count, other),
                |address| {
                    let letters = open(address, &list);
                    let titles: Vec<_> = letters.iter().map(|item| &*item.name).collect();
                    assert_eq!(titles[..3], ["0 – 9 and Signs", "A", "B"]);
                    assert_eq!(titles.len(), 27 + (other > 0) as usize);
                    assert_eq!(
                        *titles.last().unwrap(),
                        if other > 0 { "Other" } else { "Z" }
                    );
                    assert!(
                        letters
                            .iter()
                            .all(|item| lumo_line::hub::valid(&format!("list.{}.99", item.id)))
                    );
                    let all: Vec<_> = letters
                        .iter()
                        .flat_map(|item| open(address, &item.id))
                        .collect();
                    let mut ids: Vec<_> = all.iter().map(|item| &item.id).collect();
                    ids.sort();
                    ids.dedup();
                    assert_eq!((all.len(), ids.len()), (count, count));
                },
            );
            // What the library is, one answer of the list, and whether something is behind Z.
            assert!(calls[1].contains("StartIndex=0") && calls[2].contains("%7B"));
            assert!(
                calls[3].contains(&format!("/Items/{MUSIC}")),
                "{}",
                calls[3]
            );
        }
    }

    #[test]
    fn a_short_list_comes_as_it_is() {
        for list in ["albums", "artists", "songs"] {
            let calls = serve(
                |path| answer(path, 300, 0),
                |address| {
                    let items = open(address, &format!("{MUSIC}-{list}"));
                    assert_eq!(items.len(), 300, "{list}");
                    assert!(items.iter().all(|item| item.kind != Kind::Folder));
                },
            );
            assert_eq!(calls.len(), 3, "{list}");
        }
    }

    #[test]
    fn very_many_songs_are_offered_by_chance_and_the_row_says_it() {
        for (count, name, note) in [
            (LONG, "Songs", None),
            (60_000, "Random Songs", Some("56 of 60000 songs")),
        ] {
            serve(
                |path| answer(path, count, 0),
                |address| {
                    let lists = open(address, MUSIC);
                    let songs = lists.last().unwrap();
                    assert_eq!((&*songs.name, songs.note.as_deref()), (name, note));
                    assert_eq!(songs.id, format!("{MUSIC}-songs"));
                },
            );
        }
        let calls = serve(
            |path| answer(path, 60_000, 0),
            |address| {
                assert_eq!(open(address, &format!("{MUSIC}-songs")).len(), CHANCE);
            },
        );
        assert!(calls[2].contains("SortBy=Random") && calls[2].contains("Limit=56"));
        assert_eq!(calls.len(), 3);
    }

    #[test]
    fn only_artists_and_albums_have_letters() {
        for name in ["songs-in-a", "albums-in-aa", "albums-in-", "in-a"] {
            serve(
                |path| answer(path, 9, 0),
                |address| {
                    let result = library(address, "12.4.0").list(&format!("{MUSIC}-{name}"), end());
                    assert!(result.is_err(), "{name}");
                },
            );
        }
    }
}
