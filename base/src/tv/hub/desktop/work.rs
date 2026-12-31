// SPDX-License-Identifier: GPL-2.0-or-later
//! Work on the installed desktop while none is open: installing, removing, checking and
//! repairing. There is one `Job` at a time, and it belongs to the TV and not to the page that
//! began it. So everybody can leave, and the desktop can't open before it is over.
//!
//! `repair` has the pages in the Hub for a damaged file, and `menu/desktop.rs` those in the
//! menu. `desktop.rs` beside `main.rs` runs the program that does the work.
use super::repair::Step;
use super::{Tv, sheet, words};
use lumo_line::desktop::{Job, Outcome, Why};
use std::time::Instant;

const BUSY: &str = "Lumo is still working on Desktop.";
pub(super) const OPEN: &str = "Desktop is open. Choose Return to Hub in its start menu first.";
const DELETED: &str = "The files of Desktop are deleted.";

#[derive(Clone, Debug)]
pub(super) struct Work {
    /// It tells this work from an earlier one.
    ticket: u64,
    pub(super) job: Job,
    has_begun: bool,
    percent: Option<u8>,
}

/// What a person hears at the end. A check and a repair have their pages for it.
fn result(job: Job, outcome: Option<Outcome>) -> &'static str {
    match (job, outcome) {
        (_, Some(Outcome::Installed)) => "Desktop is installed. Open it in Lumo Hub.",
        (_, Some(Outcome::SameVersion)) => "This version of Desktop is already installed.",
        (_, Some(Outcome::NoDrive)) => "Put a USB drive with lumo-desktop.bin into the TV.",
        (_, Some(Outcome::NoFile)) => "The USB drive has no file lumo-desktop.bin.",
        (_, Some(Outcome::NotOwners)) => {
            "lumo-desktop.bin is damaged or not signed for this TV. Nothing was changed."
        }
        (_, Some(Outcome::OtherVersion)) => {
            "lumo-desktop.bin is for another version of Lumo TV. Nothing was changed."
        }
        (_, Some(Outcome::NoSpace)) => words(Why::NoSpace),
        (_, Some(Outcome::DriveFailed)) => "The USB drive can’t be read. Nothing was changed.",
        (Job::Remove, Some(Outcome::Gone)) => "Desktop is removed. Its files stay on the TV.",
        (Job::RemoveAll, Some(Outcome::Gone)) => "Desktop and its files are deleted.",
        (_, Some(Outcome::Gone)) => DELETED,
        (Job::Install, _) => "Desktop can’t be installed now. Restart the TV and try again.",
        _ => "Desktop can’t be deleted now. Restart the TV and try again.",
    }
}

