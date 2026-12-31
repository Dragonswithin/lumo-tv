// SPDX-License-Identifier: GPL-2.0-or-later
//! Web apps as the menu sees them: what is installed, what the Internet and a USB drive offer,
//! and the work on them. `menu/web_apps.rs` has the pages.
//!
//! This state owns no process. `web/work.rs` beside `main.rs` runs `lumo-web`, which checks
//! and writes everything, and reports with `packages_found` and `package_done`. There is one
//! `Job` at a time. It belongs to the TV and not to the page that began it, so everybody can
//! leave the menu.
//!
//! An offer names one package by its digest. `lumo-web` installs only that one, so nobody
//! gets another app than the one that they have read about. The list from the Internet is only
//! read when somebody opens Hub's App Store or the page with the list (`Job::List`). `online` has
//! the last good one, also from before a restart. While it is empty, no page mentions it.
use super::Tv;
use lumo_line::desktop::Outcome;
use lumo_line::web::{LIMIT, approved_site, service_host, valid_id, valid_title, valid_version};
use std::time::Instant;

const BUSY: &str = "Lumo is still working on a web app.";
const OPEN: &str = "A web app is open. Close it first.";
const FULL: &str = "There is only room for eight web apps. Remove one first.";
const SAME: &str = "The version on the USB drive is already installed.";
const NO_CHANGE: &str = "This version is already installed.";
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
    /// The short name of its license, and the address of its source.
    pub license: Option<String>,
    pub source: Option<String>,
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
    /// Public addresses, but nothing at home, because it `opens` a website.
    Internet,
    Anything,
}

impl Package {
    /// From the first line of a package, or from the list, which has `bytes` instead of the files.
    /// `lumo-web` has checked it before.
    pub fn read(digest: &str, description: &[u8]) -> Option<Self> {
        let about: serde_json::Value = serde_json::from_slice(description).ok()?;
        let text = |name: &str| about[name].as_str();
        let id = text("id").filter(|id| valid_id(id))?;
        let site = text("remember").filter(|site| approved_site(id, site));
        let files = about["files"].as_array();
        let size = files.map(|files| files.iter().filter_map(|file| file[1].as_u64()).sum());
        let title = |name: &&str| valid_title(name);
        Some(Self {
            id: id.into(),
            title: text("title").filter(title)?.into(),
            digest: digest.into(),
            publisher: text("publisher").filter(title).map(Into::into),
            version: text("version").filter(|v| valid_version(v)).map(Into::into),
            is_experimental: about["experimental"] == true,
            bytes: about["bytes"].as_u64().or(size)?,
            reach: match (about["online"] == true, site) {
                (true, _) if !about["opens"].is_null() => Reach::Internet,
                (false, _) => Reach::Nothing,
                (true, Some(site)) => Reach::Site(site.into()),
                (true, None) => Reach::Anything,
            },
            opens: text("opens").and_then(service_host).map(Into::into),
            license: text("license").filter(title).map(Into::into),
            source: text("source")
                .filter(|site| service_host(site).is_some())
                .map(Into::into),
            ..Self::default()
        })
    }
}

/// An app has the number that its ID got first. It stays the same while the TV is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Job {
    /// Read what the USB drive has.
    Look,
    /// Get the list from the Internet.
    List,
    /// Install the offer: what the last look has found, or what somebody has chosen in the list.
    Install,
    Switch(usize, bool),
    Remove(usize),
}

