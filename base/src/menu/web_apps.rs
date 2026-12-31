// SPDX-License-Identifier: GPL-2.0-or-later
//! The pages about web apps: installing one from a USB drive, and what an installed one is
//! and may do. They are there as soon as the TV has Web Engine.
//!
//! Before anybody can install an app, its page says who made it, which version it is, how
//! large it is, which website it shows and what it may reach. `tv/hub/packages.rs` keeps all that and the work, which
//! goes on when the menu closes. Removing an app also deletes its sign-in, so that needs the
//! PIN if there is one.
use super::{Entry, Menu, Place, Tv};
use crate::language::{say, tell};
use crate::tv::locks::Goal;
use crate::tv::{Job, Package, Reach};
use crate::view::Value;
use lumo_line::web::NAME;
use std::borrow::Cow;
use std::time::Instant;

/// An installed app has a number, see `Job`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Sheet {
    Main,
    /// What the USB drive has.
    Offer,
    App(usize),
    /// The question.
    Remove(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    /// Only to read, while it goes on.
    Working(Job),
    /// Look at the drive, perhaps for a new version of the app on this page.
    Look {
        is_update: bool,
    },
    /// The same on the page about the drive.
    Again,
    Do(Job),
    Ask(usize),
    /// Only to read, about an installed app or about the offer.
    Fact(Fact, Option<usize>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Fact {
    Publisher,
    Version,
    /// The version that the offer would replace.
    Before,
    Size,
    /// The website of a service.
    Opens,
    Reach,
    Experimental,
}

impl Sheet {
    pub(super) fn title(self, tv: &Tv) -> String {
        let named = |number| tv.package(number).map(|app| app.title.clone());
        match self {
            Self::Main => say(NAME).into(),
            Self::Offer => match tv.package_offer() {
                Some(Ok(app)) if tv.package_before().is_some() => {
                    tell(&format!("Update {}?", app.title))
                }
                Some(Ok(app)) => tell(&format!("Install {}?", app.title)),
                _ => say("Install From USB").into(),
            },
            Self::App(number) => named(number).unwrap_or_default(),
            Self::Remove(number) => tell(&format!("Remove {}?", named(number).unwrap_or_default())),
        }
    }

    /// What the row that leads there says.
    pub(super) fn summary(self, tv: &Tv) -> String {
        match self {
            Self::App(number) => match tv.package(number) {
                Some(app) if !app.is_on => say("Off").into(),
                Some(app) => app.version.clone().unwrap_or_default(),
                None => String::new(),
            },
            _ => String::new(),
        }
    }

    pub(super) fn entries(self, tv: &Tv) -> Vec<Entry> {
        let work = tv.package_work();
        let actions = match self {
            Self::Main => {
                let apps = tv.packages().into_iter();
                let mut rows: Vec<_> = apps
                    .map(|number| Entry::Open(Place::WebApps(Self::App(number))))
                    .collect();
                let look = Action::Look { is_update: false };
                rows.push(Entry::WebApps(work.map_or(look, Action::Working)));
                return rows;
            }
            Self::Offer => match tv.package_offer() {
                _ if work.is_some() => work.map(Action::Working).into_iter().collect(),
                Some(Ok(app)) => {
                    let mut rows = facts(app, None);
                    if tv.package_before().is_some() {
                        rows.insert(2, Action::Fact(Fact::Before, None));
                    }
                    let mut rows: Vec<_> = rows.into_iter().map(Entry::WebApps).collect();
                    rows.extend([Entry::Leave, Entry::WebApps(Action::Do(Job::Install))]);
                    return rows;
                }
                _ => vec![Action::Again],
            },
            Self::App(number) => match tv.package(number) {
                Some(app) => {
                    let switch = Action::Do(Job::Switch(number, !app.is_on));
                    let mut rows = vec![
                        Action::Look { is_update: true },
                        switch,
                        Action::Ask(number),
                    ];
                    rows.extend(facts(app, Some(number)));
                    rows
                }
                None => return vec![Entry::Leave],
            },
            Self::Remove(number) => {
                return vec![
                    Entry::Leave,
                    Entry::WebApps(Action::Do(Job::Remove(number))),
                ];
            }
        };
        actions.into_iter().map(Entry::WebApps).collect()
    }
}

fn facts(app: &Package, number: Option<usize>) -> Vec<Action> {
    let mut facts = vec![Fact::Publisher, Fact::Version, Fact::Size];
    facts.extend(app.opens.is_some().then_some(Fact::Opens));
    facts.push(Fact::Reach);
    facts.extend(app.is_experimental.then_some(Fact::Experimental));
    let fact = |fact| Action::Fact(fact, number);
    facts.into_iter().map(fact).collect()
}

/// A whole number that is never too small. A decimal sign would need a language.
fn size(bytes: u64) -> String {
    match bytes.div_ceil(1000) {
        kilo @ ..1000 => tell(&format!("{kilo} KB")),
        kilo => tell(&format!("{} MB", kilo.div_ceil(1000))),
    }
}

/// The name of a server without the rest of its address.
fn host(site: &str) -> &str {
    let rest = site.strip_prefix("https://").unwrap_or(site);
    rest.split('/').next().unwrap_or(rest)
}

impl Fact {
    fn row(self, app: &Package, before: Option<&Package>) -> (&'static str, String) {
        let version = |app: &Package| match &app.version {
            Some(version) => version.clone(),
            None => say("Unknown").into(),
        };
        match self {
            Self::Publisher => {
                let name = app.publisher.clone();
                ("Publisher", name.unwrap_or_else(|| say("Unknown").into()))
            }
            Self::Version => ("Version", version(app)),
            Self::Before => ("On This TV", before.map(version).unwrap_or_default()),
            Self::Size => ("Size", size(app.bytes)),
            Self::Opens => ("Opens", app.opens.clone().unwrap_or_default()),
            Self::Reach => {
                let value = match &app.reach {
                    Reach::Nothing => say("Nothing").into(),
                    Reach::Site(site) => host(site).into(),
                    Reach::Anything => say("Everything").into(),
                };
                ("May Reach", value)
            }
            Self::Experimental => ("Experimental", String::new()),
        }
    }

    fn help(self, app: &Package) -> Cow<'static, str> {
        let help = match (self, &app.reach) {
            (Self::Publisher, _) => {
                "The name in the package. The owner of this TV has signed the package."
            }
            (Self::Version, _) => "The version of the app, as its publisher counts.",
            (Self::Before, _) => "The version that this one replaces.",
            (Self::Size, _) => "The storage that the app needs on the TV.",
            (Self::Opens, _) => {
                "The website that the app shows. It comes from the Internet at each visit and is not \
                 in the package."
            }
            (Self::Reach, Reach::Nothing) => {
                "The app works offline. It reaches neither the Internet nor your home network."
            }
            (Self::Reach, Reach::Anything) => {
                "The app may reach the Internet and all devices in your home network."
            }
            (Self::Reach, Reach::Site(site)) => {
                return format!("The app may only reach {}.", host(site)).into();
            }
            (Self::Experimental, _) => {
                "Nobody has used this app on a TV for long. Some of it may not work."
            }
        };
        help.into()
    }
}

/// The app that a fact is about.
fn subject(number: Option<usize>, tv: &Tv) -> Option<&Package> {
    match number {
        Some(number) => tv.package(number),
        None => tv.package_offer()?.as_ref().ok(),
    }
}

impl Action {
    pub(super) fn row(self, tv: &Tv) -> (String, Value) {
        let title = match self {
            Self::Working(job) => {
                let title = match job {
                    Job::Look => "Reading the USB Drive",
                    Job::Install => "Installing",
                    Job::Switch(..) => "Changing",
                    Job::Remove(_) => "Removing",
                };
                return (say(title).into(), Value::Fact(String::new()));
            }
            Self::Fact(fact, number) => {
                let Some(app) = subject(number, tv) else {
                    return (String::new(), Value::Fact(String::new()));
                };
                let (title, value) = fact.row(app, tv.package_before());
                return (say(title).into(), Value::Fact(value));
            }
            Self::Ask(_) => return (say("Remove").into(), Value::Page(String::new())),
            Self::Look { is_update: true } => "Update From USB",
            Self::Look { is_update: false } => "Install From USB",
            Self::Again => "Try Again",
            Self::Do(Job::Install) if tv.package_before().is_some() => "Update",
            Self::Do(Job::Install | Job::Look) => "Install",
            Self::Do(Job::Switch(_, true)) => "Turn On",
            Self::Do(Job::Switch(_, false)) => "Turn Off",
            Self::Do(Job::Remove(_)) => "Remove",
        };
        (say(title).into(), Value::Action)
    }

    pub(super) fn obstacle(self, tv: &Tv) -> Option<&'static str> {
        match self {
            Self::Working(_) | Self::Fact(..) => None,
            Self::Look { .. } | Self::Again => tv.package_obstacle(Job::Look),
            Self::Ask(number) => tv.package_obstacle(Job::Remove(number)),
            Self::Do(job) => tv.package_obstacle(job),
        }
    }

    pub(super) fn help(self, tv: &Tv) -> Cow<'static, str> {
        let help = match self {
            Self::Working(Job::Look | Job::Install) => {
                "Leave the USB drive in the TV. You can leave this page."
            }
            Self::Working(_) => "Leave the TV plugged in. You can leave this page.",
            Self::Fact(fact, number) => {
                return subject(number, tv).map_or("".into(), |app| fact.help(app));
            }
            Self::Look { .. } => {
                "Needs a USB drive with lumo-app.bin, signed for this TV. First you see what it is."
            }
            Self::Again => match tv.package_offer() {
                Some(Err(why)) => why,
                _ => "Reads the USB drive again.",
            },
            Self::Do(Job::Install) if tv.package_before().is_some() => {
                "Replaces the version on this TV. A sign-in for the same server stays."
            }
            Self::Do(Job::Install | Job::Look) => {
                "Installs the app on this TV. You find it in Lumo Hub."
            }
            Self::Do(Job::Switch(_, true)) => "Brings the app back into Lumo Hub.",
            Self::Do(Job::Switch(_, false)) => {
                "Takes the app out of Lumo Hub. It stays installed, with its sign-in."
            }
            Self::Ask(_) | Self::Do(Job::Remove(_)) => {
                "Deletes the app and its sign-in on this TV. You can install it again from a USB \
                 drive."
            }
        };
        help.into()
    }

    pub(super) fn choose(self, menu: &mut Menu, tv: &mut Tv, now: Instant) {
        match self {
            Self::Working(_) | Self::Fact(..) => {}
            Self::Look { .. } => {
                tv.begin_package_work(Job::Look);
                menu.show(Place::WebApps(Sheet::Offer), tv, now);
            }
            Self::Again => tv.begin_package_work(Job::Look),
            Self::Ask(number) => menu.show(Place::WebApps(Sheet::Remove(number)), tv, now),
            Self::Do(Job::Remove(number)) if tv.has_pin() => {
                menu.ask_for_pin(Goal::RemoveWebApp(number), tv, now);
            }
            Self::Do(job) => {
                menu.leave_web_app(job);
                tv.begin_package_work(job);
            }
        }
    }
}

impl Menu {
    /// Somebody has agreed, so the page with all apps says how it goes.
    pub(super) fn leave_web_app(&mut self, job: Job) {
        let is_over = |place: Place| match place {
            Place::WebApps(Sheet::Offer) => job == Job::Install,
            Place::WebApps(Sheet::App(number) | Sheet::Remove(number)) => {
                job == Job::Remove(number) || job == Job::Install
            }
            _ => false,
        };
        while self.pages.pop_if(|(place, _)| is_over(*place)).is_some() {}
        // The row that led here can be gone, and the first one always works.
        if let Some((Place::WebApps(Sheet::Main), focus)) = self.pages.last_mut() {
            *focus = Some(0);
        }
    }
}
