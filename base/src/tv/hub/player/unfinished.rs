// SPDX-License-Identifier: GPL-2.0-or-later
//! The film that somebody has left by changing to another input. Always
//! show the sources first and offer the title only inside its source.
//!
//! A visit can end in many ways, and only a film that ends inside of one says so. So `movie` notes the film
//! with every report while it plays and forgets it at its end. What is still here when the next visit
//! begins was cut off. On returning to its source, Resume comes first. The place in the
//! film is the server's, as always. This is only in memory. Switching the TV off forgets it.
use lumo_line::player::{Film, State, browse::Source};
use std::time::{Duration, Instant};

/// A game, or a dinner with guests. After that, Continue Watching on the first page is as good.
const STAYS: Duration = Duration::from_secs(4 * 3600);

#[derive(Debug, Clone)]
pub(in crate::tv) struct Unfinished {
    pub(super) source: Option<Source>,
    page: String,
    seen: Instant,
}

impl Unfinished {
    /// Keep the page once per visit. A title that never got past
    /// opening should not displace the home page on the next visit.
    pub fn observe(
        saved: &mut Option<Self>,
        film: &Film,
        page: Option<&str>,
        source: Option<Source>,
        now: Instant,
    ) {
        // A USB ID belongs only to this scan. A new visit can have
        // another stick in the same socket.
        if !film.has_pictures() || source == Some(Source::Usb) {
            *saved = None;
        } else if let Some(previous) = saved {
            previous.seen = now;
        } else if matches!(film.state, State::Plays | State::Paused) {
            *saved = Self::of(film, page, now).map(|film| Self { source, ..film });
        }
    }

    /// `page` is the one that has started it. Music goes on by its list, which a new visit cannot name.
    pub fn of(film: &Film, page: Option<&str>, now: Instant) -> Option<Self> {
        let (kind, id) = page.filter(|_| film.has_pictures())?.split_once('.')?;
        // A phone launch page belongs to one Player visit only.
        (matches!(kind, "title" | "chapters") && !id.starts_with("phone-")).then(|| Self {
            source: None,
            page: format!("title.{id}"),
            seen: now,
        })
    }

    pub fn page(self, now: Instant) -> Option<String> {
        (now.saturating_duration_since(self.seen) < STAYS).then_some(self.page)
    }
}
