// SPDX-License-Identifier: GPL-2.0-or-later
//! A photo of a list on the whole screen, and the slide show.
//!
//! It is always the photo of the row with the focus. The arrows move that focus and Back shows the list
//! again, so somebody who has looked at some photos is at the place of the last one. Player hears
//! nothing of that. It only gets asked for pictures, see `posters`, and the ones at both sides are
//! there before somebody wants them.
//!
//! The list stays until the first photo is here, and each photo until the next one is. A slide show goes
//! on only then, too, so a slow server makes it slower and never dark. It ends at the last photo. As
//! long as it runs, somebody looks at it, also if the input behind it has no picture.
use super::super::{Key, Tv, Visit};
use lumo_line::page::Value;
use lumo_line::player::art::Art;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the words stay after a key.
const WORDS: Duration = Duration::from_secs(4);
/// Time enough to look at a photo with several people in it, and to say something about it.
const STAY: Duration = Duration::from_secs(8);
const BROKEN: &str = "The server has no picture of this photo.";

/// What is over a photo for a few seconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    pub title: String,
    pub about: String,
    /// The number of the photo in the list, from one on, and how many there are.
    pub number: [usize; 2],
    pub plays: bool,
    /// The photo is still on its way.
    pub waits: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    /// An empty one if nobody can read it.
    pub art: Arc<Art>,
    pub words: Option<Words>,
}

/// From OK on a photo until Back.
#[derive(Clone, Debug)]
pub(super) struct Show {
    words: Option<Instant>,
    plays: bool,
    /// When the slide show goes on. It counts from the moment at which the photo is here.
    due: Option<Instant>,
    /// The time of this photo is over, but the next one is not here.
    is_over: bool,
    /// Whether somebody goes back through the list.
    goes_back: bool,
    /// The photo before, for as long as this one is on its way.
    last: Option<Arc<Art>>,
}

fn name(row: &lumo_line::page::Row) -> Option<&str> {
    match &row.value {
        Value::Photo(name) => Some(name),
        _ => None,
    }
}

impl Visit {
    fn photo_at(&self, row: usize) -> Option<&str> {
        self.page.rows.get(row).and_then(name)
    }

    /// The row of the photo before or after the one with the focus.
    fn photo_beside(&self, before: bool) -> Option<usize> {
        let focus = self.focus?;
        let is_photo = |row: &usize| self.photo_at(*row).is_some();
        match before {
            true => (0..focus).rev().find(is_photo),
            false => (focus + 1..self.page.rows.len()).find(is_photo),
        }
    }

    /// Whether `name` belongs to a photo for the whole screen.
    pub(super) fn is_photo(&self, art: &str) -> bool {
        self.page.rows.iter().any(|row| name(row) == Some(art))
    }

    /// The photos that somebody sees now or will see soon, the next one first. Empty beside a list.
    pub(super) fn photos_in_sight(&self) -> Vec<String> {
        let Some(show) = self.player.as_ref().and_then(|p| p.photo.as_ref()) else {
            return Vec::new();
        };
        let beside = [show.goes_back, !show.goes_back].map(|before| self.photo_beside(before));
        let rows = [self.focus].into_iter().chain(beside).flatten();
        rows.filter_map(|row| self.photo_at(row).map(Into::into))
            .collect()
    }

    /// `None` until the first one is here.
    pub(in crate::tv::hub) fn photo(&self) -> Option<Photo> {
        let p = self.player.as_ref()?;
        let show = p.photo.as_ref()?;
        let row = self.row()?;
        let here = p.posters.get(name(row)?);
        let photos = || self.page.rows.iter().filter(|row| name(row).is_some());
        let words = (show.words.is_some() || here.is_none()).then(|| Words {
            title: row.title.clone(),
            about: row.help.clone(),
            number: [
                photos().take_while(|other| other.id != row.id).count() + 1,
                photos().count(),
            ],
            plays: show.plays,
            waits: here.is_none(),
        });
        let art = here.or(show.last.as_ref())?.clone();
        Some(Photo { art, words })
    }

    /// Whether somebody waits for the first photo.
    pub(in crate::tv::hub) fn photo_opens(&self) -> bool {
        let has_begun = self.player.as_ref().is_some_and(|p| p.photo.is_some());
        has_begun && self.photo().is_none()
    }

