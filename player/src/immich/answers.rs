// SPDX-License-Identifier: GPL-2.0-or-later
//! The parts of the answers of Immich that Player uses.
//!
//! serde leaves out what has no field here, and that is most of it. What a server can leave out or say
//! with `null` has a default, so one strange photo does not cost the whole list.
use serde::{Deserialize, Deserializer};

fn text<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    Ok(Option::deserialize(from)?.unwrap_or_default())
}

#[derive(Deserialize)]
pub(super) struct Version {
    pub major: u32,
    pub minor: u32,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Features {
    pub password_login: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Entry {
    pub access_token: String,
    #[serde(default, deserialize_with = "text")]
    pub name: String,
    #[serde(default, deserialize_with = "text")]
    pub user_email: String,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Album {
    pub id: String,
    #[serde(deserialize_with = "text")]
    pub album_name: String,
    pub album_thumbnail_asset_id: Option<String>,
    /// The days of its first and its last photo.
    #[serde(deserialize_with = "text")]
    pub start_date: String,
    #[serde(deserialize_with = "text")]
    pub end_date: String,
    /// `asc` or `desc`, as somebody has chosen for this album.
    #[serde(deserialize_with = "text")]
    pub order: String,
}

#[derive(Deserialize)]
pub(super) struct People {
    pub people: Vec<Person>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Person {
    pub id: String,
    /// Empty for a face that nobody has named.
    #[serde(deserialize_with = "text")]
    pub name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Bucket {
    /// The first day of the month.
    pub time_bucket: String,
}

#[derive(Deserialize)]
pub(super) struct Found {
    pub assets: Assets,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Assets {
    pub items: Vec<Asset>,
    /// Only if there is more.
    #[serde(default)]
    pub next_cursor: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Asset {
    pub id: String,
    /// `IMAGE`, `VIDEO` or something else.
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(deserialize_with = "text")]
    pub original_file_name: String,
    /// The time on the clock where the photo was taken, although it ends with a `Z`.
    #[serde(deserialize_with = "text")]
    pub local_date_time: String,
    /// Of a video, in milliseconds.
    pub duration: Option<u32>,
    pub exif_info: Option<Exif>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Exif {
    pub description: Option<String>,
    pub city: Option<String>,
    pub country: Option<String>,
}
