// SPDX-License-Identifier: GPL-2.0-or-later
//! A damaged file with everything a person keeps in the desktop. Opening the card has just
//! failed because of it. A check comes first and changes nothing. Then a page asks whether
//! to repair, says what can be lost, and has **Not Now** selected.
//!
//! If nothing can repair the file, the way out is to delete it, with a question of its own.
//! It isn't offered when the program for repairs has only failed itself, because a new start
//! of the TV can help then.
//!
//! `sheet` shows the pages, and `work` keeps what is going on. Whoever leaves early changes
//! nothing about that: a check is harmless, and a repair goes on to its end.
use super::Tv;
use super::sheet;
use crate::tv::locks::Goal;
use lumo_line::desktop::{Job, Outcome};
use lumo_line::page::Page;
use std::time::Instant;

const REPAIRED: &str = "The files of Desktop are repaired.";
const DELETED: &str = "The files of Desktop are deleted.";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Step {
    /// `work` knows more about it.
    Working(Job),
    /// Whether to repair.
    Asking,
    /// After this job.
    Hopeless(Job),
    /// Whether to delete the files.
    Deleting,
    /// The work couldn't be done now. That says nothing about the files.
    Failing,
}

impl Step {
    pub(super) fn page(self) -> Page {
        let (title, rows): (_, &[(&str, &str, &str)]) = match self {
            Self::Working(Job::Repair) => (
                "Repairing the files of Desktop…",
                &[(
                    "later",
                    "Back",
                    "Leave the TV plugged in. The repair goes on if you leave this page.",
                )],
            ),
            Self::Working(Job::DeleteFiles) => (
                "Deleting the files of Desktop…",
                &[("later", "Back", "Desktop then opens with empty folders.")],
            ),
            Self::Working(_) => (
                "Checking the files of Desktop…",
                &[(
                    "later",
                    "Not Now",
                    "Lumo looks for damage and changes nothing.",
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
            Self::Hopeless(job) => (
                "The files of Desktop can’t be repaired",
                &[
                    (
                        "later",
                        "Back",
                        match job {
                            Job::Repair => {
                                "Some damage is left. Desktop can’t open with these files."
                            }
                            _ => "Nothing was changed. Desktop can’t open with these files.",
                        },
                    ),
                    (
                        "delete",
                        "Delete Files",
                        "Another page asks first. Desktop can then open again.",
                    ),
                ],
            ),
            Self::Deleting => (
                "Delete Files?",
                &[
                    ("later", "No", "Everything stays as it is."),
                    (
                        "delete",
                        "Delete",
                        "Deletes all documents, downloads and browser data of Desktop. This cannot be undone.",
                    ),
                ],
            ),
            Self::Failing => (
                "The files of Desktop can’t be checked now",
                &[("later", "Back", "Restart the TV and try again.")],
            ),
        };
        sheet::page(title, rows)
    }
}

impl Tv {
    /// Somebody has chosen the second row of this page.
    pub(super) fn answer_repair(&mut self, step: Step, now: Instant) {
        match step {
            Step::Asking => self.begin_desktop_work(Job::Repair),
            Step::Hopeless(_) => {
                if let Some(visit) = &mut self.hub {
                    visit.show_step(sheet::Step::Repair(Step::Deleting));
                    self.hub_ticket = self.hub_ticket.wrapping_add(1);
                }
            }
            Step::Deleting if self.has_pin() => {
                self.ask_for_pin(Goal::Desktop(Job::DeleteFiles), now);
            }
            Step::Deleting => self.begin_desktop_work(Job::DeleteFiles),
            Step::Working(_) | Step::Failing => {}
        }
    }

    /// Work that somebody has waited for on its page is over.
    pub(super) fn after_repair(&mut self, job: Job, outcome: Option<Outcome>, now: Instant) {
        let Some(visit) = &mut self.hub else { return };
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        let step = match outcome {
            Some(Outcome::Sound | Outcome::Gone) => {
                visit.leave_sheet();
                self.open_desktop(now);
                let is_repaired = outcome == Some(Outcome::Sound);
                return self.say(if is_repaired { REPAIRED } else { DELETED }, now);
            }
            Some(Outcome::Repairable) => Step::Asking,
            Some(Outcome::Hopeless) => Step::Hopeless(job),
            _ => Step::Failing,
        };
        visit.show_step(sheet::Step::Repair(step));
    }
}

#[cfg(test)]
mod tests {
    use super::super::Key;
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
        let (ticket, job) = tv.desktop_job().unwrap();
        assert_eq!(job, Job::Check);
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
        tv.desktop_done(ticket, Some(Outcome::Repairable), now);
        // A key that was meant for the page before does nothing.
        tv.act_in_hub(Key::Ok, false, now);
        draw(&mut tv);
        assert_eq!(title(&tv), "The files of Desktop are damaged");
        assert_eq!(chosen(&tv), "later");
        assert_eq!(tv.desktop_job(), None);

        press(&mut tv, Key::Down, now);
        press(&mut tv, Key::Ok, now);
        let (repair, job) = tv.desktop_job().unwrap();
        assert_eq!(job, Job::Repair);
        assert_eq!(title(&tv), "Repairing the files of Desktop…");
        tv.desktop_done(ticket, Some(Outcome::Hopeless), now);
        assert_eq!(
            title(&tv),
            "Repairing the files of Desktop…",
            "an old answer"
        );
        tv.desktop_done(repair, Some(Outcome::Sound), now);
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
            tv.desktop_done(ticket, Some(Outcome::Repairable), now);
            draw(&mut tv);
            press(&mut tv, key, now);
            assert_eq!(chosen(&tv), CARD);
            assert_eq!((tv.desktop_job(), tv.desktop_wish()), (None, None));
        }
        let (mut tv, ticket) = damaged(now);
        press(&mut tv, Key::Exit, now);
        tv.desktop_done(ticket, Some(Outcome::Repairable), now);
        assert_eq!((tv.desktop_job(), tv.desktop_wish()), (None, None));
    }

    #[test]
    fn deleting_the_files_is_the_last_way_and_has_its_own_question() {
        let now = Instant::now();
        let (mut tv, ticket) = damaged(now);
        tv.desktop_done(ticket, Some(Outcome::Hopeless), now);
        draw(&mut tv);
        assert_eq!(title(&tv), "The files of Desktop can’t be repaired");
        assert_eq!(chosen(&tv), "later");
        press(&mut tv, Key::Down, now);
        press(&mut tv, Key::Ok, now);
        assert_eq!(title(&tv), "Delete Files?");
        assert_eq!(tv.hub.as_ref().unwrap().row().unwrap().title, "No");
        assert_eq!(tv.desktop_job(), None);
        for key in [Key::Ok, Key::Back] {
            let mut tv = tv.clone();
            press(&mut tv, key, now);
            assert_eq!(chosen(&tv), CARD);
            assert_eq!((tv.desktop_job(), tv.desktop_wish()), (None, None));
        }
        press(&mut tv, Key::Down, now);
        press(&mut tv, Key::Ok, now);
        let (ticket, job) = tv.desktop_job().unwrap();
        assert_eq!(job, Job::DeleteFiles);
        assert_eq!(title(&tv), "Deleting the files of Desktop…");
        tv.desktop_done(ticket, Some(Outcome::Gone), now);
        assert!(tv.desktop_wish().unwrap().is_visible);
        assert_eq!(tv.notice.as_ref().unwrap().0, DELETED);
    }

    #[test]
    fn a_failure_of_the_program_itself_never_leads_to_deleting() {
        let now = Instant::now();
        for outcome in [Some(Outcome::Failing), None] {
            let (mut tv, ticket) = damaged(now);
            tv.desktop_done(ticket, outcome, now);
            draw(&mut tv);
            assert_eq!(title(&tv), "The files of Desktop can’t be checked now");
            assert_eq!(tv.hub_frame().unwrap().page.rows.len(), 1);
            press(&mut tv, Key::Down, now);
            press(&mut tv, Key::Ok, now);
            assert_eq!(chosen(&tv), CARD);
            assert_eq!(tv.desktop_job(), None);
        }
    }

    #[test]
    fn whoever_comes_back_sees_the_same_work() {
        let now = Instant::now();
        let (mut tv, ticket) = damaged(now);
        press(&mut tv, Key::Back, now);
        tv.web_offers(None);
        draw(&mut tv);
        assert_eq!(chosen(&tv), CARD);
        press(&mut tv, Key::Ok, now);
        assert_eq!(title(&tv), "Checking the files of Desktop…");
        assert_eq!((tv.desktop_job(), tv.desktop_wish()), (None, None));
        tv.desktop_done(ticket, Some(Outcome::Repairable), now);
        draw(&mut tv);
        assert_eq!(title(&tv), "The files of Desktop are damaged");
    }

    #[test]
    fn all_words_have_a_translation() {
        let steps = [
            Step::Working(Job::Check),
            Step::Working(Job::Repair),
            Step::Working(Job::DeleteFiles),
            Step::Asking,
            Step::Hopeless(Job::Check),
            Step::Hopeless(Job::Repair),
            Step::Deleting,
            Step::Failing,
        ];
        let mut words = vec![REPAIRED.to_owned(), DELETED.to_owned()];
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
