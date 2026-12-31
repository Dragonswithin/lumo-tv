// SPDX-License-Identifier: GPL-2.0-or-later
//! The question that comes when a page in the desktop's browser needs the Internet and nobody
//! has allowed it. `settings::desktop` keeps the answer, and `lumo-desktop` hears every
//! change of it through `Tv::desktop_wish`.
//!
//! The question covers the desktop, which goes on below it without the keyboard and the
//! mouse. Not Now is selected. Every way out leads back to the desktop or to the Hub and
//! allows nothing. It never offers the home network: only the menu does, under System.
//! `lumo-desktop` asks at most once in a visit and names no page.
use super::Tv;
use super::sheet::{self, Step};
use crate::settings::desktop::{HOME_NETWORK, INTERNET};
use lumo_line::desktop::Access;
use lumo_line::page::Page;
use std::time::{Duration, Instant};

/// Somebody can be typing when the question comes. Until this time a key answers nothing.
pub(super) const READING: Duration = Duration::from_secs(1);

pub(super) fn page() -> Page {
    sheet::page(
        "A page needs the Internet",
        &[
            (
                "later",
                "Not Now",
                "The browser stays offline. You can change that later in the menu, under System, Apps and Desktop.",
            ),
            (
                "allow",
                "Allow Internet",
                "Websites are riskier on this TV than on a current computer, because its Linux is from 2013. Devices at home stay out of reach.",
            ),
        ],
    )
}

impl Tv {
    /// What the pages in the desktop's browser may reach now.
    pub(super) fn desktop_access(&self) -> Access {
        match (self.value(&INTERNET), self.value(&HOME_NETWORK)) {
            (0, _) => Access::Nothing,
            (_, 0) => Access::Internet,
            _ => Access::InternetAndHome,
        }
    }

    /// A page of this desktop has tried it.
    pub fn desktop_wants_internet(&mut self, ticket: u64, now: Instant) {
        if let Some(run) = self.desktop.run.as_mut().filter(|run| run.ticket == ticket) {
            run.wants_internet = true;
            self.ask_about_internet(now);
        }
    }

    /// Now, or when somebody sees the desktop again.
    pub(super) fn ask_about_internet(&mut self, now: Instant) {
        let is_shown = self.desktop_shown();
        let is_allowed = self.desktop_access() != Access::Nothing;
        let Some(run) = &mut self.desktop.run else {
            return;
        };
        run.wants_internet &= !is_allowed;
        if let Some(visit) = self.hub.as_mut().filter(|_| is_shown)
            && std::mem::take(&mut run.wants_internet)
        {
            visit.desktop = false;
            visit.show_step(Step::Internet(now));
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        }
    }

    /// Somebody has chosen that in the question, which says that the home stays closed.
    pub(super) fn allow_internet(&mut self, now: Instant) {
        self.change(&HOME_NETWORK, 0, now);
        self.change(&INTERNET, 1, now);
        self.back_to_desktop(now);
    }

    pub(super) fn back_to_desktop(&mut self, now: Instant) {
        if let Some(visit) = &mut self.hub {
            visit.leave_sheet();
            self.open_desktop(now);
        }
    }
}

#[cfg(test)]
mod tests;
