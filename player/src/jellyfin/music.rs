// SPDX-License-Identifier: GPL-2.0-or-later
//! Where Jellyfin has the lists of `library::music`, and in which order.
use super::*;
use crate::library::music::Part;

/// A list of a library with music, of an artist or of an album.
pub(super) fn place(kind: Kind, name: &str, part: Option<Part>) -> Result<String> {
    /// As the songs are on a record. Without tags the names of the files decide.
    const RECORD: &str = "ParentIndexNumber,IndexNumber,SortName";
    let all = |of: &str, kind: &str, order: &str| {
        format!(
            "/Items?{of}={name}&Recursive=true&IncludeItemTypes={kind}&SortBy={order}&SortOrder=Ascending&"
        )
    };
    Ok(match (kind, part) {
        // Those of the songs would be many more, one for each guest.
        (Kind::Folder, Some(Part::Artists)) => format!("/Artists/AlbumArtists?ParentId={name}&"),
        (Kind::Folder, Some(Part::Albums)) => all("ParentId", "MusicAlbum", "SortName"),
        // The name for sorting begins with the number on the record. That is an order for one record.
        (Kind::Folder, Some(Part::Songs)) => all("ParentId", "Audio", "Name"),
        (Kind::Artist, None) => all("AlbumArtistIds", "MusicAlbum", "ProductionYear,SortName"),
        (Kind::Artist, Some(Part::Songs)) => all("ArtistIds", "Audio", &format!("Album,{RECORD}")),
        // An album of several records can have a folder for each of them.
        (Kind::Album, None) => all("ParentId", "Audio", RECORD),
        _ => return Err(GONE),
    })
}

/// The songs of a library, in another order each time.
pub(super) fn by_chance(name: &str) -> String {
    format!("/Items?ParentId={name}&Recursive=true&IncludeItemTypes=Audio&SortBy=Random&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_music_has_these_lists() {
        for (kind, part) in [
            (Kind::Folder, None),
            (Kind::Show, Some(Part::Songs)),
            (Kind::Artist, Some(Part::Albums)),
            (Kind::Album, Some(Part::Songs)),
            (Kind::Song, None),
        ] {
            assert_eq!(place(kind, "a", part), Err(GONE), "{kind:?}");
        }
        let album = place(Kind::Album, "a", None).unwrap();
        assert!(album.contains("ParentId=a&Recursive=true"));
        assert!(album.contains("SortBy=ParentIndexNumber,IndexNumber,"));
    }
}
