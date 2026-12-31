// SPDX-License-Identifier: GPL-2.0-or-later
//! Web apps as the menu sees them: what is installed, what a USB drive offers, and the work
//! on them. `menu/web_apps.rs` has the pages.
//!
//! This state owns no process. `web/work.rs` beside `main.rs` runs `lumo-web`, which checks
//! and writes everything, and reports with `packages_found` and `package_done`. There is one
//! `Job` at a time. It belongs to the TV and not to the page that began it, so everybody can
//! leave the menu.
//!
//! An offer names one package by its digest. `lumo-web` installs only that one, so nobody
//! gets another app than the one that they have read about.
use super::Tv;
use lumo_line::desktop::Outcome;
use lumo_line::web::{LIMIT, approved_site, service_host, valid_id, valid_title, valid_version};
use std::time::Instant;

const BUSY: &str = "Lumo is still working on a web app.";
const OPEN: &str = "A web app is open. Close it first.";
const FULL: &str = "There is only room for eight web apps. Remove one first.";
const SAME: &str = "The version on the USB drive is already installed.";
const FAILED: &str = "That did not work. Restart the TV and try again.";

/// What a person can read about an app, from the description in its package.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    pub id: String,
    pub title: String,
    pub digest: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub is_experimental: bool,
    pub bytes: u64,
    pub reach: Reach,
    /// The host of the website that it shows, if it is for a service.
    pub opens: Option<String>,
    /// These two are only for an installed one.
    pub is_on: bool,
    pub has_login: bool,
}

/// Which addresses it may reach.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Reach {
    #[default]
    Nothing,
    /// Only the server that is in its package.
    Site(String),
    Anything,
}

impl Package {
    /// From the first line of a package. `lumo-web` has checked it before.
    pub fn read(digest: &str, description: &[u8]) -> Option<Self> {
        let about: serde_json::Value = serde_json::from_slice(description).ok()?;
        let text = |name: &str| about[name].as_str();
        let id = text("id").filter(|id| valid_id(id))?;
        let site = text("remember").filter(|site| approved_site(id, site));
        let files = about["files"].as_array()?.iter();
        let title = |name: &&str| valid_title(name);
        Some(Self {
            id: id.into(),
            title: text("title").filter(title)?.into(),
            digest: digest.into(),
            publisher: text("publisher").filter(title).map(Into::into),
            version: text("version").filter(|v| valid_version(v)).map(Into::into),
            is_experimental: about["experimental"] == true,
            bytes: files.filter_map(|file| file[1].as_u64()).sum(),
            reach: match (about["online"] == true, site) {
                (false, _) => Reach::Nothing,
                (true, Some(site)) => Reach::Site(site.into()),
                (true, None) => Reach::Anything,
            },
            opens: text("opens").and_then(service_host).map(Into::into),
            ..Self::default()
        })
    }
}

/// An app has the number that its ID got first. It stays the same while the TV is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Job {
    /// Read what the USB drive has.
    Look,
    /// Install what the last look has found.
    Install,
    Switch(usize, bool),
    Remove(usize),
}

#[derive(Clone, Debug, Default)]
pub(in crate::tv) struct Packages {
    /// None without Web Engine.
    installed: Option<Vec<Package>>,
    ids: Vec<String>,
    offer: Option<Result<Package, &'static str>>,
    work: Option<Work>,
}

#[derive(Clone, Debug)]
struct Work {
    ticket: u64,
    job: Job,
    /// Whom the job is for.
    title: String,
    has_begun: bool,
}

/// How `lumo-web` has ended.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// With what it has printed.
    Good(String),
    Because(Outcome),
    Failed,
}

