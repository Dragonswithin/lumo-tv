// SPDX-License-Identifier: GPL-2.0-or-later
//! The rows of the page Add a Phone for a first pairing over Bluetooth.
//!
//! No release has them, see the feature `bluetooth-setup`. They follow `tv::setup`, which
//! knows what is open and decides who may choose them. `Menu::show` asks it for a code when the
//! page opens. The code, the number and the question are beside the page and never on it, see
//! `view::setup`. The other rows of the page are in `setup`.
use super::{Entry, Menu, Place, Tv};
use crate::language::say;
use crate::tv::setup::Step;
use crate::view::Value;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum CodeRow {
    Show,
    /// Only to read, while the code is there or on its way.
    Scan,
    Close,
    Refuse,
    Allow,
    Finishing,
}

const SHOW: &str = "Show Code turns on Bluetooth to set up a phone.";
const SCAN: &str = "In Lumo Remote, choose Add a TV, then Scan Code.";
const BUTTONS: &str = "Use the buttons on the TV.";

impl Menu {
    /// Whether this page is on the screen, with nothing over it.
    pub(crate) fn code_open(&self) -> bool {
        let place = self.pages.last().map(|(place, _)| *place);
        matches!(place, Some(Place::AddPhone { .. }))
            && self.typing.is_none()
            && self.opening.is_none()
    }

    /// Other rows have come, and the first one is always the one that changes nothing.
    pub(crate) fn focus_code(&mut self) {
        if let Some((Place::AddPhone { .. }, focus)) = self.pages.last_mut() {
            *focus = Some(0);
        }
    }
}

impl CodeRow {
    pub(super) fn entries(tv: &Tv) -> Vec<Entry> {
        let rows: &[Self] = match tv.setup_step() {
            Step::Closed => &[Self::Show],
            Step::Starting | Step::Code => &[Self::Scan],
            Step::Paired => &[Self::Close],
            Step::Question => &[Self::Refuse, Self::Allow],
            Step::Allowed => &[Self::Finishing],
        };
        rows.iter().copied().map(Entry::Code).collect()
    }

    /// Whether the page has nothing else, because a phone waits for an answer or has its key.
    pub(super) fn is_alone(tv: &Tv) -> bool {
        matches!(
            tv.setup_step(),
            Step::Question | Step::Allowed | Step::Paired
        )
    }

    pub(super) fn row(self) -> (String, Value) {
        let (title, value) = match self {
            Self::Show => ("Show Code", Value::Action),
            Self::Scan => ("Scan the Code", Value::Fact(say("Bluetooth").into())),
            Self::Close => ("Close", Value::Action),
            Self::Refuse => ("Don’t Allow", Value::Action),
            Self::Allow => ("Allow", Value::Action),
            Self::Finishing => ("Finishing…", Value::Fact(String::new())),
        };
        (say(title).into(), value)
    }

    pub(super) fn obstacle(self, tv: &Tv) -> Option<&'static str> {
        let is_off = self == Self::Show && !tv.setup_possible();
        is_off.then_some("Phone Control is off. Turn it on first.")
    }

    pub(super) fn help(self, tv: &Tv) -> String {
        let help = match (self, tv.setup_step()) {
            (Self::Show, _) => tv.setup_message().unwrap_or(SHOW),
            (Self::Close, _) => tv.setup_message().unwrap_or_default(),
            (Self::Scan, Step::Starting) => "Starting Bluetooth…",
            (Self::Scan, _) => SCAN,
            _ => "",
        };
        // This phone has lost its link to the TV, so nobody can answer with it.
        let is_alone = tv.setup_was_linked()
            && matches!(
                tv.setup_step(),
                Step::Starting | Step::Code | Step::Question
            );
        let buttons = if is_alone { say(BUTTONS) } else { "" };
        [buttons, if help.is_empty() { "" } else { say(help) }]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(super) fn choose(self, menu: &mut Menu, tv: &mut Tv, now: Instant) {
        let before = tv.setup_step();
        match self {
            Self::Show => tv.show_setup_code(now),
            // On a new TV this was the only page, and then the menu closes, see `Menu::press`.
            Self::Close => {
                tv.close_setup(now);
                menu.pages.pop();
            }
            Self::Refuse => tv.answer_setup(false, now),
            Self::Allow => tv.answer_setup(true, now),
            Self::Scan | Self::Finishing => {}
        }
        if tv.setup_step() != before {
            menu.focus_code();
        }
    }
}
