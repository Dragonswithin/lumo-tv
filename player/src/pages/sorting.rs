// SPDX-License-Identifier: GPL-2.0-or-later
//! The order of a library of films or shows: the button above its posters, the page with the
//! choices, and what a choice does. The choice is kept for each library. Without the file it lasts
//! for this visit. `library::sort` has the orders, and `shelves` asks the server again after a
//! change.
use super::*;
use crate::library::sort::{By, Sort};

/// The row of the button. The base draws it above the posters.
pub(super) const BUTTON: &str = "sort";
const PREFIX: &str = "sort.";
/// More libraries than this would not fit into the file.
const MOST: usize = 32;

pub(super) fn button(library: &str, sort: Sort) -> Row {
    let name = format!(
        "Sort: {}, {}",
        sort.by.label(),
        sort.by.direction(sort.descending)
    );
    link(BUTTON, &name, &format!("{PREFIX}{library}"), "")
        .with_help("Choose the order of this list.")
}

pub(super) fn is_page(name: &str) -> bool {
    name.starts_with(PREFIX)
}

fn pick(id: &str, title: &str, chosen: bool) -> Row {
    let note = String::new();
    Row::new(id, title, Value::Pick { chosen, note })
}

impl Visit {
    pub(super) fn sort_of(&self, library: &str) -> Sort {
        self.sorts.get(library).copied().unwrap_or_default()
    }

    /// The library of this page, and whether it has shows.
    fn sortable<'a>(&self, name: &'a str) -> Result<(&'a str, bool)> {
        let library = name.strip_prefix(PREFIX).ok_or(STALE)?;
        let shows = self.shows(&format!("list.{library}")).ok_or(STALE)?;
        Ok((library, shows))
    }

    pub(super) fn sort_page(&self, name: &str) -> Result<Page> {
        let (library, shows) = self.sortable(name)?;
        let sort = self.sort_of(library);
        let mut page = Page {
            title: "Sort".into(),
            ..Page::default()
        };
        let fields = By::ALL.into_iter().filter(|by| shows || *by != By::Latest);
        page.rows.extend(fields.map(|by| {
            let id = format!("by.{}", by.id());
            pick(&id, by.label(), by == sort.by)
        }));
        for (id, descending) in [("order.up", false), ("order.down", true)] {
            let title = sort.by.direction(descending);
            page.rows
                .push(pick(id, title, descending == sort.descending));
        }
        Ok(page)
    }

    /// Returns the list, which comes in the new order.
    pub(super) fn choose_sort(&mut self, name: &str, row: &str) -> Result<String> {
        let (library, shows) = self.sortable(name)?;
        let before = self.sort_of(library);
        let sort = match row {
            "order.up" | "order.down" => Sort {
                descending: row == "order.down",
                ..before
            },
            _ => By::ALL
                .into_iter()
                .filter(|by| shows || *by != By::Latest)
                .find(|by| row.strip_prefix("by.") == Some(by.id()))
                // The same field again keeps its direction.
                .map(|by| if by == before.by { before } else { by.first() })
                .ok_or(STALE)?,
        };
        if sort != before {
            if sort == Sort::default() {
                self.sorts.remove(library);
            } else {
                if self.sorts.len() >= MOST && !self.sorts.contains_key(library) {
                    self.sorts.pop_first();
                }
                self.sorts.insert(library.into(), sort);
            }
            if let Some(file) = &self.access_file {
                // Without room on the TV the choice still holds for this visit.
                let _ = file.save_sorts(self.sorts.clone());
            }
            self.shelf = None;
        }
        Ok(format!("list.{library}"))
    }
}
