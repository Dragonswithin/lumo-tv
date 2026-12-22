// SPDX-License-Identifier: GPL-2.0-or-later
//! The page where the owner turns extras on or off and removes them.
//!
//! Like the rest of Home it only decides what to show. The adapter reports the
//! installed extras with `Message::Extras`, and a choice leaves Home as
//! `Reply::Change`, which names a row of that report. The page never claims a
//! result. It waits for the next report, no longer than for an input, and then
//! shows what that says. Back and Exit work while it waits.
//!
//! `Screen::extras` is empty while nothing is installed. Home then has no tile
//! for this page and looks as if the page did not exist.
//!
//! render/extras.rs draws the page. The names and sentences come from the
//! `extra.json` of each extra, so `Text` accepts only what the screen can show.
use crate::{Choice, Home, Key, Notice, Page, Reply};
use serde::{Deserialize, Serialize};
use std::{ops::Deref, time::Instant};

/// What fits into one line of Home's private stream (src/main.rs).
pub const MOST: usize = 12;

/// One line of the screen: printable ASCII, not blank, at most `N` characters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Text<const N: usize>(String);

impl<const N: usize> TryFrom<String> for Text<N> {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let plain = text.bytes().all(|byte| (b' '..=b'~').contains(&byte));
        if !plain || text.len() > N || text.trim().is_empty() {
            return Err("This text does not fit the screen");
        }
        Ok(Self(text))
    }
}

impl<const N: usize> From<Text<N>> for String {
    fn from(text: Text<N>) -> Self {
        text.0
    }
}

impl<const N: usize> Deref for Text<N> {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

pub type Name = Text<24>;
pub type Sentence = Text<60>;

/// One installed extra, as the adapter reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub name: Name,
    /// What it does.
    pub does: Sentence,
    /// What stops working without it. Shown before a removal.
    pub without: Sentence,
    /// The owner's choice.
    pub on: bool,
    /// False while it is turned on but has failed too often.
    pub works: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    #[default]
    List,
    /// One extra with two buttons: on or off, and Remove.
    Extra,
    /// The question before a removal: Keep, and Remove.
    Remove,
}

/// Where the highlight is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub step: Step,
    pub row: u8,
    /// The lower one of the two buttons.
    pub second: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    On,
    Off,
    /// Delete the program, its settings, its sign-ins and its permission.
    Remove,
}

struct Waiting {
    change: Change,
    name: Name,
    until: Instant,
}

/// What `Home` keeps for this page.
#[derive(Default)]
pub(crate) struct Installed {
    rows: Vec<Row>,
    report: u64,
    waiting: Option<Waiting>,
}

impl Installed {
    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.waiting.as_ref().map(|waiting| waiting.until)
    }
}

impl Home {
    /// The rows of the latest report, for the display.
    pub fn extras(&self) -> &[Row] {
        &self.installed.rows
    }

    pub(crate) fn extras_key(&mut self, key: Key, now: Instant) -> Reply {
        let Some(place) = self.screen.extras else {
            return Reply::Ignored;
        };
        let last = self.installed.rows.len().saturating_sub(1) as u8;
        let mut next = place;
        match (place.step, key) {
            (Step::List, Key::Back) => {
                self.screen.page = Page::Home;
                self.screen.notice = None;
                return self.paint(Reply::Paint);
            }
            (Step::Extra, Key::Back) => next.step = Step::List,
            (Step::Remove, Key::Back) => next.step = Step::Extra,
            _ if self.installed.waiting.is_some() => {}
            (Step::List, Key::Up) => next.row = place.row.saturating_sub(1),
            (Step::List, Key::Down) => next.row = last.min(place.row + 1),
            (_, Key::Up) => next.second = false,
            (_, Key::Down) => next.second = true,
            // Like on Home, an unseen highlight never selects anything.
            (_, Key::Ok) if !self.screen.ready => {}
            (Step::List, Key::Ok) => next.step = Step::Extra,
            (Step::Extra, Key::Ok) if place.second => {
                next.step = Step::Remove;
                next.second = false;
            }
            (Step::Extra, Key::Ok) => {
                let on = self.row(place).is_some_and(|row| row.on);
                return self.request(if on { Change::Off } else { Change::On }, now);
            }
            (Step::Remove, Key::Ok) if place.second => return self.request(Change::Remove, now),
            (Step::Remove, Key::Ok) => next.step = Step::Extra,
            _ => {}
        }
        if next == place {
            return Reply::Ignored;
        }
        if next.step == Step::List || place.step == Step::List {
            next.second = false;
        }
        self.screen.extras = Some(next);
        self.screen.notice = None;
        self.paint(Reply::Paint)
    }

