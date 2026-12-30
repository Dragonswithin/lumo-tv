// SPDX-License-Identifier: GPL-2.0-or-later
//! A damaged file with everything a person keeps in the desktop. Opening the card has just
//! failed because of it. A check comes first and changes nothing. Then a page asks whether
//! to repair, says what can be lost, and has **Not Now** selected.
//!
//! The page is local. The Hub's own process can't bring it up or answer it. It covers the
//! page with the card and gives it back. Whoever leaves early changes nothing about the work:
//! a check is harmless, and a repair goes on to its end. The next desktop waits for both.
//! `desktop/care.rs` beside `main.rs` starts the program.
use super::super::Visit;
use super::{Key, Row, Tv, Value};
use lumo_line::desktop::{Care, Health};
use lumo_line::page::Page;
use std::time::Instant;

/// No page of the Hub's process has this name, and it must not look like one of its cards.
const PAGE: &str = "repair";
const REPAIRED: &str = "The files of Desktop are repaired.";
const FAILED: &str = "The files of Desktop can’t be checked now. Restart the TV and try again.";

#[derive(Clone, Debug)]
pub(in crate::tv::hub) struct Sheet {
    step: Step,
    /// What lies below: its name, its rows and the one that was chosen.
    name: String,
    page: Page,
    focus: Option<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
    /// The number tells this work from an earlier one that nobody waits for any more.
    Working {
        care: Care,
        ticket: u64,
        has_begun: bool,
    },
    Asking,
    Hopeless(Care),
}

