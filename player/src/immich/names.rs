// SPDX-License-Identifier: GPL-2.0-or-later
//! The names of what a photo server has, in the few letters that `lumo_line::hub::valid` allows.
//!
//! Immich calls everything by a UUID, whatever it is. So a name for Player says first what it means and
//! then has the UUID as it is. All of them begin with a `p`. Jellyfin's names are hexadecimal numbers and
//! those of a music server begin with an `s`, so `is_own` is enough to know whose entry it is.

/// The page with all of `Top`.
pub(super) const ROOT: &str = "pm";

// All as long as the first one.
const ALBUM: &str = "pa-";
const PERSON: &str = "pp-";
const FACE: &str = "pf-";
const PHOTO: &str = "pi-";
const VIDEO: &str = "pv-";
const SMALL: &str = "ps-";
const MONTH: &str = "pt-";

/// A list of the whole server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Top {
    Recent,
    Videos,
    Short,
    /// What was taken on this day in earlier years.
    Day,
    Favorites,
    Albums,
    People,
    Months,
}

impl Top {
    /// In the order of the page.
    pub const ALL: [(Self, &str, &str); 8] = [
        (Self::Recent, "pm-recent", "Recent Photos"),
        (Self::Albums, "pm-albums", "Albums"),
        (Self::Videos, "pm-videos", "Videos"),
        (Self::Short, "pm-short", "Short Videos"),
        (Self::Day, "pm-day", "On This Day"),
        (Self::Favorites, "pm-favorites", "Favorites"),
        (Self::People, "pm-people", "People"),
        (Self::Months, "pm-months", "All Photos by Month"),
    ];
}

/// What a name stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Name<'a> {
    Root,
    Top(Top),
    Album(&'a str),
    Person(&'a str),
    /// The portrait of a person.
    Face(&'a str),
    /// A photo, and at the same time its picture for the whole screen.
    Photo(&'a str),
    Video(&'a str),
    /// The picture of a photo or a video beside a list.
    Small(&'a str),
    /// Such as 2024 and 6.
    Month(u16, u8),
}

/// Lower case, as the server writes it. Anything else would be a second name for the same thing.
fn is_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => matches!(byte, b'0'..=b'9' | b'a'..=b'f'),
        })
}

/// The start of `2024-06` or of a longer date.
pub(super) fn month(date: &str) -> Option<(u16, u8)> {
    let number = |from: usize, to: usize| {
        let digits = date.get(from..to)?;
        let is_number = digits.bytes().all(|byte| byte.is_ascii_digit());
        is_number.then(|| digits.parse::<u16>().ok()).flatten()
    };
    let is_date = date.as_bytes().get(4) == Some(&b'-');
    let (year, month) = (number(0, 4)?, number(5, 7)?);
    (is_date && year > 0 && (1..=12).contains(&month)).then_some((year, month as u8))
}

impl<'a> Name<'a> {
    pub fn read(name: &'a str) -> Option<Self> {
        if name == ROOT {
            return Some(Self::Root);
        }
        if let Some((top, ..)) = Top::ALL.iter().find(|(_, id, _)| *id == name) {
            return Some(Self::Top(*top));
        }
        if let Some(date) = name.strip_prefix(MONTH) {
            let (year, month) = month(date).filter(|_| date.len() == 7)?;
            return Some(Self::Month(year, month));
        }
        let (start, id) = name.split_at_checked(ALBUM.len())?;
        is_uuid(id).then_some(())?;
        Some(match start {
            ALBUM => Self::Album(id),
            PERSON => Self::Person(id),
            FACE => Self::Face(id),
            PHOTO => Self::Photo(id),
            VIDEO => Self::Video(id),
            SMALL => Self::Small(id),
            _ => return None,
        })
    }

    /// `None` if the server has called something other than by a UUID.
    pub fn write(&self) -> Option<String> {
        let (start, id) = match *self {
            Self::Root => return Some(ROOT.into()),
            Self::Top(top) => return Some(Top::ALL.iter().find(|(one, ..)| *one == top)?.1.into()),
            Self::Month(year, month) => return Some(format!("{MONTH}{year:04}-{month:02}")),
            Self::Album(id) => (ALBUM, id),
            Self::Person(id) => (PERSON, id),
            Self::Face(id) => (FACE, id),
            Self::Photo(id) => (PHOTO, id),
            Self::Video(id) => (VIDEO, id),
            Self::Small(id) => (SMALL, id),
        };
        is_uuid(id).then(|| format!("{start}{id}"))
    }
}

/// Whether an entry or a picture with this name belongs to a photo server.
pub(crate) fn is_own(name: &str) -> bool {
    Name::read(name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0c9d1c70-e0f3-4b5d-831b-a5725ef81b12";

    #[test]
    fn a_name_comes_back_as_what_it_was() {
        let mut names = vec![Name::Root, Name::Month(2024, 6), Name::Month(987, 12)];
        names.extend(Top::ALL.map(|(top, ..)| Name::Top(top)));
        names.extend([
            Name::Album(ID),
            Name::Person(ID),
            Name::Face(ID),
            Name::Photo(ID),
            Name::Video(ID),
            Name::Small(ID),
        ]);
        for name in names {
            let text = name.write().unwrap();
            // A page is `list.` with a name behind it, and the number of a group.
            assert!(lumo_line::hub::valid(&format!("list.{text}.89")), "{text}");
            assert!(!crate::subsonic::is_own(&text), "{text}");
            assert_eq!(Name::read(&text), Some(name));
        }
    }

    #[test]
    fn nothing_else_is_a_name_of_a_photo_server() {
        for id in ["", "x", &ID.to_uppercase(), &ID[1..], &ID.replace('-', "0")] {
            assert_eq!(Name::Album(id).write(), None, "{id}");
            assert!(!is_own(&format!("pa-{id}")), "{id}");
        }
        let jellyfin = "0c9d1c70e0f34b5d831ba5725ef81b12";
        for name in [
            "",
            "p",
            "pm-",
            "pm-none",
            "pt-",
            "pt-2024",
            "pt-2024-13",
            "pt-2024-00",
            "pt-0000-01",
            "pt-2024-06-01",
            "pt-2024x06",
            "pt-+024-06",
            ID,
            jellyfin,
            "sm",
            "sa-1",
        ] {
            assert!(!is_own(name), "{name}");
        }
        assert_eq!(month("2024-06-02T10:00:00.000Z"), Some((2024, 6)));
        assert_eq!(month("20240602"), None);
    }
}
