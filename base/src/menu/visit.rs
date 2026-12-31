// SPDX-License-Identifier: GPL-2.0-or-later
//! The menu on the pages of other programs: which of them it needs, what their rows do, and
//! where the focus stays when such a page changes.
//!
//! What the programs have said is in `guests`. All other pages are in `pages`.
use super::pages::{Entry, Place};
use super::{Menu, Typing};
use crate::keyboard::Keyboard;
use crate::language;
use crate::settings::Setting;
use crate::settings::cast::GOOGLE_TERMS;
use crate::tv::Tv;
use crate::view::Value;
use lumo_line::page::{self, Choice, Value as GuestValue};
use std::time::Instant;

/// Whether the program with this switch has to run.
pub(super) fn runs(part: &'static Setting, tv: &Tv) -> bool {
    tv.value(part) != 0
        && tv.obstacle(part).is_none()
        && (*part != crate::settings::general::PLAYER || tv.player_enabled())
}

/// Whether the program with this switch brings pages along. The Cast receiver cannot, so the rows
/// about it are settings of the TV, `settings::cast`.
pub(super) fn has_pages(part: &'static Setting) -> bool {
    *part != GOOGLE_TERMS && *part != crate::settings::general::BLUETOOTH
}

impl Place {
    /// The programs whose page has a row here. That row tells how it goes with its program.
    pub(super) fn programs(self, tv: &Tv) -> Vec<&'static Setting> {
        let program = |entry| match entry {
            Entry::Open(Self::Part(part)) => Some(part),
            _ => None,
        };
        self.entries(tv).into_iter().filter_map(program).collect()
    }

    /// The number of the page in `guests`, once somebody has opened it.
    pub(super) fn guest(self, tv: &Tv) -> Option<usize> {
        match self {
            Self::Part(setting) => tv.guests().find(setting, ""),
            Self::Guest(number) => Some(number),
            _ => None,
        }
    }

    /// The rows that come from its program. `None` if it is switched off or was not asked.
    pub(super) fn guest_rows(self, tv: &Tv) -> Option<Vec<Entry>> {
        let number = self.guest(tv)?;
        if !runs(tv.guests().part(number), tv) {
            return None;
        }
        let page = tv.guests().page(number);
        let Some(page) = page.filter(|page| !page.rows.is_empty()) else {
            return Some(vec![Entry::Silent]);
        };
        let rows = (0..page.rows.len()).map(|row| Entry::Guest(number, row));
        Some(rows.collect())
    }

    /// Whether the page can come on the screen as it will stay there.
    pub(super) fn is_ready(self, tv: &Tv) -> bool {
        match self {
            Self::Part(setting) if !runs(setting, tv) || !has_pages(setting) => true,
            Self::Part(_) | Self::Guest(_) => {
                let number = self.guest(tv);
                number.is_some_and(|number| !tv.guests().is_unknown(number))
            }
            _ => true,
        }
    }
}

impl Entry {
    /// What a program says about the row.
    pub(super) fn guest_row(self, tv: &Tv) -> Option<&page::Row> {
        match self {
            Self::Guest(number, row) => tv.guests().row(number, row),
            _ => None,
        }
    }

    /// The name that its program has for the row.
    pub(super) fn id(self, tv: &Tv) -> Option<&str> {
        self.guest_row(tv).map(|row| row.id.as_str())
    }

    pub(super) fn guest_value(self, tv: &Tv) -> Option<&page::Value> {
        self.guest_row(tv).map(|row| &row.value)
    }

    /// Tell its program what somebody has done with the row.
    pub(super) fn tell(self, choice: Choice, tv: &mut Tv) {
        let id = self.id(tv).map(Into::into);
        if let (Self::Guest(number, _), Some(id)) = (self, id) {
            tv.guests_mut().choose(number, id, choice);
        }
    }
}

/// The row with the focus on a page: what it is, and its name if a program has one for it. The
/// number of such a row can change.
pub(crate) struct Focused(Option<(Entry, Option<String>)>);

impl Menu {
    pub fn on_network(&self) -> bool {
        self.place() == Place::Part(&crate::settings::general::NETWORK)
    }

