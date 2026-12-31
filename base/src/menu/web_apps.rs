// SPDX-License-Identifier: GPL-2.0-or-later
//! The pages about web apps: installing one from the Internet or a USB drive, and what an
//! installed one is and may do. They are there as soon as the TV has Web Engine.
//!
//! The TV asks for the list from the Internet only when somebody opens its page or Hub's App
//! Store. While the list has nothing for this TV, no row leads to it. Before anybody can install
//! an app, its page says who made it, which version it is, how large it is, which website it
//! shows, what it may reach, and its license and source if it has them. `tv/hub/packages.rs`
//! keeps all that and the work, which goes on when the menu closes. Removing an app also deletes
//! its sign-in, so that needs the PIN if there is one.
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
    /// The list from the Internet.
    Online,
    /// What the USB drive has, or an app of the list.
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
    /// Open the list, perhaps for a new version of the app on this page.
    Browse {
        is_update: bool,
    },
    /// Ask for the list again.
    List,
    /// An app of the list.
    Listed(usize),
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
    License,
    Source,
    Experimental,
}

/// What the list says about an app.
#[derive(Clone, Copy, PartialEq)]
enum Status {
    New,
    Update,
    Installed,
}

impl Status {
    /// The same version counts as the same app. The owner can have made a package of it with
    /// an address of their own, and that one isn't out of date.
    fn of(app: &Package, tv: &Tv) -> Self {
        match tv.package_like(app) {
            None => Self::New,
            Some(before) if before.version == app.version => Self::Installed,
            Some(_) => Self::Update,
        }
    }
}

