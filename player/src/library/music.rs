// SPDX-License-Identifier: GPL-2.0-or-later
//! The lists that a library makes of music.
//!
//! The folders with music are as different as the people who made them. So the page of a library with
//! music does not show them. It has three lists that come from the tags instead: the artists, the
//! albums and all songs. The page of an artist has the albums and one more list with every song,
//! because a song can also be on somebody else's album or on none.
//!
//! A server has no entry for such a list. Its name is the one of the library or of the artist with
//! a word behind it, such as `0123…-albums`. `lumo_line::hub::valid` allows that, and no name of
//! an entry can have it. The chapters of `books` have names of the same kind.
use super::{Item, Kind};
use std::time::Duration;

/// A list that belongs to an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Artists,
    Albums,
    Songs,
}

impl Part {
    const ALL: [(Self, &str, &str); 3] = [
        (Self::Artists, "-artists", "Artists"),
        (Self::Albums, "-albums", "Albums"),
        (Self::Songs, "-songs", "Songs"),
    ];

    /// The entry in this name, and which list of it is meant.
    pub fn read(name: &str) -> (&str, Option<Self>) {
        let mut all = Self::ALL.into_iter();
        let found = all.find_map(|(part, end, _)| Some((name.strip_suffix(end)?, Some(part))));
        found.unwrap_or((name, None))
    }

    /// The same as an entry of a page.
    pub fn item(self, of: &str) -> Item {
        let (_, end, name) = Self::ALL[self as usize];
        Item {
            id: format!("{of}{end}"),
            kind: Kind::Folder,
            name: name.into(),
            show: None,
            season: None,
            episode: None,
            artist: None,
            album: None,
            year: None,
            length: Duration::ZERO,
            position: Duration::ZERO,
            is_seen: false,
            art: None,
        }
    }

    /// What the page of a library with music has.
    pub fn all(of: &str) -> Vec<Item> {
        Self::ALL.map(|(part, ..)| part.item(of)).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_has_a_name_that_leads_back_to_its_entry() {
        let name = "0123456789abcdef0123456789abcdef";
        assert_eq!(Part::read(name), (name, None));
        for item in Part::all(name) {
            assert!(lumo_line::hub::valid(&item.id));
            let (of, part) = Part::read(&item.id);
            assert_eq!((of, &part.unwrap().item(name)), (name, &item));
        }
    }
}