    /// The numbers of the pages in `guests` that somebody looks at, or waits for.
    pub fn guests(&self, tv: &Tv) -> Vec<usize> {
        if self.typing.is_some() {
            return Vec::new();
        }
        let opening = self.opening.map(|(place, _)| place);
        let mut places = vec![self.place()];
        places.extend(opening);
        places.extend(self.place().programs(tv).into_iter().map(Place::Part));
        let numbers = places.iter().filter_map(|place| place.guest(tv));
        let runs = |number: &usize| runs(tv.guests().part(*number), tv);
        numbers.filter(runs).collect()
    }

    /// The rows with the focus, for `refocus`.
    pub(crate) fn focused(&self, tv: &Tv) -> Vec<Focused> {
        let row = |(place, focus): &(Place, Option<usize>)| {
            let entry = focus.and_then(|focus| place.entries(tv).get(focus).copied());
            Focused(entry.map(|entry| (entry, entry.id(tv).map(Into::into))))
        };
        self.pages.iter().map(row).collect()
    }

    /// Some pages are different now. The focus stays on the same row, or else in its place, see
    /// `top`. A page that its program does not have any more closes.
    pub(crate) fn refocus(&mut self, rows: &[Focused], tv: &Tv) {
        for ((place, focus), row) in self.pages.iter_mut().zip(rows) {
            let Focused(Some((before, id))) = row else {
                continue;
            };
            let entries = place.entries(tv);
            let same = entries.iter().position(|entry| match id {
                Some(id) => entry.id(tv) == Some(id),
                None => entry == before,
            });
            *focus = same.or(*focus);
        }
        let is_gone = |place: Place| {
            place
                .guest(tv)
                .is_some_and(|number| tv.guests().is_gone(number))
        };
        while self.pages.len() > 1 && is_gone(self.place()) {
            self.pages.pop();
        }
    }

    /// A program sends the person to one of its pages. Somebody who has left its pages in
    /// the meantime stays where they are.
    pub(crate) fn go(&mut self, part: &'static Setting, id: &str, tv: &mut Tv, now: Instant) {
        let number = tv.guests_mut().number(part, id, now);
        let guest = |place: Place, tv: &Tv| place.guest(tv);
        let there = guest(self.place(), tv).map(|number| tv.guests().part(number));
        if there != Some(part) {
            return;
        }
        let mut pages = self.pages.iter();
        match pages.rposition(|(place, _)| guest(*place, tv) == Some(number)) {
            Some(depth) => self.pages.truncate(depth + 1),
            None => self.show(Place::Guest(number), tv, now),
        }
    }

    /// OK on a row of another program.
    pub(super) fn choose_guest(&mut self, number: usize, row: usize, tv: &mut Tv, now: Instant) {
        let entry = Entry::Guest(number, row);
        let choice = match entry.guest_value(tv).cloned() {
            // Only Player has photos, and its lists are no part of the menu.
            None | Some(GuestValue::Fact(_) | GuestValue::Photo(_)) => return,
            Some(GuestValue::Leave) => {
                self.pages.pop();
                return;
            }
            Some(GuestValue::Page { id, .. }) => {
                let part = tv.guests().part(number);
                let number = tv.guests_mut().number(part, &id, now);
                return self.show(Place::Guest(number), tv, now);
            }
            Some(GuestValue::Text(question)) => {
                let length = question.shortest..=question.longest;
                let keyboard = Keyboard::new(&question.title, question.secret, length);
                let typing = Typing {
                    entry,
                    row: entry.id(tv).map(Into::into),
                    keyboard: keyboard.with(&question.text),
                };
                return self.keep(typing, now);
            }
            Some(GuestValue::Switch(on)) => Choice::Switch(!on),
            Some(GuestValue::Pick { .. } | GuestValue::Action) => Choice::Action,
        };
        entry.tell(choice, tv);
    }
}

/// The same for a row of another program.
pub(super) fn guest_value(value: &page::Value) -> Value {
    match value {
        page::Value::Fact(text) => Value::Fact(language::tell(text)),
        page::Value::Page { summary, .. } => Value::Page(language::tell(summary)),
        page::Value::Switch(on) => Value::Switch(*on),
        page::Value::Pick { chosen, note } => Value::Pick {
            chosen: *chosen,
            note: language::tell(note),
        },
        page::Value::Text(question) if question.secret => Value::Page(String::new()),
        page::Value::Text(question) => Value::Page(question.text.clone()),
        page::Value::Action | page::Value::Leave | page::Value::Photo(_) => Value::Action,
    }
}
