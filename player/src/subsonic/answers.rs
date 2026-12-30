// SPDX-License-Identifier: GPL-2.0-or-later
//! The parts of an answer that Player uses.
//!
//! Every answer has the same frame, whatever the question was, so there is one type for all. serde
//! leaves out what has no field here. That is most of it: Navidrome says fifty things about a song.
use serde::Deserialize;
use std::time::Duration;

#[derive(Deserialize)]
pub(super) struct Answer {
    #[serde(rename = "subsonic-response")]
    pub reply: Reply,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Reply {
    /// `ok` or `failed`.
    pub status: String,
    /// The program, such as `navidrome`.
    #[serde(rename = "type")]
    pub server: String,
    pub error: Option<Refused>,
    #[serde(rename = "openSubsonicExtensions")]
    pub extensions: Vec<Named>,
    pub artists: Artists,
    pub artist: Option<Artist>,
    #[serde(rename = "albumList2")]
    pub album_list: Found,
    pub album: Option<Album>,
    pub playlists: Playlists,
    pub playlist: Option<Playlist>,
    #[serde(rename = "searchResult3")]
    pub search: Found,
    #[serde(rename = "starred2")]
    pub starred: Found,
    #[serde(rename = "randomSongs")]
    pub random: Found,
    pub song: Option<Song>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Refused {
    pub code: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Named {
    pub id: String,
    pub name: String,
}

/// The artists come by their first letters.
#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Artists {
    pub index: Vec<Letter>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Letter {
    pub name: String,
    pub artist: Vec<Artist>,
}

/// One list of each kind.
#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Found {
    pub artist: Vec<Artist>,
    pub album: Vec<Album>,
    pub song: Vec<Song>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Playlists {
    pub playlist: Vec<Playlist>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Artist {
    pub id: String,
    pub name: String,
    pub cover_art: Option<String>,
    pub album: Vec<Album>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Album {
    pub sort_name: Option<String>,
    pub id: String,
    pub name: String,
    pub artist: Option<String>,
    pub artist_id: Option<String>,
    /// With all of the artists, from a newer server.
    pub display_artist: Option<String>,
    pub cover_art: Option<String>,
    pub year: Option<i64>,
    pub song: Vec<Song>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Playlist {
    pub id: String,
    pub name: String,
    pub cover_art: Option<String>,
    pub entry: Vec<Song>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Song {
    pub suffix: Option<String>,
    pub channel_count: Option<u32>,
    pub sampling_rate: Option<u32>,
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
    pub artist_id: Option<String>,
    pub display_artist: Option<String>,
    pub artists: Vec<Named>,
    pub album: Option<String>,
    pub cover_art: Option<String>,
    pub year: Option<i64>,
    /// In seconds.
    pub duration: Option<f64>,
    /// A playlist can also have an episode of a podcast or a film.
    pub is_video: bool,
}

impl Song {
    pub fn length(&self) -> Duration {
        let seconds = self.duration.unwrap_or_default();
        Duration::try_from_secs_f64(seconds).unwrap_or_default()
    }

    /// Whether this artist plays in it.
    pub fn is_by(&self, artist: &str) -> bool {
        self.artist_id.as_deref() == Some(artist) || self.artists.iter().any(|a| a.id == artist)
    }
}
