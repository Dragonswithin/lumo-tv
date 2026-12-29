// SPDX-License-Identifier: GPL-2.0-or-later
//! The posters and covers of Jellyfin.
//!
//! `name` is the entry whose picture belongs to an entry. Most have one of their own. A song without
//! one shows the cover of its album, and an episode the poster of its show. `Posters` is a client of its
//! own beside the library, so a slow picture holds up neither a page nor a film. The server makes the
//! size and the format, and keeps the result for the next time.
use super::*;
use crate::png;
use lumo_line::player::art::{Art, MOST};

/// A poster that takes longer comes too late for the row that somebody looks at.
const SOON: Duration = Duration::from_secs(5);

/// The entry with the picture for this one.
pub(super) fn name(data: &Value) -> Option<String> {
    let of = |picture: &Value, id: &Value| {
        picture.as_str()?;
        identifier(id).ok().map(str::to_ascii_lowercase)
    };
    of(&data["ImageTags"]["Primary"], &data["Id"])
        .or_else(|| of(&data["AlbumPrimaryImageTag"], &data["AlbumId"]))
        .or_else(|| of(&data["SeriesPrimaryImageTag"], &data["SeriesId"]))
}

pub(super) struct Posters(Client);

impl Active {
    /// Nothing before the server has shown that it is still the same one.
    pub(super) fn posters(&self) -> Option<Posters> {
        self.check.is_none().then(|| Posters(self.client.clone()))
    }
}

impl Pictures for Posters {
    fn picture(&self, name: &str) -> Option<Art> {
        let [width, height] = MOST;
        let path = format!(
            "/Items/{}/Images/Primary?maxWidth={width}&maxHeight={height}&format=Png",
            id(name).ok()?
        );
        let file = self.0.data(&path, Instant::now() + SOON).ok()?;
        let png::Image { size, colors } = png::read(&file, MOST)?;
        Some(Art {
            name: name.into(),
            size,
            colors,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_has_the_cover_of_its_album_and_an_episode_the_poster_of_its_show() {
        let [own, album, show] = ["a", "b", "c"].map(|digit| digit.repeat(32));
        let mut data = json!({"Id":own.to_uppercase(),"ImageTags":{"Primary":"1"},
            "AlbumId":album,"AlbumPrimaryImageTag":"2","SeriesId":show,"SeriesPrimaryImageTag":"3"});
        assert_eq!(name(&data), Some(own));
        data["ImageTags"] = json!({"Logo":"1"});
        assert_eq!(name(&data), Some(album));
        data["AlbumPrimaryImageTag"] = Value::Null;
        assert_eq!(name(&data), Some(show));
        data["SeriesId"] = "../x".into();
        assert_eq!(name(&data), None);
    }
}