impl Step {
    fn page(self) -> Page {
        let (title, rows): (_, &[(&str, &str, &str)]) = match self {
            Self::Working {
                care: Care::Check, ..
            } => (
                "Checking the files of Desktop…",
                &[(
                    "later",
                    "Not Now",
                    "Lumo looks for damage and changes nothing.",
                )],
            ),
            Self::Working {
                care: Care::Repair, ..
            } => (
                "Repairing the files of Desktop…",
                &[(
                    "later",
                    "Back",
                    "Leave the TV plugged in. The repair goes on if you leave this page.",
                )],
            ),
            Self::Asking => (
                "The files of Desktop are damaged",
                &[
                    (
                        "later",
                        "Not Now",
                        "Nothing changes. Desktop can’t open until its files are repaired.",
                    ),
                    (
                        "repair",
                        "Repair",
                        "Documents, downloads and browser data that are damaged can be lost. What only lost its place comes back in the folder Recovered.",
                    ),
                ],
            ),
            Self::Hopeless(care) => (
                "The files of Desktop can’t be repaired",
                &[(
                    "later",
                    "Back",
                    match care {
                        Care::Check => "Nothing was changed. Desktop can’t open with these files.",
                        Care::Repair => "Some damage is left. Desktop can’t open with these files.",
                    },
                )],
            ),
        };
        let row = |&(id, title, help): &(&str, &str, &str)| {
            let value = Value::Page {
                id: super::LINK.into(),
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
}

impl Visit {
    fn show_step(&mut self, step: Step) {
        let page = step.page();
        match &mut self.repair {
            Some(sheet) => {
                sheet.step = step;
                self.page = page;
            }
            None => {
                self.repair = Some(Box::new(Sheet {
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

    fn leave_repair(&mut self) {
        if let Some(sheet) = self.repair.take() {
            (self.name, self.page, self.focus) = (sheet.name, sheet.page, sheet.focus);
            self.presented = false;
            // The inventory may have changed meanwhile.
            self.read_web = true;
        }
    }
}

impl Tv {
    /// The desktop has just failed to open, in front of somebody.
    pub(super) fn check_desktop(&mut self) {
        self.work_on_desktop(Care::Check);
    }

    fn work_on_desktop(&mut self, care: Care) {
        let Some(visit) = &mut self.hub else { return };
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        visit.show_step(Step::Working {
            care,
            ticket: self.hub_ticket,
            has_begun: false,
        });
    }

    pub(in crate::tv::hub) fn repair_key(&mut self, key: Key, linear: bool) {
        let Some(visit) = &mut self.hub else { return };
        let Some(sheet) = &visit.repair else { return };
        match key {
            Key::Left | Key::Right | Key::Up | Key::Down => visit.move_focus(key, linear),
            Key::Ok if !visit.presented => return,
            Key::Ok if sheet.step == Step::Asking && visit.focus == Some(1) => {
                return self.work_on_desktop(Care::Repair);
            }
            Key::Ok | Key::Back => visit.leave_repair(),
            _ => return,
        }
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
    }

    /// Work that nobody has begun yet. Ask only while no program of the desktop runs.
    pub fn desktop_care(&mut self) -> Option<(u64, Care)> {
        let sheet = self.hub.as_mut()?.repair.as_mut()?;
        let Step::Working {
            care,
            ticket,
            has_begun,
        } = &mut sheet.step
        else {
            return None;
        };
        (!std::mem::replace(has_begun, true)).then_some((*ticket, *care))
    }

    /// The work is over. Without an answer the program couldn't do it.
    pub fn desktop_cared(&mut self, done: u64, health: Option<Health>, now: Instant) {
        let Some(visit) = &mut self.hub else { return };
        let care = match visit.repair.as_ref().map(|sheet| sheet.step) {
            Some(Step::Working { care, ticket, .. }) if ticket == done => care,
            // Somebody has left. The next opening says how it went.
            _ => return,
        };
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        match health {
            Some(Health::Repairable) => visit.show_step(Step::Asking),
            Some(Health::Hopeless) => visit.show_step(Step::Hopeless(care)),
            Some(Health::Sound) => {
                visit.leave_repair();
                self.open_desktop(now);
                self.say(REPAIRED, now);
            }
            None => {
                visit.leave_repair();
                self.say(FAILED, now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{draw, tv};
    use super::*;
    use crate::language::{Language, check, speak, tell};
    use crate::tv::hub::ROOT;
    use lumo_line::desktop::{CARD, Why};

    /// The card was chosen, and the desktop found its files damaged.
    fn damaged(now: Instant) -> (Tv, u64) {
        let mut tv = tv(now);
        tv.act_in_hub(Key::Ok, false, now);
        let ticket = tv.desktop_wish().unwrap().ticket;
        tv.desktop_ended(ticket, Some(Why::HomeDamaged), now);
        assert_eq!(tv.desktop_wish(), None);
        let (ticket, care) = tv.desktop_care().unwrap();
        assert_eq!(care, Care::Check);
        assert_eq!(tv.desktop_care(), None, "only once");
        draw(&mut tv);
        (tv, ticket)
    }

    fn press(tv: &mut Tv, key: Key, now: Instant) {
        tv.act_in_hub(key, false, now);
        draw(tv);
    }

    fn title(tv: &Tv) -> String {
        tv.hub_frame().unwrap().page.title
    }

    fn chosen(tv: &Tv) -> String {
        tv.hub.as_ref().unwrap().row().unwrap().id.clone()
    }

    #[test]
    fn only_a_chosen_repair_repairs_and_then_the_desktop_opens() {
        let now = Instant::now();
        let (mut tv, ticket) = damaged(now);
        assert_eq!(tv.foreground(), None);
        tv.desktop_cared(ticket, Some(Health::Repairable), now);
        // A key that was meant for the page before does nothing.
        tv.act_in_hub(Key::Ok, false, now);
        draw(&mut tv);
        assert_eq!(title(&tv), "The files of Desktop are damaged");
        assert_eq!(chosen(&tv), "later");
        assert_eq!(tv.desktop_care(), None);

        press(&mut tv, Key::Down, now);
        press(&mut tv, Key::Ok, now);
        let (repair, care) = tv.desktop_care().unwrap();
        assert_eq!(care, Care::Repair);
        assert_eq!(title(&tv), "Repairing the files of Desktop…");
        tv.desktop_cared(ticket, Some(Health::Hopeless), now);
        assert_eq!(
            title(&tv),
            "Repairing the files of Desktop…",
            "an old answer"
        );
        tv.desktop_cared(repair, Some(Health::Sound), now);
        assert!(tv.desktop_wish().unwrap().is_visible);
        assert_eq!(tv.notice.as_ref().unwrap().0, REPAIRED);
        // Back leads to the card and not to a question that is over.
        press(&mut tv, Key::Back, now);
        assert_eq!(
            (tv.hub.as_ref().unwrap().name.as_str(), chosen(&tv)),
            (ROOT, CARD.into())
        );
    }

    #[test]
    fn every_other_way_changes_nothing() {
        let now = Instant::now();
        for key in [Key::Ok, Key::Back] {
            let (mut tv, ticket) = damaged(now);
            tv.desktop_cared(ticket, Some(Health::Repairable), now);
            draw(&mut tv);
            press(&mut tv, key, now);
            assert_eq!(chosen(&tv), CARD);
            assert_eq!((tv.desktop_care(), tv.desktop_wish()), (None, None));
        }
        let (mut tv, ticket) = damaged(now);
        press(&mut tv, Key::Exit, now);
        tv.desktop_cared(ticket, Some(Health::Repairable), now);
        assert_eq!((tv.desktop_care(), tv.desktop_wish()), (None, None));
    }

    #[test]
    fn a_failure_says_what_happened() {
        let now = Instant::now();
        let (mut tv, ticket) = damaged(now);
        tv.desktop_cared(ticket, Some(Health::Hopeless), now);
        draw(&mut tv);
        assert_eq!(title(&tv), "The files of Desktop can’t be repaired");
        press(&mut tv, Key::Ok, now);
        assert_eq!(chosen(&tv), CARD);

        let (mut tv, ticket) = damaged(now);
        tv.desktop_cared(ticket, None, now);
        assert_eq!(tv.notice.as_ref().unwrap().0, FAILED);
        assert_eq!(chosen(&tv), CARD);
    }

    #[test]
    fn all_words_have_a_translation() {
        let work = |care| Step::Working {
            care,
            ticket: 0,
            has_begun: false,
        };
        let steps = [
            work(Care::Check),
            work(Care::Repair),
            Step::Asking,
            Step::Hopeless(Care::Check),
            Step::Hopeless(Care::Repair),
        ];
        let mut words = vec![REPAIRED.to_owned(), FAILED.to_owned()];
        for page in steps.map(Step::page) {
            words.push(page.title);
            words.extend(page.rows.into_iter().flat_map(|row| [row.title, row.help]));
        }
        for text in &words {
            speak(Language::Spanish, || tell(text));
            speak(Language::French, || tell(text));
        }
        assert_eq!(check::missing(), Vec::<String>::new());
    }
}
