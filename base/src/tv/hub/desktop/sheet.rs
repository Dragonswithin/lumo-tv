// SPDX-License-Identifier: GPL-2.0-or-later
//! A page of the TV itself that stands between the desktop's card and the desktop. `repair`
//! has those about a damaged file and `controls` the one about a missing keyboard. The one
//! in `internet` comes over an open desktop and leads back to it.
//!
//! The Hub's own process can't bring such a page up or answer it. It covers the page with
//! the card and gives it back, and its first row always changes nothing and is selected.
//! The keys of the remote are enough for all of them.
use super::super::Visit;
use super::{Key, LINK, Row, Tv, Value, controls, internet, repair};
use lumo_line::page::Page;
use std::time::Instant;

/// No page of the Hub's process has this name, and it must not look like one of its cards.
const PAGE: &str = "desktop";

#[derive(Clone, Debug)]
pub(in crate::tv::hub) struct Sheet {
    pub(super) step: Step,
    /// What lies below: its name, its rows and the one that was chosen.
    name: String,
    page: Page,
    focus: Option<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Step {
    Repair(repair::Step),
    NoControls {
        has_radio: bool,
    },
    /// Since when.
    Internet(Instant),
}

impl Step {
    fn page(self) -> Page {
        match self {
            Self::Repair(step) => step.page(),
            Self::NoControls { has_radio } => controls::page(has_radio),
            Self::Internet(_) => internet::page(),
        }
    }
}

/// Rows of an id, a title and its explanation.
pub(super) fn page(title: &str, rows: &[(&str, &str, &str)]) -> Page {
    let row = |&(id, title, help): &(&str, &str, &str)| {
        let value = Value::Page {
            id: LINK.into(),
            summary: String::new(),
        };
        Row::new(id, title, value).with_help(help)
    };
    Page {
        title: title.into(),
        rows: rows.iter().map(row).collect(),
        ..Page::default()
    }
}

impl Visit {
    /// Whether the question about the Internet stands over the open desktop.
    pub(super) fn asks_about_internet(&self) -> bool {
        let step = self.sheet.as_deref().map(|sheet| sheet.step);
        matches!(step, Some(Step::Internet(_)))
    }

    pub(super) fn show_step(&mut self, step: Step) {
        let page = step.page();
        match &mut self.sheet {
            Some(sheet) => {
                sheet.step = step;
                self.page = page;
            }
            None => {
                self.sheet = Some(Box::new(Sheet {
                    step,
                    name: std::mem::replace(&mut self.name, PAGE.into()),
                    page: std::mem::replace(&mut self.page, page),
                    focus: self.focus,
                }));
            }
        }
        self.focus = Some(0);
        self.presented = false;
    }

    pub(super) fn leave_sheet(&mut self) {
        if let Some(sheet) = self.sheet.take() {
            (self.name, self.page, self.focus) = (sheet.name, sheet.page, sheet.focus);
            self.presented = false;
            // The inventory may have changed meanwhile.
            self.card_keep();
            self.read_web = true;
        }
    }
}

impl Tv {
    pub(in crate::tv::hub) fn sheet_key(&mut self, key: Key, linear: bool, now: Instant) {
        let Some(visit) = &mut self.hub else { return };
        let Some(sheet) = &visit.sheet else { return };
        let asks_about_internet = match sheet.step {
            Step::Internet(since) if key != Key::Back && now < since + internet::READING => return,
            step => matches!(step, Step::Internet(_)),
        };
        match key {
            Key::Left | Key::Right | Key::Up | Key::Down => visit.move_focus(key, linear),
            Key::Ok if !visit.presented => return,
            Key::Ok if visit.focus == Some(1) => {
                return match sheet.step {
                    Step::Repair(step) => self.answer_repair(step, now),
                    Step::NoControls { .. } => self.open_awaited_desktop(now),
                    Step::Internet(_) => self.allow_internet(now),
                };
            }
            Key::Ok | Key::Back if asks_about_internet => return self.back_to_desktop(now),
            Key::Ok | Key::Back => visit.leave_sheet(),
            _ => return,
        }
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
    }
}
