// SPDX-License-Identifier: GPL-2.0-or-later
//! The orders in which a library of films or shows can be. The server does the sorting, see
//! `Library::sorted`. `pages/sorting.rs` has the page where a person chooses, and
//! `logins::Preferences` keeps the choice of each library. The names on the screen are English here
//! and translated by the base.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum By {
    #[default]
    Name,
    Added,
    /// When a film came out, or a show was first on air.
    Released,
    /// When the newest episode came to the server. Only shows have it.
    Latest,
    Rating,
    Played,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sort {
    pub by: By,
    pub descending: bool,
}

impl By {
    pub const ALL: [Self; 6] = [
        Self::Name,
        Self::Added,
        Self::Released,
        Self::Latest,
        Self::Rating,
        Self::Played,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Added => "added",
            Self::Released => "released",
            Self::Latest => "latest",
            Self::Rating => "rating",
            Self::Played => "played",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Added => "Date Added",
            Self::Released => "Release Date",
            Self::Latest => "Latest Episode",
            Self::Rating => "Community Rating",
            Self::Played => "Last Played",
        }
    }

    /// What somebody who picks this most likely wants: names from A, the newest and the best first.
    pub fn first(self) -> Sort {
        Sort {
            by: self,
            descending: self != Self::Name,
        }
    }

    /// The words for one of the two directions.
    pub fn direction(self, descending: bool) -> &'static str {
        match (self, descending) {
            (Self::Name, false) => "A to Z",
            (Self::Name, true) => "Z to A",
            (Self::Rating, false) => "Lowest First",
            (Self::Rating, true) => "Highest First",
            (_, false) => "Oldest First",
            (_, true) => "Newest First",
        }
    }
}