    fn turn_to_photo(&mut self, row: usize) {
        let last = self.photo().map(|photo| photo.art);
        let goes_back = self.focus.is_some_and(|focus| row < focus);
        self.focus = Some(row);
        self.presented = false;
        if let Some(show) = self.player.as_mut().and_then(|p| p.photo.as_mut()) {
            show.last = last;
            show.goes_back = goes_back;
            (show.due, show.is_over) = (None, false);
        }
    }

    fn end_photo(&mut self) {
        if let Some(p) = &mut self.player {
            p.photo = None;
            p.posters.make_room();
        }
        self.presented = false;
    }
}

impl Tv {
    /// OK on the row of a photo.
    pub(super) fn open_photo(&mut self, now: Instant) {
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        if let Some(p) = &mut visit.player {
            p.photo = Some(Show {
                words: Some(now + WORDS),
                plays: false,
                due: None,
                is_over: false,
                goes_back: false,
                last: None,
            });
            visit.presented = false;
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        }
    }

    /// Whether the key was for a photo.
    pub(in crate::tv) fn photo_key(&mut self, key: Key, now: Instant) -> bool {
        let Some(visit) = self.hub.as_mut() else {
            return false;
        };
        let Some(show) = visit.player.as_mut().and_then(|p| p.photo.as_mut()) else {
            return false;
        };
        show.words = Some(now + WORDS);
        let plays = match key {
            Key::Ok | Key::PlayPause => !show.plays,
            Key::Play => true,
            Key::Pause => false,
            _ => show.plays,
        };
        let has_begun = plays && !show.plays;
        if plays != show.plays {
            (show.plays, show.due, show.is_over) = (plays, None, false);
        }
        let row = match key {
            Key::Back | Key::Stop => {
                visit.end_photo();
                None
            }
            Key::Left | Key::Up | Key::Rewind => visit.photo_beside(true),
            Key::Right | Key::Down | Key::Forward => visit.photo_beside(false),
            // After the last photo there is nothing to show, so it begins again.
            _ if has_begun && visit.photo_beside(false).is_none() => {
                (0..visit.page.rows.len()).find(|row| visit.photo_at(*row).is_some())
            }
            _ => None,
        };
        if let Some(row) = row {
            visit.turn_to_photo(row);
        }
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        self.check_photo(now);
        true
    }

    /// When `check_photo` has something to do again. A photo that comes is an event of its own.
    pub(in crate::tv) fn photo_deadline(&self) -> Option<Instant> {
        let show = self.hub.as_ref()?.player.as_ref()?.photo.as_ref()?;
        [show.words, show.due].into_iter().flatten().min()
    }

    pub(in crate::tv) fn check_photo(&mut self, now: Instant) {
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        let next = visit.photo_beside(false);
        let photo = |row: usize| {
            let art = visit.player.as_ref()?.posters.get(visit.photo_at(row)?);
            art.map(|art| art.is_none())
        };
        let here = visit.focus.and_then(photo);
        let is_next_here = next.and_then(photo).is_some();
        let Some(show) = visit.player.as_mut().and_then(|p| p.photo.as_mut()) else {
            return;
        };
        show.words.take_if(|until| *until <= now);
        if here == Some(true) && show.last.is_none() {
            // The list says more than an empty screen.
            visit.end_photo();
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
            self.say(BROKEN, now);
            return;
        }
        if !show.plays || here.is_none() {
            return;
        }
        if show.due.is_none() && !show.is_over {
            show.due = Some(now + STAY);
        }
        if show.due.take_if(|due| *due <= now).is_some() {
            show.is_over = true;
        }
        if !show.is_over {
            return;
        }
        match next {
            None => {
                (show.plays, show.is_over) = (false, false);
                show.words = Some(now + WORDS);
            }
            Some(_) if !is_next_here => return,
            Some(row) => {
                visit.turn_to_photo(row);
                if let Some(show) = visit.player.as_mut().and_then(|p| p.photo.as_mut()) {
                    show.due = Some(now + STAY);
                }
            }
        }
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        self.timers.used(now);
    }
}
