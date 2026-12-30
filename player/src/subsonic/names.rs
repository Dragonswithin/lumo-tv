// SPDX-License-Identifier: GPL-2.0-or-later
//! The names of what a music server has, in the few letters that `lumo_line::hub::valid` allows.
//!
//! The protocol lets a server call its entries whatever it wants, and Navidrome uses capitals. A
//! name for Player says first what it is, and then what the server calls it, with a hyphen before
//! everything that needs one: `Xy_1` is `-xy-5f1`. That can be turned back, and two entries never
//! get the same name.
//!
//! All of them begin with an `s`. Jellyfin's names are hexadecimal numbers, so `is_own` is enough to
//! know whose entry it is.
use crate::library::{Kind, music::Letter};

/// A page is `list.` with a name behind it and has no more than 80 letters.
const LONGEST: usize = 75;

/// A list of the whole server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Top {
    Artists,
    Albums,
    /// What the server got last.
    New,
    /// What somebody has heard last.
    Recent,
    /// Everything that somebody has marked.
    Favorites,
    Playlists,
    /// Another choice each time.
    Mix,
    Songs,
}

impl Top {
    /// In the order of the page.
    pub const ALL: [(Self, &str, &str); 8] = [
        (Self::Artists, "sm-artists", "Artists"),
        (Self::Albums, "sm-albums", "Albums"),
        (Self::New, "sm-new", "Recently Added"),
        (Self::Recent, "sm-recent", "Recently Played"),
        (Self::Favorites, "sm-favorites", "Favorites"),
        (Self::Playlists, "sm-playlists", "Playlists"),
        (Self::Mix, "sm-mix", "Random Mix"),
        (Self::Songs, "sm-songs", "Songs"),
    ];
}

/// The page with all of these.
pub(super) const ROOT: &str = "sm";

/// What a name stands for. A text is what the server calls it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Name {
    Root,
    Top(Top),
    Group(Top, Letter, Option<usize>),
    Artist(String),
    /// Every song of an artist.
    Works(String),
    Album(String),
    Playlist(String),
    Song(String),
    Cover(String),
}

const ARTIST: &str = "sa-";
const WORKS: &str = "sr-";
const ALBUM: &str = "sb-";
const PLAYLIST: &str = "sp-";
const SONG: &str = "st-";
const COVER: &str = "sc-";

/// Whether an entry or a cover with this name belongs to a music server.
pub(crate) fn is_own(name: &str) -> bool {
    Name::read(name).is_some()
}

/// `None` if the server uses other than visible ASCII or if it is too long.
fn write(start: &str, id: &str) -> Option<String> {
    let mut name = String::from(start);
    for byte in id.bytes() {
        match byte {
            b'a'..=b'z' | b'0'..=b'9' => name.push(byte.into()),
            b'A'..=b'Z' => name.extend(['-', byte.to_ascii_lowercase().into()]),
            b'!'..=b'~' => name += &format!("-{byte:02x}"),
            _ => return None,
        }
    }
    (!id.is_empty() && name.len() <= LONGEST).then_some(name)
}

/// The only id whose name this is.
fn read(start: &str, name: &str) -> Option<String> {
    let mut id = String::new();
    let mut rest = name.strip_prefix(start)?.chars();
    while let Some(letter) = rest.next() {
        id.push(match letter {
            '-' => match rest.next()? {
                letter @ 'a'..='z' => letter.to_ascii_uppercase(),
                high => {
                    let byte = high.to_digit(16)? << 4 | rest.next()?.to_digit(16)?;
                    char::from_u32(byte)?
                }
            },
            letter => letter,
        });
    }
    (write(start, &id).as_deref() == Some(name)).then_some(id)
}

/// The name of an entry of the server.
pub(super) fn entry(kind: Kind, id: &str) -> Option<String> {
    let start = match kind {
        Kind::Artist => ARTIST,
        Kind::Album => ALBUM,
        Kind::Folder => PLAYLIST,
        Kind::Song => SONG,
        _ => return None,
    };
    write(start, id)
}

pub(super) fn works(id: &str) -> Option<String> {
    write(WORKS, id)
}

pub(super) fn cover(id: &str) -> Option<String> {
    write(COVER, id)
}

impl Name {
    pub fn read(name: &str) -> Option<Self> {
        let top = Top::ALL.iter().find(|(_, id, _)| *id == name);
        if let Some((top, ..)) = top {
            return Some(Self::Top(*top));
        }
        if name.starts_with("sm-") {
            let (name, group) = match name.rsplit_once("-part-") {
                Some((id, part)) => {
                    let number = part.parse::<usize>().ok()?;
                    if number.to_string() != part {
                        return None;
                    }
                    (id, Some(number))
                }
                None => (name, None),
            };
            let (list, letter) = Letter::read(name);
            let top = match list {
                "sm-artists" => Top::Artists,
                "sm-albums" => Top::Albums,
                _ => return None,
            };
            return Some(Self::Group(top, letter?, group));
        }
        let of = |start| read(start, name);
        Some(match name.get(..3) {
            None if name == ROOT => Self::Root,
            Some(ARTIST) => Self::Artist(of(ARTIST)?),
            Some(WORKS) => Self::Works(of(WORKS)?),
            Some(ALBUM) => Self::Album(of(ALBUM)?),
            Some(PLAYLIST) => Self::Playlist(of(PLAYLIST)?),
            Some(SONG) => Self::Song(of(SONG)?),
            Some(COVER) => Self::Cover(of(COVER)?),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_leads_back_to_what_the_server_calls_it() {
        for id in [
            "1dbXTvn3z5RugjaAK64VcG",
            "a5e6f8f2-1f0b-4a0f-9d0e-5f0f8f7e6d5c",
            "dc-75ESUuvlOYcWHaZPciXX8R:1",
            "al_123",
            "42",
        ] {
            let name = entry(Kind::Album, id).unwrap();
            assert!(lumo_line::hub::valid(&format!("list.{name}")), "{name}");
            assert_eq!(Name::read(&name), Some(Name::Album(id.into())));
            assert!(is_own(&name));
        }
        assert_eq!(cover("Xy_1").unwrap(), "sc--xy-5f1");
        assert_ne!(cover("aB"), cover("ab"));
    }

    #[test]
    fn only_these_are_names_of_a_music_server() {
        for id in ["", "ä", "a b", "a\n", &"X".repeat(40)] {
            assert_eq!(entry(Kind::Song, id), None, "{id}");
        }
        for name in [
            "",
            "s",
            "sa-",
            "sm-films",
            "sx-1",
            "st--",
            "st--4",
            "st--41",
            "st--61",
            "st--7f",
            "0123456789abcdef0123456789abcdef",
            "0123456789abcdef0123456789abcdef-songs",
            "äöü",
        ] {
            assert_eq!(Name::read(name), None, "{name}");
        }
        for (top, name, _) in Top::ALL {
            assert_eq!(Name::read(name), Some(Name::Top(top)));
        }
        assert_eq!(Name::read(ROOT), Some(Name::Root));
    }
}
