// SPDX-License-Identifier: GPL-2.0-or-later
//! The film that somebody has left by changing to another input, so that Player opens on its page.
//!
//! A visit can end in many ways, and only a film that ends inside of one says so. So `movie` notes the film
//! with every report while it plays and forgets it at its end. What is still here when the next visit
//! begins was cut off. That visit goes on to the page of the film, where Resume comes first. The place in the
//! film is the server's, as always. This is only in memory. Switching the TV off forgets it.
use lumo_line::player::Film;
use std::time::{Duration, Instant};

/// A game, or a dinner with guests. After that, Continue Watching on the first page is as good.
const STAYS: Duration = Duration::from_secs(4 * 3600);

#[derive(Debug, Clone)]
pub(in crate::tv) struct Unfinished {
    page: String,
    seen: Instant,
}

impl Unfinished {
    /// `page` is the one that has started it. Music goes on by its list, which a new visit cannot name.
    pub fn of(film: &Film, page: Option<&str>, now: Instant) -> Option<Self> {
        let (kind, id) = page.filter(|_| film.has_pictures())?.split_once('.')?;
        matches!(kind, "title" | "chapters").then(|| Self {
            page: format!("title.{id}"),
            seen: now,
        })
    }

    pub fn page(self, now: Instant) -> Option<String> {
        (now.saturating_duration_since(self.seen) < STAYS).then_some(self.page)
    }
}