    fn row(&self, place: Place) -> Option<&Row> {
        self.installed.rows.get(usize::from(place.row))
    }

    fn request(&mut self, change: Change, now: Instant) -> Reply {
        let place = self.screen.extras.unwrap_or_default();
        let (Some(row), Some(until)) = (self.row(place), now.checked_add(self.timeout)) else {
            return Reply::Ignored;
        };
        let name = row.name.clone();
        self.installed.waiting = Some(Waiting {
            change,
            name,
            until,
        });
        self.screen.notice = Some(Notice::Changing);
        self.paint(Reply::Change {
            report: self.installed.report,
            row: place.row,
            change,
        })
    }

    /// Take the adapter's latest list. It is also the only answer to a change.
    pub(crate) fn extras_report(&mut self, report: u64, rows: Vec<Row>) -> Reply {
        if report <= self.installed.report || rows.len() > MOST {
            return Reply::Ignored;
        }
        let waiting = self.installed.waiting.take();
        let old = std::mem::replace(&mut self.installed.rows, rows);
        self.installed.report = report;
        let rows = &self.installed.rows;
        if *rows == old && waiting.is_none() {
            return Reply::Snapshot;
        }
        let find = |name: &Name| rows.iter().position(|row| row.name == *name);
        let place = self.screen.extras.unwrap_or_default();
        let same = old
            .get(usize::from(place.row))
            .and_then(|row| find(&row.name));
        let last = rows.len().saturating_sub(1);
        let next = Place {
            row: same.unwrap_or(last.min(usize::from(place.row))) as u8,
            ..match waiting.is_none() && same.is_some() {
                true => place,
                // The question on the screen has been answered or is void.
                false => Place::default(),
            }
        };
        let outcome = waiting.map(|asked| {
            let on = find(&asked.name).map(|row| rows[row].on);
            match (asked.change, on) {
                (Change::Remove, None) => Some(Notice::Removed),
                (Change::On, Some(true)) | (Change::Off, Some(false)) => None,
                _ => Some(Notice::Unchanged),
            }
        });
        let empty = rows.is_empty();
        self.screen.extras = (!empty).then_some(next);
        if empty && self.screen.focus == Choice::Extras {
            self.screen.focus = Choice::Guide;
        }
        if empty && self.screen.page == Page::Extras {
            self.screen.page = Page::Home;
        }
        // Nothing about extras is on any other page.
        if !matches!(self.screen.page, Page::Home | Page::Extras) {
            return Reply::Snapshot;
        }
        if let Some(notice) = outcome {
            self.extras_notice(notice);
        }
        self.paint(Reply::Paint)
    }

    /// A message about an input stays. It matters more than an extra.
    fn extras_notice(&mut self, notice: Option<Notice>) {
        if matches!(self.screen.notice, None | Some(Notice::Changing)) {
            self.screen.notice = notice;
        }
    }

    /// The adapter did not answer. It may still have acted, so say only that.
    pub(crate) fn extras_expire(&mut self, now: Instant) -> Option<Reply> {
        self.installed.deadline().filter(|&until| now >= until)?;
        self.installed.waiting = None;
        self.screen.extras = self.screen.extras.map(|place| Place {
            row: place.row,
            ..Place::default()
        });
        if !matches!(self.screen.page, Page::Home | Page::Extras) {
            return Some(Reply::Snapshot);
        }
        self.extras_notice(Some(Notice::Unchanged));
        Some(self.paint(Reply::Paint))
    }
}
