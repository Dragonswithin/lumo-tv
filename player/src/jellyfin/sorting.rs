// SPDX-License-Identifier: GPL-2.0-or-later
//! A library of films or shows in the order that somebody has chosen, see `library::sort`. The
//! server sorts, with the names of its `ItemSortBy`. By name from A, the list comes from `list` in
//! `catalog` as before.
use super::*;
use crate::library::books::merge;
use crate::library::sort::{By, Sort};

impl Active {
    /// The films or shows of a library in this order. Entries without the value stay together,
    /// by name.
    pub(super) fn sorted(
        &self,
        name: &str,
        shows: bool,
        sort: Sort,
        until: Instant,
    ) -> Result<Vec<Item>> {
        let name = id(name)?;
        let place = sorted_place(name, shows, sort);
        self.entries(&place, MOST_ITEMS, until).map(merge)
    }
}

/// The names of the server, from its `ItemSortBy`.
fn sorted_place(name: &str, shows: bool, sort: Sort) -> String {
    let by = match sort.by {
        By::Name => "SortName",
        By::Added => "DateCreated",
        By::Released => "PremiereDate",
        By::Latest => "DateLastContentAdded",
        By::Rating => "CommunityRating",
        // A show has no date of its own, only those of its episodes.
        By::Played if shows => "SeriesDatePlayed",
        By::Played => "DatePlayed",
    };
    let order = if sort.descending {
        "Descending"
    } else {
        "Ascending"
    };
    let second = if sort.by == By::Name { "" } else { ",SortName" };
    let ascending = if sort.by == By::Name {
        ""
    } else {
        ",Ascending"
    };
    format!(
        "/Items?ParentId={name}&ExcludeItemTypes=Photo&SortBy={by}{second}&SortOrder={order}{ascending}&"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_sorts_a_library() {
        let sort = |by, descending| Sort { by, descending };
        let name = sorted_place("a", false, sort(By::Name, true));
        assert!(
            name.ends_with("&SortBy=SortName&SortOrder=Descending&"),
            "{name}"
        );
        let played = sorted_place("a", true, sort(By::Played, true));
        assert!(
            played.contains("SortBy=SeriesDatePlayed,SortName&SortOrder=Descending,Ascending&")
        );
        assert!(sorted_place("a", false, sort(By::Played, false)).contains("=DatePlayed,"));
        let latest = sorted_place("a", true, sort(By::Latest, true));
        assert!(latest.contains("SortBy=DateLastContentAdded,"));
    }
}