impl Tv {
    /// Why no work on it can begin.
    pub(crate) fn desktop_obstacle(&self) -> Option<&'static str> {
        match &self.desktop.work {
            Some(_) => Some(BUSY),
            None => self.desktop.run.is_some().then_some(OPEN),
        }
    }

    /// What is going on, and how far it is.
    pub(crate) fn desktop_work(&self) -> Option<(Job, Option<u8>)> {
        let work = self.desktop.work.as_ref()?;
        Some((work.job, work.percent))
    }

    /// Somebody has chosen it on a page that says what happens. A check needs no question.
    pub(crate) fn begin_desktop_work(&mut self, job: Job) {
        if self.desktop_obstacle().is_some() {
            return;
        }
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        self.desktop.work = Some(Work {
            ticket: self.hub_ticket,
            job,
            has_begun: false,
            percent: None,
        });
        let is_in_hub = self.repair_step().is_some() || job == Job::Check;
        if let Some(visit) = self.hub.as_mut().filter(|_| is_in_hub) {
            visit.show_step(sheet::Step::Repair(Step::Working(job)));
        }
    }

    /// The page about a damaged file, while somebody has it open.
    pub(super) fn repair_step(&self) -> Option<Step> {
        match self.hub.as_ref()?.sheet.as_ref()?.step {
            sheet::Step::Repair(step) => Some(step),
            _ => None,
        }
    }

    /// Somebody wants to open the desktop. Whether they have to wait for this work.
    pub(super) fn wait_for_desktop_work(&mut self, now: Instant) -> bool {
        let Some(job) = self.desktop.work.as_ref().map(|work| work.job) else {
            return false;
        };
        match (job, &mut self.hub) {
            (Job::Check | Job::Repair | Job::DeleteFiles, Some(visit)) => {
                visit.show_step(sheet::Step::Repair(Step::Working(job)));
                self.hub_ticket = self.hub_ticket.wrapping_add(1);
            }
            _ => self.say(BUSY, now),
        }
        true
    }

    /// Work that nobody has begun yet. Ask only while no program of the desktop runs.
    pub fn desktop_job(&mut self) -> Option<(u64, Job)> {
        let work = self.desktop.work.as_mut()?;
        (!std::mem::replace(&mut work.has_begun, true)).then_some((work.ticket, work.job))
    }

    pub fn desktop_progress(&mut self, ticket: u64, percent: u8) {
        if let Some(work) = self.desktop.work.as_mut().filter(|w| w.ticket == ticket) {
            work.percent = Some(percent.min(100));
        }
    }

    /// The work is over. Without an outcome the program couldn't do it.
    pub fn desktop_done(&mut self, ticket: u64, outcome: Option<Outcome>, now: Instant) {
        let Some(work) = self.desktop.work.take_if(|work| work.ticket == ticket) else {
            return;
        };
        // The desktop's card can have come or gone. Whoever leaves an app or a page about a
        // damaged file sees that anyway.
        if let Some(visit) = &mut self.hub
            && visit.sheet.is_none()
            && !visit.has_app()
        {
            visit.card_keep();
            visit.read_web = true;
        }
        let is_seen = self.repair_step() == Some(Step::Working(work.job));
        match work.job {
            _ if is_seen => self.after_repair(work.job, outcome, now),
            // Somebody has left. The next opening says how it went.
            Job::Check | Job::Repair => {}
            job => self.say(result(job, outcome), now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Key;
    use super::super::tests::{draw, tv};
    use super::*;
    use crate::language::{Language, check, speak, tell};
    use lumo_line::desktop::Found;

    const JOBS: [Job; 4] = [Job::Install, Job::Remove, Job::DeleteFiles, Job::RemoveAll];

    fn notice(tv: &Tv) -> &str {
        &tv.notice.as_ref().unwrap().0
    }

    #[test]
    fn one_job_at_a_time_and_none_while_the_desktop_is_open() {
        let now = Instant::now();
        let mut tv = tv(now);
        tv.begin_desktop_work(Job::Install);
        tv.begin_desktop_work(Job::RemoveAll);
        let (ticket, job) = tv.desktop_job().unwrap();
        assert_eq!(job, Job::Install);
        assert_eq!(tv.desktop_job(), None, "only once");
        tv.desktop_progress(ticket.wrapping_sub(1), 9);
        assert_eq!(tv.desktop_work(), Some((Job::Install, None)));
        tv.desktop_progress(ticket, 42);
        assert_eq!(tv.desktop_work(), Some((Job::Install, Some(42))));

        // The card doesn't open what is not whole yet.
        tv.act_in_hub(Key::Ok, false, now);
        assert_eq!(tv.desktop_wish(), None);
        assert_eq!(notice(&tv), BUSY);
        tv.desktop_done(ticket.wrapping_sub(1), None, now);
        assert!(tv.desktop_work().is_some(), "an old answer");
        tv.desktop_done(ticket, Some(Outcome::Installed), now);
        assert_eq!(notice(&tv), "Desktop is installed. Open it in Lumo Hub.");

        draw(&mut tv);
        tv.act_in_hub(Key::Ok, false, now);
        assert!(tv.desktop_wish().is_some());
        assert_eq!(tv.desktop_obstacle(), Some(OPEN));
        for job in JOBS {
            tv.begin_desktop_work(job);
            assert_eq!(tv.desktop_job(), None);
        }
    }

    #[test]
    fn whoever_opens_it_while_its_files_go_sees_that() {
        let now = Instant::now();
        let mut tv = tv(now);
        tv.begin_desktop_work(Job::DeleteFiles);
        let (ticket, _) = tv.desktop_job().unwrap();
        assert_eq!(tv.repair_step(), None, "it began in the menu");
        tv.act_in_hub(Key::Ok, false, now);
        assert_eq!(tv.repair_step(), Some(Step::Working(Job::DeleteFiles)));
        tv.desktop_done(ticket, Some(Outcome::Gone), now);
        assert!(tv.desktop_wish().unwrap().is_visible);
        assert_eq!(notice(&tv), DELETED);
    }

    #[test]
    fn the_card_goes_with_the_desktop() {
        let now = Instant::now();
        let mut tv = tv(now);
        tv.begin_desktop_work(Job::Remove);
        let (ticket, _) = tv.desktop_job().unwrap();
        tv.desktop_found(Found {
            has_program: true,
            is_installed: false,
            has_files: true,
        });
        tv.desktop_done(ticket, Some(Outcome::Gone), now);
        assert!(tv.needs_web_offers());
        tv.web_offers(Some(&[]));
        let rows = &tv.hub.as_ref().unwrap().page.rows;
        assert!(rows.iter().all(|row| row.id != lumo_line::desktop::CARD));
    }

    #[test]
    fn every_end_has_words_in_all_languages() {
        let mut words = vec![BUSY, OPEN];
        for job in JOBS {
            let outcomes = Outcome::ALL.into_iter().map(Some).chain([None]);
            words.extend(outcomes.map(|outcome| result(job, outcome)));
        }
        for text in words {
            speak(Language::Spanish, || tell(text));
            speak(Language::French, || tell(text));
        }
        assert_eq!(check::missing(), Vec::<String>::new());
    }
}