#[derive(Clone, Debug, Default)]
pub(in crate::tv) struct Packages {
    /// None without Web Engine.
    installed: Option<Vec<Package>>,
    ids: Vec<String>,
    /// What the last good list has for this TV.
    online: Vec<Package>,
    /// How the last look at the list has ended.
    list: Option<Result<(), &'static str>>,
    offer: Option<Result<Package, &'static str>>,
    /// Whether the offer is from the list.
    is_online: bool,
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

/// Why nothing has come from the Internet.
fn reason_online(job: Job, end: &End) -> &'static str {
    match (job, end) {
        (_, End::Because(Outcome::SameVersion)) => NO_CHANGE,
        (_, End::Because(Outcome::NoDrive)) => {
            "Web apps from the Internet need Lumo Player, which is not on this TV."
        }
        (_, End::Because(Outcome::NoFile)) => {
            "This app is no longer in the list. Nothing was changed."
        }
        (Job::List, End::Because(Outcome::NotOwners)) => {
            "The list of apps is damaged, not signed by Lumo TV or older than the last one."
        }
        (_, End::Because(Outcome::NotOwners)) => {
            "This app is not the one from the list. Nothing was changed."
        }
        (_, End::Because(Outcome::OtherVersion)) => {
            "This needs another version of Lumo TV. Nothing was changed."
        }
        (_, End::Because(Outcome::DriveFailed)) => {
            "The apps can’t be reached. Check the Internet connection and try again."
        }
        _ => reason(job, end),
    }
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

    /// The list that the TV has kept, once after its start.
    pub fn packages_online(&mut self, kept: Vec<Package>) {
        self.packages.online = kept;
    }

    /// The apps of the last good list. Without Web Engine there are none.
    pub(crate) fn online_packages(&self) -> &[Package] {
        match self.has_web_engine() {
            true => &self.packages.online,
            false => &[],
        }
    }