impl Sheet {
    pub(super) fn title(self, tv: &Tv) -> String {
        let named = |number| tv.package(number).map(|app| app.title.clone());
        match self {
            Self::Main => say(NAME).into(),
            Self::Online => say("Install From the Internet").into(),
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
                rows.extend(match work {
                    Some(job) => vec![Entry::WebApps(Action::Working(job))],
                    None => {
                        let browse = Action::Browse { is_update: false };
                        let browse = (!tv.online_packages().is_empty()).then_some(browse);
                        let ways = browse
                            .into_iter()
                            .chain([Action::Look { is_update: false }]);
                        ways.map(Entry::WebApps).collect()
                    }
                });
                return rows;
            }
            Self::Online => match tv.package_list() {
                _ if work.is_some() => work.map(Action::Working).into_iter().collect(),
                Some(Ok(())) if !tv.online_packages().is_empty() => {
                    let apps = 0..tv.online_packages().len();
                    apps.map(Action::Listed).collect()
                }
                _ => vec![Action::List],
            },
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
                    let is_online = tv.online_packages().iter().any(|other| other.id == app.id);
                    let browse = is_online.then_some(Action::Browse { is_update: true });
                    let mut rows: Vec<_> = browse.into_iter().collect();
                    rows.extend([
                        Action::Look { is_update: true },
                        switch,
                        Action::Ask(number),
                    ]);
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
    facts.extend(app.license.is_some().then_some(Fact::License));
    facts.extend(app.source.is_some().then_some(Fact::Source));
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
                    Reach::Internet => say("Internet").into(),
                    Reach::Anything => say("Everything").into(),
                };
                ("May Reach", value)
            }
            Self::License => ("License", app.license.clone().unwrap_or_default()),
            Self::Source => {
                let source = app.source.as_deref().map(host);
                ("Source", source.unwrap_or_default().into())
            }
            Self::Experimental => ("Experimental", String::new()),
        }
    }

    fn help(self, app: &Package) -> Cow<'static, str> {
        let help = match (self, &app.reach) {
            (Self::Publisher, _) => "Who made the app, as its package says.",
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
            (Self::Reach, Reach::Internet) => {
                "The app may reach the Internet, but no device in your home network."
            }
            (Self::Reach, Reach::Anything) => {
                "The app may reach the Internet and all devices in your home network."
            }
            (Self::Reach, Reach::Site(site)) => {
                return format!("The app may only reach {}.", host(site)).into();
            }
            (Self::License, _) => {
                "Under this license its publisher lets everybody use and pass on the app. The text is \
                 in the package."
            }
            (Self::Source, _) => {
                let source = app.source.as_deref().unwrap_or_default();
                return format!("Its source is at {source}").into();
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

/// Whether the offer replaces an app with a sign-in that is for another server, or that the
/// offer wouldn't keep at all.
fn loses_login(tv: &Tv) -> bool {
    let offer = tv.package_offer().and_then(|offer| offer.as_ref().ok());
    let before = tv.package_before().filter(|before| before.has_login);
    before.is_some_and(|before| offer.is_some_and(|offer| offer.reach != before.reach))
}

impl Action {
    pub(super) fn row(self, tv: &Tv) -> (String, Value) {
        let title = match self {
            Self::Working(job) => {
                let title = match job {
                    Job::Look => "Reading the USB Drive",
                    Job::List => "Getting the List",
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
            Self::Listed(at) => {
                let Some(app) = tv.online_packages().get(at) else {
                    return (String::new(), Value::Fact(String::new()));
                };
                let note = match Status::of(app, tv) {
                    Status::New => app.version.clone().unwrap_or_default(),
                    Status::Update => say("Update").into(),
                    Status::Installed => say("Installed").into(),
                };
                return (app.title.clone(), Value::Page(note));
            }
            Self::Browse { is_update: true } => "Update From the Internet",
            Self::Browse { is_update: false } => "Install From the Internet",
            Self::Look { is_update: true } => "Update From USB",
            Self::Look { is_update: false } => "Install From USB",
            Self::Again | Self::List => "Try Again",
            Self::Do(Job::Install) if tv.package_before().is_some() => "Update",
            Self::Do(Job::Install | Job::Look | Job::List) => "Install",
            Self::Do(Job::Switch(_, true)) => "Turn On",
            Self::Do(Job::Switch(_, false)) => "Turn Off",
            Self::Do(Job::Remove(_)) => "Remove",
        };
        (say(title).into(), Value::Action)
    }

    pub(super) fn obstacle(self, tv: &Tv) -> Option<&'static str> {
        match self {
            Self::Working(_) | Self::Fact(..) | Self::Listed(_) => None,
            Self::Browse { .. } | Self::List => tv.package_obstacle(Job::List),
            Self::Look { .. } | Self::Again => tv.package_obstacle(Job::Look),
            Self::Ask(number) => tv.package_obstacle(Job::Remove(number)),
            Self::Do(job) => tv.package_obstacle(job),
        }
    }

    pub(super) fn help(self, tv: &Tv) -> Cow<'static, str> {
        let help = match self {
            Self::Working(Job::List) => "Leave the TV plugged in. You can leave this page.",
            Self::Working(Job::Look | Job::Install) if !tv.package_is_online() => {
                "Leave the USB drive in the TV. You can leave this page."
            }
            Self::Working(_) => "Leave the TV plugged in. You can leave this page.",
            Self::Fact(fact, number) => {
                return subject(number, tv).map_or("".into(), |app| fact.help(app));
            }
            Self::Look { .. } => {
                "Needs a USB drive with lumo-app.bin, signed for this TV. First you see what it is."
            }
            Self::Browse { .. } => {
                "Shows the apps that Lumo TV offers. The TV asks for the list now and says nothing \
                 about itself."
            }
            Self::List => match tv.package_list() {
                Some(Err(why)) => why,
                Some(Ok(())) => "There are no web apps for this TV at the moment.",
                None => "Asks for the list again.",
            },
            Self::Listed(at) => match tv.online_packages().get(at).map(|app| Status::of(app, tv)) {
                Some(Status::Installed) => "This version is already installed.",
                Some(Status::Update) => "There is another version of this app.",
                _ => "First you see who made the app and what it may reach.",
            },
            Self::Again => match tv.package_offer() {
                Some(Err(why)) => why,
                _ => "Reads the USB drive again.",
            },
            Self::Do(Job::Install) if loses_login(tv) => {
                "Replaces the version on this TV and deletes its sign-in."
            }
            Self::Do(Job::Install) if tv.package_before().is_some() => {
                "Replaces the version on this TV. A sign-in for the same server stays."
            }
            Self::Do(Job::Install | Job::Look | Job::List) => {
                "Installs the app on this TV. You find it in Lumo Hub."
            }
            Self::Do(Job::Switch(_, true)) => "Brings the app back into Lumo Hub.",
            Self::Do(Job::Switch(_, false)) => {
                "Takes the app out of Lumo Hub. It stays installed, with its sign-in."
            }
            Self::Ask(_) | Self::Do(Job::Remove(_)) => {
                "Deletes the app and its sign-in on this TV. You can install it again."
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
            Self::Browse { .. } => {
                tv.begin_package_work(Job::List);
                menu.show(Place::WebApps(Sheet::Online), tv, now);
            }
            Self::List => tv.begin_package_work(Job::List),
            Self::Listed(at) => {
                tv.offer_package(at);
                menu.show(Place::WebApps(Sheet::Offer), tv, now);
            }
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
    /// Show the list from the Internet, because somebody has chosen it in Hub's App Store. Back
    /// goes through the pages that lead there.
    pub fn online_apps(tv: &mut Tv, now: Instant) -> Self {
        let main = Place::WebApps(Sheet::Main);
        let mut menu = Self::open(now);
        menu.pages = [
            (Place::Main, Place::System),
            (Place::System, Place::Apps),
            (Place::Apps, main),
        ]
        .map(|(place, next)| {
            let mut rows = place.entries(tv).into_iter();
            (place, rows.position(|row| row == Entry::Open(next)))
        })
        .to_vec();
        menu.pages.push((main, Some(tv.packages().len())));
        // Opening the store has just asked for the list. Another try is for a failure.
        if tv.package_list() != Some(Ok(())) {
            tv.begin_package_work(Job::List);
        }
        menu.show(Place::WebApps(Sheet::Online), tv, now);
        menu
    }

    /// Somebody has agreed, so the page with all apps says how it goes.
    pub(super) fn leave_web_app(&mut self, job: Job) {
        let is_over = |place: Place| match place {
            Place::WebApps(Sheet::Offer | Sheet::Online) => job == Job::Install,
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