fn reason(job: Job, end: &End) -> &'static str {
    match (job, end) {
        (_, End::Because(Outcome::SameVersion)) => SAME,
        (_, End::Because(Outcome::NoDrive)) => "Put a USB drive with lumo-app.bin into the TV.",
        (Job::Look, End::Because(Outcome::NoFile)) => "The USB drive has no file lumo-app.bin.",
        (_, End::Because(Outcome::NoFile)) => {
            "This app is no longer on the USB drive. Nothing was changed."
        }
        (_, End::Because(Outcome::NotOwners)) => {
            "lumo-app.bin is damaged or not signed for this TV. Nothing was changed."
        }
        (_, End::Because(Outcome::OtherVersion)) => {
            "lumo-app.bin is for another version of Lumo TV. Nothing was changed."
        }
        (_, End::Because(Outcome::NoSpace)) => "Web apps need more free storage on the TV.",
        (_, End::Because(Outcome::DriveFailed)) => {
            "The USB drive can’t be read. Nothing was changed."
        }
        _ => FAILED,
    }
}

impl Tv {
    /// The local inventory, or None without Web Engine.
    pub fn packages_found(&mut self, installed: Option<Vec<Package>>) {
        for package in installed.iter().flatten() {
            if !self.packages.ids.contains(&package.id) {
                self.packages.ids.push(package.id.clone());
            }
        }
        self.packages.installed = installed;
    }

    pub(crate) fn has_web_engine(&self) -> bool {
        self.packages.installed.is_some()
    }

    /// The numbers of all installed apps.
    pub(crate) fn packages(&self) -> Vec<usize> {
        let ids = &self.packages.ids;
        let number = |package: &Package| ids.iter().position(|id| *id == package.id);
        let installed = self.packages.installed.iter().flatten();
        installed.filter_map(number).collect()
    }

    pub(crate) fn package(&self, number: usize) -> Option<&Package> {
        self.package_of(self.packages.ids.get(number)?)
    }

    fn package_of(&self, id: &str) -> Option<&Package> {
        let mut installed = self.packages.installed.iter().flatten();
        installed.find(|package| package.id == id)
    }