    /// How the last look at the list has ended. None before the first, and while one goes on.
    pub(crate) fn package_list(&self) -> Option<Result<(), &'static str>> {
        self.packages.list
    }

    /// Somebody wants to read about this app of the list.
    pub(crate) fn offer_package(&mut self, at: usize) {
        if let Some(package) = self.packages.online.get(at) {
            self.packages.offer = Some(Ok(package.clone()));
            self.packages.is_online = true;
        }
    }

    pub(crate) fn package_is_online(&self) -> bool {
        self.packages.is_online
    }

    /// The offer: what the last look at a drive or the choice in the list has found, or why
    /// there is nothing.
    pub(crate) fn package_offer(&self) -> Option<&Result<Package, &'static str>> {
        self.packages.offer.as_ref()
    }

    /// The installed app that the offer would replace.
    pub(crate) fn package_before(&self) -> Option<&Package> {
        let offer = self.packages.offer.as_ref()?.as_ref().ok()?;
        self.package_like(offer)
    }

    /// The installed app with the same ID.
    pub(crate) fn package_like(&self, other: &Package) -> Option<&Package> {
        self.package_of(&other.id)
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
                (self.packages.offer, self.packages.is_online) = (None, false);
                Some(String::new())
            }
            Job::List => {
                self.packages.list = None;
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
            (Job::List, _) => vec!["net-look".into()],
            (Job::Install, offer) => {
                let word = match self.packages.is_online {
                    true => "net-install",
                    false => "usb-install",
                };
                let digest = offer.iter().flatten().map(|offer| offer.digest.clone());
                std::iter::once(word.into()).chain(digest).collect()
            }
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
        if work.job == Job::List {
            self.packages.list = Some(match end {
                End::Good(text) => {
                    let lines: Vec<_> = text.lines().collect();
                    let apps = lines.as_chunks().0.iter();
                    // An app that only a later version understands is left out.
                    let apps = apps.filter_map(|[sha, app]| Package::read(sha, app.as_bytes()));
                    self.packages.online = apps.collect();
                    Ok(())
                }
                end => Err(reason_online(work.job, end)),
            });
            self.show_web_apps();
            return;
        }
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
            (Job::Install, end) if self.packages.is_online => {
                self.say(reason_online(work.job, end), now);
            }
            (job, end) => self.say(reason(job, end), now),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::Visit;
    use super::*;
    use crate::guest::Reply;
    use crate::keys::Key;
    use crate::language::{Language, check, speak, tell};
    use crate::screen::scene;
    use crate::settings::{Settings, general::HUB};
    use lumo_line::page::{Order, Page, Row, Value};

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
        assert_eq!(app.reach, Reach::Internet);
        let open = r#""license":"MPL-2.0","source":"https://git.example.test/a/b","bytes":7,"#;
        let app = read("weather", open).unwrap();
        assert_eq!((app.license.as_deref(), app.bytes), (Some("MPL-2.0"), 7));
        assert_eq!(app.source.as_deref(), Some("https://git.example.test/a/b"));
        assert_eq!(read("Not An ID", ""), None);
        assert_eq!(Package::read("d", b"nonsense"), None);
    }

    /// Hub's App Store arrives after somebody has chosen it.
    fn in_store(kept: Vec<Package>) -> (Tv, Instant) {
        let now = Instant::now();
        let mut tv = Tv::new(Settings::default(), now);
        tv.packages_online(kept);
        tv.packages_found(Some(vec![]));
        tv.found(vec![&HUB]);
        tv.select_hub(now);
        let row = |id: &str, target: &str| {
            let (id, summary) = (target.into(), format!("{id} "));
            Row::new("scores", "Scores", Value::Page { id, summary })
        };
        tv.hub = Some(Box::new(Visit {
            name: "apps".into(),
            page: Page {
                title: "Local".into(),
                rows: vec![row("store", "store")],
                ..Page::default()
            },
            focus: Some(0),
            ..Default::default()
        }));
        tv.presented(&scene(&tv, false));
        tv.press(Key::Ok, now);
        tv.release();
        let ask = tv.ask_hub().unwrap();
        let Order::Page(address) = &ask.order else {
            panic!("a page was chosen")
        };
        let page = Page {
            title: "App Store".into(),
            rows: vec![row("scores", "details.scores")],
            ..Page::default()
        };
        let lines = Some(ask.order.answer(Ok(page.lines(address))));
        assert!(tv.hear_hub(&Reply { ask, lines }, now));
        (tv, now)
    }

    #[test]
    fn the_store_asks_once_and_mentions_web_apps_only_if_there_are_some() {
        let has_row = |tv: &Tv| {
            let visit = tv.hub.as_ref().unwrap();
            assert_eq!(visit.name, "store");
            visit.page.rows.iter().any(|row| row.title == "Web Apps")
        };
        let list = format!("abc\n{}\n", about("weather", "1", ""));
        for (kept, end, before, after) in [
            (vec![], End::Good(list), false, true),
            (vec![], End::Good(String::new()), false, false),
            (vec![], End::Because(Outcome::DriveFailed), false, false),
            (
                vec![package("rain", "1")],
                End::Good(String::new()),
                true,
                false,
            ),
            (
                vec![package("rain", "1")],
                End::Because(Outcome::DriveFailed),
                true,
                true,
            ),
        ] {
            let (mut tv, now) = in_store(kept);
            assert_eq!(has_row(&tv), before);
            let (ticket, words) = tv.package_job().unwrap();
            assert_eq!(words, ["net-look"]);
            tv.package_done(ticket, &end, now);
            assert_eq!(has_row(&tv), after);
            assert_eq!(tv.package_job(), None);
        }
    }

    #[test]
    fn every_end_has_words_in_all_languages() {
        let mut words = vec![BUSY.to_owned(), OPEN.into(), FULL.into()];
        for (job, why) in [
            (Job::Look, reason as fn(Job, &End) -> &'static str),
            (Job::Install, reason),
            (Job::List, reason_online),
            (Job::Install, reason_online),
        ] {
            let ends = Outcome::ALL.map(End::Because).into_iter();
            words.extend(ends.map(|end| why(job, &end).to_owned()));
        }
        words.push("Weather is installed. Open it in Lumo Hub.".into());
        words.push("Weather is removed.".into());
        for language in [Language::Spanish, Language::French] {
            speak(language, || words.iter().for_each(|text| drop(tell(text))));
        }
        assert_eq!(check::missing(), Vec::<String>::new());
    }
}
