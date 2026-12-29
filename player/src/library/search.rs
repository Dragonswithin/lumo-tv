// SPDX-License-Identifier: GPL-2.0-or-later
//! The order of what a server has found.
//!
//! A server compares words with names and knows nothing about what somebody means. In a library with
//! music, a word from the title of a film is in many songs too. `ranked` puts an entry with exactly
//! these words first, then what fills an evening, and songs at the end. Entries of one kind keep the
//! order of the server, which is by how well they match.
use super::{Item, Kind};

/// What was found for `words`, without the episodes of a show that is found itself. Files without a
/// title have the name of their show in their own.
pub fn ranked(words: &str, mut items: Vec<Item>) -> Vec<Item> {
    let words = words.trim().to_lowercase();
    items.retain(|item| {
        let show = item.show.as_ref().filter(|_| item.kind == Kind::Episode);
        show.is_none_or(|show| !show.to_lowercase().contains(&words))
    });
    items.sort_by_key(|item| match item.kind {
        _ if item.name.to_lowercase() == words => 0,
        Kind::Film | Kind::Show | Kind::Season | Kind::Folder => 1,
        Kind::Episode => 2,
        Kind::Artist | Kind::Album | Kind::Book => 3,
        Kind::Song | Kind::Chapter => 4,
    });
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_film_comes_before_songs_and_the_exact_name_before_all() {
        let item = |name: &str, kind: Kind, show: Option<&str>| Item {
            id: name.into(),
            kind,
            name: name.into(),
            show: show.map(Into::into),
            season: None,
            episode: None,
            artist: None,
            album: None,
            year: None,
            length: Duration::ZERO,
            position: Duration::ZERO,
            is_seen: false,
            art: None,
        };
        let found = vec![
            item("Harbor Wall", Kind::Song, None),
            item("Harbor", Kind::Song, None),
            item("Old Harbor", Kind::Album, None),
            item("Harbor S01E01", Kind::Episode, Some("Harbor Nights")),
            item("The Harbor", Kind::Episode, Some("Radio")),
            item("Harbor Nights", Kind::Show, None),
            item("Harbor Films", Kind::Folder, None),
            item("Another Harbor", Kind::Film, None),
        ];
        let ranked = |found| ranked(" harbor ", found);
        let found = ranked(found);
        let names: Vec<_> = found.iter().map(|item| item.name.as_str()).collect();
        let expected = [
            "Harbor",
            "Harbor Nights",
            "Harbor Films",
            "Another Harbor",
            "The Harbor",
            "Old Harbor",
            "Harbor Wall",
        ];
        assert_eq!(names, expected);
        assert_eq!(ranked(found.clone()), found);
    }
}