    /// What the last look at a drive has found, or why it has found nothing.
    pub(crate) fn package_offer(&self) -> Option<&Result<Package, &'static str>> {
        self.packages.offer.as_ref()
    }

    /// The installed app that the offer would replace.
    pub(crate) fn package_before(&self) -> Option<&Package> {
        let offer = self.packages.offer.as_ref()?.as_ref().ok()?;
        self.package_of(&offer.id)
    }

    pub(crate) fn package_work(&self) -> Option<Job> {
        self.packages.work.as_ref().map(|work| work.job)
    }

    /// Why no work can begin.
    pub(crate) fn package_obstacle(&self, job: Job) -> Option<&'static str> {
        let count = self.packages.installed.as_ref().map_or(0, Vec::len);
        if self.packages.work.is_some() {
            Some(BUSY)
        } else if self.web_visit().is_some() {
            Some(OPEN)
        } else if job == Job::Install && self.package_before().is_none() && count >= LIMIT {
            Some(FULL)
        } else {
            None
        }
    }

    /// Somebody has chosen it on a page that says what happens.
    pub(crate) fn begin_package_work(&mut self, job: Job) {
        if self.package_obstacle(job).is_some() {
            return;
        }
        let title = match job {
            Job::Look => {
                self.packages.offer = None;
                Some(String::new())
            }
            Job::Install => match &self.packages.offer {
                Some(Ok(offer)) => Some(offer.title.clone()),
                _ => None,
            },
            Job::Switch(number, _) | Job::Remove(number) => {
                self.package(number).map(|package| package.title.clone())
            }
        };
        let Some(title) = title else { return };
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        self.packages.work = Some(Work {
            ticket: self.hub_ticket,
            job,
            title,
            has_begun: false,
        });
    }

    /// What `lumo-web` has to do, once for each job.
    pub fn package_job(&mut self) -> Option<(u64, Vec<String>)> {
        let work = self.packages.work.as_mut()?;
        if std::mem::replace(&mut work.has_begun, true) {
            return None;
        }
        let id = |number: usize| self.packages.ids[number].clone();
        let words = match (work.job, &self.packages.offer) {
            (Job::Look, _) => vec!["usb-look".into()],
            (Job::Install, Some(Ok(offer))) => vec!["usb-install".into(), offer.digest.clone()],
            (Job::Install, _) => vec!["usb-install".into()],
            (Job::Switch(number, true), _) => vec!["enable".into(), id(number)],
            (Job::Switch(number, false), _) => vec!["disable".into(), id(number)],
            (Job::Remove(number), _) => vec!["remove".into(), id(number)],
        };
        Some((work.ticket, words))
    }

    /// The work is over. `packages_found` comes first.
    pub fn package_done(&mut self, ticket: u64, end: &End, now: Instant) {
        let Some(work) = self.packages.work.take_if(|work| work.ticket == ticket) else {
            return;
        };
        if work.job == Job::Look {
            let offer = match end {
                End::Good(text) => text
                    .split_once('\n')
                    .and_then(|(digest, about)| Package::read(digest, about.trim().as_bytes()))
                    .ok_or(FAILED),
                end => Err(reason(work.job, end)),
            };
            let is_same = |offer: &Package| {
                let before = self.package_of(&offer.id);
                before.is_some_and(|before| before.digest == offer.digest)
            };
            self.packages.offer = Some(match offer {
                Ok(offer) if is_same(&offer) => Err(SAME),
                offer => offer,
            });
            return;
        }
        // Its card can have come or gone. Whoever leaves an app sees that anyway.
        if let Some(visit) = &mut self.hub
            && visit.sheet.is_none()
            && !visit.has_app()
        {
            visit.card_keep();
            visit.read_web = true;
        }
        let title = &work.title;
        match (work.job, end) {
            (Job::Install, End::Because(Outcome::Installed)) => {
                self.packages.offer = None;
                let text = format!("{title} is installed. Open it in Lumo Hub.");
                self.say(&text, now);
            }
            (Job::Remove(_), End::Good(_)) => self.say(&format!("{title} is removed."), now),
            (Job::Switch(..), End::Good(_)) => {}
            (job, end) => self.say(reason(job, end), now),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::language::{Language, check, speak, tell};

    /// The description of an app, as it is in a package.
    pub(crate) fn about(id: &str, version: &str, more: &str) -> String {
        format!(
            r#"{{"format":1,"id":"{id}","title":"Weather","publisher":"Somebody","version":"{version}",{more}"files":[["index.html",1500000,false,"00"],["a.js",1,false,"00"]]}}"#
        )
    }

    pub(crate) fn package(id: &str, version: &str) -> Package {
        let about = about(id, version, "");
        Package {
            is_on: true,
            ..Package::read(version, about.as_bytes()).unwrap()
        }
    }

    #[test]
    fn a_description_says_what_the_app_may_reach() {
        let read = |id: &str, more: &str| Package::read("d", about(id, "1", more).as_bytes());
        let app = read("weather", "").unwrap();
        assert_eq!((app.bytes, app.reach), (1_500_001, Reach::Nothing));
        let app = read("weather", r#""online":true,"experimental":true,"#).unwrap();
        assert_eq!((app.is_experimental, app.reach), (true, Reach::Anything));
        let site = r#""online":true,"remember":"https://home.example.test","#;
        let home = Reach::Site("https://home.example.test".into());
        assert_eq!(read("litefin", site).unwrap().reach, home);
        let service = r#""online":true,"opens":"https://tv.example.test/live","#;
        let app = read("weather", service).unwrap();
        assert_eq!(app.opens.as_deref(), Some("tv.example.test"));
        assert_eq!(app.reach, Reach::Anything);
        assert_eq!(read("Not An ID", ""), None);
        assert_eq!(Package::read("d", b"nonsense"), None);
    }

    #[test]
    fn every_end_has_words_in_all_languages() {
        let mut words = vec![BUSY.to_owned(), OPEN.into(), FULL.into()];
        for job in [Job::Look, Job::Install] {
            let ends = Outcome::ALL.map(End::Because).into_iter();
            words.extend(ends.map(|end| reason(job, &end).to_owned()));
        }
        words.push("Weather is installed. Open it in Lumo Hub.".into());
        words.push("Weather is removed.".into());
        for language in [Language::Spanish, Language::French] {
            speak(language, || words.iter().for_each(|text| drop(tell(text))));
        }
        assert_eq!(check::missing(), Vec::<String>::new());
    }
}
