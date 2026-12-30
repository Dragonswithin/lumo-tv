// SPDX-License-Identifier: GPL-2.0-or-later
//! The posters, covers and photos of one visit to Lumo Player.
//!
//! A row and a song only name their picture. `player_look` says which one the base wants next: first
//! the one that somebody looks at, then those of the rows that a key or two would reach. There is one
//! question at a time, and the next one follows the answer, so nothing here needs a clock of its
//! own. `player_link` carries the question to Player and brings the answer to `player_art`.
//!
//! A poster takes a megabyte and a photo for the whole screen six. The few that are kept are those
//! around the focus and the last ones before them. All go with the visit. During a film nobody asks,
//! because the film needs the processors and the network. `photo` says which photos it wants.
use super::super::{Tv, Visit};
use lumo_line::player::art::{Art, MOST, WHOLE};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// More than `Visit::pictures_in_sight` can name.
const KEPT: usize = crate::view::GALLERY_SIZE + 2;
/// In bytes. It has room for a photo of the whole screen and the ones at both sides.
const ROOM: usize = 20 << 20;
/// Rows after and before the one with the focus, in the order in which somebody may want them.
const AROUND: [isize; 6] = [0, 1, 2, 3, -1, -2];
/// Player gives up on the server sooner than this.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default)]
pub(super) struct Posters {
    asked: Option<(String, Instant)>,
    /// From the first to the last one that came. An empty one means that there is none.
    kept: Vec<Arc<Art>>,
}

impl Posters {
    pub fn get(&self, name: &str) -> Option<&Arc<Art>> {
        self.kept.iter().find(|art| art.name == name)
    }

    /// The first of these that is not here yet, if there is no open question.
    fn next(&mut self, wanted: &[String], now: Instant) -> Option<String> {
        match self.asked.take() {
            Some((name, until)) if now < until => {
                self.asked = Some((name, until));
                return None;
            }
            // Without an answer there is no picture either. Otherwise it would ask for ever.
            Some((name, _)) => self.keep(Art::none(&name), wanted),
            None => {}
        }
        let name = wanted.iter().find(|name| self.get(name).is_none())?.clone();
        self.asked = Some((name.clone(), now + PATIENCE));
        Some(name)
    }

    /// Only what somebody has asked for.
    fn take(&mut self, art: Art, wanted: &[String]) {
        if self.asked.take_if(|(name, _)| *name == art.name).is_some() {
            self.keep(art, wanted);
        }
    }

    fn keep(&mut self, art: Art, wanted: &[String]) {
        self.kept.push(Arc::new(art));
        let bytes = |kept: &[Arc<Art>]| kept.iter().map(|art| art.colors.len()).sum::<usize>();
        while self.kept.len() > KEPT || bytes(&self.kept) > ROOM {
            let old = self.kept.iter().position(|art| !wanted.contains(&art.name));
            self.kept.remove(old.unwrap_or(0));
        }
    }

    /// Nobody looks at photos any more.
    pub fn make_room(&mut self) {
        self.kept.retain(|art| art.fits(MOST));
    }
}

impl Visit {
    /// The names of the pictures that somebody sees now or will see soon.
    fn pictures_in_sight(&self) -> Vec<String> {
        let mut names = self.photos_in_sight();
        if !names.is_empty() {
            return names;
        }
        let mut add = |name: &str| {
            if !name.is_empty() && names.iter().all(|other| other != name) {
                names.push(name.into());
            }
        };
        let film = self.player.as_ref().and_then(|p| p.movie.film());
        if let Some(film) = film {
            add(&film.art);
        } else if let Some(focus) = self.focus {
            if let Some(range) = self.layout().and_then(|layout| layout.gallery(focus)) {
                if let Some(current) = self.row() {
                    add(&current.art);
                }
                for row in &self.page.rows[range] {
                    add(&row.art);
                }
                return names;
            }
            for by in AROUND {
                let row = focus
                    .checked_add_signed(by)
                    .and_then(|at| self.page.rows.get(at));
                add(row.map_or("", |row| &row.art));
            }
        }
        names
    }

    pub(in crate::tv::hub) fn covers(&self) -> Vec<Arc<Art>> {
        let Some(range) = self.layout().and_then(|layout| layout.gallery(self.focus?)) else {
            return Vec::new();
        };
        let Some(p) = &self.player else {
            return Vec::new();
        };
        if p.photo.is_some() || p.movie.film().is_some() {
            return Vec::new();
        }
        self.page.rows[range]
            .iter()
            .filter_map(|row| p.posters.get(&row.art).cloned())
            .collect()
    }

    /// The picture for the row with the focus.
    pub(in crate::tv::hub) fn poster(&self) -> Option<Arc<Art>> {
        let row = self.row().filter(|row| !row.art.is_empty())?;
        self.player.as_ref()?.posters.get(&row.art).cloned()
    }
}

impl Tv {
    /// The name of the picture to ask Player for, once.
    pub fn player_look(&mut self, now: Instant) -> Option<String> {
        let visit = self.hub.as_mut().filter(|visit| !visit.busy())?;
        let wanted = visit.pictures_in_sight();
        visit.player.as_mut()?.posters.next(&wanted, now)
    }

    pub fn player_art(&mut self, ticket: u64, art: Art) {
        if self.player_visit() != Some(ticket) {
            return;
        }
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        let wanted = visit.pictures_in_sight();
        let room = if visit.is_photo(&art.name) {
            WHOLE
        } else {
            MOST
        };
        let art = if art.fits(room) {
            art
        } else {
            Art::none(&art.name)
        };
        if let Some(player) = &mut visit.player {
            player.posters.take(art, &wanted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn art(name: &str) -> Art {
        Art {
            size: [1, 1],
            colors: vec![1, 2, 3],
            ..Art::none(name)
        }
    }

    fn names(all: &str) -> Vec<String> {
        all.chars().map(String::from).collect()
    }

    #[test]
    fn one_question_at_a_time_and_none_twice() {
        let mut posters = Posters::default();
        let now = Instant::now();
        let wanted = names("ab");
        assert_eq!(posters.next(&wanted, now).as_deref(), Some("a"));
        assert_eq!(posters.next(&wanted, now), None);
        // Nobody has asked for this one.
        posters.take(art("b"), &wanted);
        assert!(posters.get("b").is_none() && posters.next(&wanted, now).is_none());
        posters.take(art("a"), &wanted);
        assert!(!posters.get("a").unwrap().is_none());
        assert_eq!(posters.next(&wanted, now).as_deref(), Some("b"));
        // Player says nothing for too long. A late answer changes nothing any more.
        let late = now + PATIENCE;
        assert_eq!(posters.next(&wanted, late), None);
        posters.take(art("b"), &wanted);
        assert!(posters.get("b").unwrap().is_none());
    }

    #[test]
    fn what_is_in_sight_stays() {
        let mut posters = Posters::default();
        let now = Instant::now();
        for name in names("abcdefghijklmnopqr") {
            // The first one stays in sight.
            let wanted = ["a".into(), name.clone()];
            if let Some(name) = posters.next(&wanted, now) {
                posters.take(art(&name), &wanted);
            }
        }
        let kept: String = posters.kept.iter().map(|art| &*art.name).collect();
        assert_eq!(kept, "afghijklmnopqr");
    }
}
