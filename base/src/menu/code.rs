// SPDX-License-Identifier: GPL-2.0-or-later
//! The page for a first pairing over Bluetooth, below `Set Up a Phone`.
//!
//! No release has it, see the feature `bluetooth-setup`. Its rows follow `tv::setup`, which
//! knows what is open and decides who may choose them. The code, the number and the question
//! are beside the page and never on it, see `view::setup`.
use super::{Entry, Menu, Place, Tv};
use crate::language::say;
use crate::tv::setup::Step;
use crate::view::Value;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum CodeRow {
    Show,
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
        place == Some(Place::Code) && self.typing.is_none() && self.opening.is_none()
    }

    /// Other rows have come, and the first one is always the one that changes nothing.
    pub(crate) fn focus_code(&mut self) {
        if let Some((Place::Code, focus)) = self.pages.last_mut() {
            *focus = Some(0);
        }
    }
}

impl CodeRow {
    pub(super) fn entries(tv: &Tv) -> Vec<Entry> {
        let rows: &[Self] = match tv.setup_step() {
            Step::Closed => &[Self::Show],
            Step::Paired | Step::Starting | Step::Code => &[Self::Close],
            Step::Question => &[Self::Refuse, Self::Allow],
            Step::Allowed => &[Self::Finishing],
        };
        rows.iter().copied().map(Entry::Code).collect()
    }

    pub(super) fn row(self) -> (String, Value) {
        let (title, value) = match self {
            Self::Show => ("Show Code", Value::Action),
            Self::Close => ("Close", Value::Action),
            Self::Refuse => ("Don’t Allow", Value::Action),
            Self::Allow => ("Allow", Value::Action),
            Self::Finishing => ("Finishing…", Value::Fact(String::new())),
        };
        (say(title).into(), value)
    }

    pub(super) fn obstacle(self, tv: &Tv) -> Option<&'static str> {
        (self == Self::Show && !tv.setup_possible()).then_some("Phone Control is off.")
    }

    pub(super) fn help(self, tv: &Tv) -> String {
        let help = match (self, tv.setup_step()) {
            (Self::Show, _) => tv.setup_message().unwrap_or(SHOW),
            (Self::Close, Step::Paired) => tv.setup_message().unwrap_or_default(),
            (Self::Close, Step::Starting) => "Starting Bluetooth…",
            (Self::Close, _) => SCAN,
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
            Self::Close => {
                let is_over = tv.setup_step() == Step::Paired;
                tv.close_setup(now);
                if is_over {
                    menu.pages.pop();
                }
            }
            Self::Refuse => tv.answer_setup(false, now),
            Self::Allow => tv.answer_setup(true, now),
            Self::Finishing => {}
        }
        if tv.setup_step() != before {
            menu.focus_code();
        }
    }
}
