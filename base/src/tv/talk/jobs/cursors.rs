// SPDX-License-Identifier: GPL-2.0-or-later
//! A phone can keep browsing after the reply itself has expired. Release
//! Player's list and drive reader at the end of that phone's visit, even
//! if there is no request in flight and no cached reply left.
use super::{LIFE, Tv, VISITS, Value};
use std::time::Instant;

#[derive(Clone, Default)]
pub(super) struct Cursors(Vec<Cursor>);

#[derive(Clone)]
struct Cursor {
    owner: u64,
    ticket: u64,
    visit: String,
    until: Instant,
    notice: Option<Notice>,
}

#[derive(Clone, Copy, PartialEq)]
enum Notice {
    Touch,
    End,
}

impl Cursors {
    pub(super) fn next(&self) -> Option<Instant> {
        self.live().map(|c| c.until).min()
    }

    fn live(&self) -> impl Iterator<Item = &Cursor> {
        self.0.iter().filter(|c| c.notice != Some(Notice::End))
    }

    pub(super) fn has_room(&self, visit: &str) -> bool {
        self.live().count() < VISITS || self.live().any(|c| c.visit == visit)
    }

    pub(super) fn touch(&mut self, visit: &str, now: Instant) -> bool {
        let Some(c) = self
            .0
            .iter_mut()
            .find(|c| c.visit == visit && c.notice != Some(Notice::End))
        else {
            return false;
        };
        c.until = now + LIFE;
        c.notice = Some(Notice::Touch);
        true
    }

    pub(super) fn browse(&mut self, owner: u64, ticket: u64, visit: &str, now: Instant) {
        if !self.touch(visit, now) {
            self.0.push(Cursor {
                owner,
                ticket,
                visit: visit.into(),
                until: now + LIFE,
                notice: None,
            });
        }
    }

    pub(super) fn end(&mut self, visit: &str) {
        for c in &mut self.0 {
            if c.visit == visit {
                c.notice = Some(Notice::End);
            }
        }
    }

    pub(super) fn expire(&mut self, current: Option<(u64, Instant)>) {
        for c in &mut self.0 {
            if current.is_none_or(|(ticket, now)| ticket != c.ticket || c.until <= now) {
                c.notice = Some(Notice::End);
            }
        }
    }
}

impl Tv {
    /// Drain once per TV event on the existing owner connection, never
    /// on a guest or a movie socket. A replacement owner starts empty.
    pub fn library_updates(&mut self, owner: u64) -> Vec<String> {
        let mut lines = Vec::new();
        self.library_jobs.cursors.0.retain_mut(|cursor| {
            if cursor.owner != owner {
                return false;
            }
            let Some(notice) = cursor.notice.take() else {
                return true;
            };
            let order = match notice {
                Notice::Touch => "library-touch",
                Notice::End => "library-end",
            };
            lines.push(
                Value::Object(vec![
                    ("order", order.into()),
                    ("visit", cursor.visit.as_str().into()),
                ])
                .to_string(),
            );
            notice != Notice::End
        });
        lines
    }
}
