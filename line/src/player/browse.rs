// SPDX-License-Identifier: GPL-2.0-or-later
//! Names shared by the pages, the TV remote and the renderer. The source
//! has its own page even when it is the only one signed in. Old readers
//! can display these as ordinary lists, including all links and actions.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Jellyfin,
    Immich,
    Music,
    Usb,
}

impl Source {
    pub const ALL: [Self; 4] = [Self::Jellyfin, Self::Immich, Self::Music, Self::Usb];

    /// Stable focus on the first page, independent of the server address.
    pub fn page(self) -> &'static str {
        match self {
            Self::Jellyfin => "source-jellyfin",
            Self::Immich => "source-immich",
            Self::Music => "source-music",
            Self::Usb => "source-usb",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Jellyfin => "Jellyfin",
            Self::Immich => "Immich",
            Self::Music => "Navidrome",
            Self::Usb => "USB Drive",
        }
    }

    pub fn read(page: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.page() == page)
    }
}

/// A short summary of what the viewer can browse. No inference from a
/// server's name, a translated title or the contents of a private ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Sources,
    Library,
    Movies,
    Shows,
    Seasons,
    Episodes,
    Albums,
    Artists,
    Books,
    Photos,
    Videos,
    People,
    Music,
    Collections,
    Tracks,
    Chapters,
}

impl Section {
    const NAMES: [(Self, &'static str); 16] = [
        (Self::Sources, "Sources"),
        (Self::Library, "Library"),
        (Self::Movies, "Movies"),
        (Self::Shows, "Shows"),
        (Self::Seasons, "Seasons"),
        (Self::Episodes, "Episodes"),
        (Self::Albums, "Albums"),
        (Self::Artists, "Artists"),
        (Self::Books, "Audiobooks"),
        (Self::Photos, "Photos"),
        (Self::Videos, "Videos"),
        (Self::People, "People"),
        (Self::Music, "Music"),
        (Self::Collections, "Collections"),
        (Self::Tracks, "Tracks"),
        (Self::Chapters, "Chapters"),
    ];

    pub fn label(self) -> &'static str {
        Self::NAMES[self as usize].1
    }

    pub fn read(summary: &str) -> Option<Self> {
        Self::NAMES
            .iter()
            .find(|(_, name)| *name == summary)
            .map(|(s, _)| *s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_and_summaries_round_trip() {
        for source in Source::ALL {
            assert!(crate::hub::valid(source.page()));
            assert_eq!(Source::read(source.page()), Some(source));
        }
        for (section, label) in Section::NAMES {
            assert_eq!(section.label(), label);
            assert_eq!(Section::read(label), Some(section));
        }
        assert_eq!(Section::read(""), None);
        assert_eq!(Source::read("list.source-jellyfin"), None);
    }
}
