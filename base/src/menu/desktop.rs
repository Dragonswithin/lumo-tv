// SPDX-License-Identifier: GPL-2.0-or-later
//! The pages about the optional desktop: what its browser may reach, and installing, updating
//! and removing it. They are there as soon as Lumo brings the desktop's program along.
//!
//! A page asks before anything is deleted, and its first row changes nothing. Whatever deletes
//! a person's files also needs the PIN if there is one, like a reset of the TV.
//! `tv/hub/desktop/work.rs` keeps the work, which goes on when the menu closes.
//!
//! The question about unsaved work comes up by itself, over whatever is on the screen, when the
//! TV wants to turn off. `tv/hub/desktop/leave.rs` opens it and says what follows.
use super::{Entry, Menu, Order, Place, Tv};
use crate::language::say;
use crate::settings::desktop;
use crate::tv::OffCause;
use crate::tv::locks::Goal;
use crate::view::Value;
use lumo_line::desktop::Job;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Sheet {
    Main,
    /// The questions.
    Remove,
    DeleteFiles,
    /// The TV can't turn off yet.
    Unsaved,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    /// Only to read, while it goes on.
    Working(Job, Option<u8>),
    Install,
    Ask(Sheet),
    Do(Job),
    /// The answers to `Sheet::Unsaved`.
    Return,
    GiveUp,
}

impl Sheet {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Main => lumo_line::desktop::NAME,
            Self::Remove => "Remove Desktop?",
            Self::DeleteFiles => "Delete Files?",
            Self::Unsaved => "Unsaved Changes",
        }
    }

    pub(super) fn entries(self, tv: &Tv) -> Vec<Entry> {
        let found = tv.desktop();
        let do_it = |job| Entry::Desktop(Action::Do(job));
        let mut rows = Vec::new();
        match self {
            Self::Main => {
                let settings = desktop::ALL.into_iter().filter(|_| found.is_installed);
                rows.extend(settings.map(|setting| Entry::Setting(setting, tv.input())));
                let mut add = |action| rows.push(Entry::Desktop(action));
                if let Some((job, percent)) = tv.desktop_work() {
                    add(Action::Working(job, percent));
                    return rows;
                }
                add(Action::Install);
                if found.is_installed {
                    add(Action::Ask(Self::Remove));
                }
                if found.has_files {
                    add(Action::Ask(Self::DeleteFiles));
                }
            }
            Self::Remove => {
                rows.extend([Entry::Leave, do_it(Job::Remove)]);
                rows.extend(found.has_files.then_some(do_it(Job::RemoveAll)));
            }
            Self::DeleteFiles => rows.extend([Entry::Leave, do_it(Job::DeleteFiles)]),
            Self::Unsaved => rows.extend([Action::Return, Action::GiveUp].map(Entry::Desktop)),
        }
        rows
    }
}

const DELETES: &str =
    "Deletes all documents, downloads and browser data of Desktop. This cannot be undone.";

impl Action {
    pub(super) fn row(self, tv: &Tv) -> (String, Value) {
        let found = tv.desktop();
        let title = match self {
            Self::Working(job, percent) => {
                let title = match job {
                    Job::Install => "Installing Desktop",
                    _ => "Working on Desktop",
                };
                let percent = percent.map(|percent| format!("{percent}%"));
                return (say(title).into(), Value::Fact(percent.unwrap_or_default()));
            }
            Self::Install if found.is_installed => "Update From USB",
            Self::Install => "Install From USB",
            Self::Ask(Sheet::Remove) => {
                return (say("Remove Desktop").into(), Value::Page(String::new()));
            }
            Self::Ask(_) => {
                let title = say("Delete Files of Desktop").into();
                return (title, Value::Page(String::new()));
            }
            Self::Do(Job::Remove) if found.has_files => "Remove and Keep Files",
            Self::Do(Job::RemoveAll) => "Remove and Delete Files",
            Self::Do(Job::Remove) => "Remove",
            Self::Do(_) => "Delete",
            Self::Return => "Open Desktop",
            Self::GiveUp => "Close Without Saving",
        };
        (say(title).into(), Value::Action)
    }

    pub(super) fn obstacle(self, tv: &Tv) -> Option<&'static str> {
        match self {
            Self::Working(..) | Self::Return | Self::GiveUp => None,
            _ => tv.desktop_obstacle(),
        }
    }

    pub(super) fn help(self, tv: &Tv) -> &'static str {
        match self {
            Self::Working(Job::Install, _) => {
                "Leave the USB drive in the TV. You can leave this page."
            }
            Self::Working(..) => "Leave the TV plugged in. You can leave this page.",
            Self::Install => {
                "Needs a USB drive with lumo-desktop.bin, signed for this TV. Files that you have \
                 in Desktop stay."
            }
            Self::Ask(Sheet::Remove) | Self::Do(Job::Remove) if tv.desktop().has_files => {
                "Its files can stay on the TV, where they use 512 MB. They are back when you \
                 install it again."
            }
            Self::Ask(Sheet::Remove) | Self::Do(Job::Remove) => {
                "You can install it again from a USB drive."
            }
            Self::Ask(_) | Self::Do(_) => DELETES,
            Self::Return => match tv.desktop_leaves_for() {
                Some(OffCause::Power) => {
                    "Desktop has unsaved changes. Without an answer, it closes in 30 seconds and \
                     they are lost."
                }
                Some(OffCause::Timer) => {
                    "Desktop has unsaved changes. Without an answer, the screen goes dark and they \
                     stay."
                }
                _ => "Desktop has unsaved changes. Without an answer, the TV doesn’t restart.",
            },
            Self::GiveUp => match tv.desktop_leaves_for() {
                Some(OffCause::Restart(_)) => {
                    "Restarts the TV. The unsaved changes in Desktop are lost."
                }
                _ => "Turns off the TV. The unsaved changes in Desktop are lost.",
            },
        }
    }

    pub(super) fn choose(self, menu: &mut Menu, tv: &mut Tv, now: Instant) -> Option<Order> {
        match self {
            Self::Return => return tv.return_to_work(now),
            Self::GiveUp => return tv.give_up_work(now),
            Self::Working(..) => {}
            Self::Install => tv.begin_desktop_work(Job::Install),
            Self::Ask(sheet) => menu.show(Place::Desktop(sheet), tv, now),
            Self::Do(job) if job != Job::Remove && tv.has_pin() => {
                menu.ask_for_pin(Goal::Desktop(job), tv, now);
            }
            Self::Do(job) => {
                menu.leave_desktop_question();
                tv.begin_desktop_work(job);
            }
        }
        None
    }
}

impl Menu {
    /// Somebody has answered it, so the page before says how it goes.
    pub(super) fn leave_desktop_question(&mut self) {
        self.pages.pop_if(|(place, _)| {
            matches!(place, Place::Desktop(Sheet::Remove | Sheet::DeleteFiles))
        });
    }
}
