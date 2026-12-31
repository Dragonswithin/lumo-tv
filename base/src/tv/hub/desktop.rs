// SPDX-License-Identifier: GPL-2.0-or-later
//! The optional desktop as the Hub sees it: its card, its picture and whether it is open,
//! paused or gone. This state owns no process. The TV's program carries out what
//! `Tv::desktop_wish` says and reports back, see `desktop.rs` beside `main.rs`.
//!
//! The desktop outlives a visit to the Hub. Whatever takes its picture off the screen, such
//! as Home, another input, Cast or standby, drops or hides that visit, and then the wish
//! says that nobody sees the desktop. So no way out needs a word about it. Its last picture
//! stays here for the return.
//!
//! `controls` decides which reports of a keyboard and a mouse the desktop gets. `sheet` has the
//! pages before it opens: `controls` that about a missing keyboard, `repair` those about a
//! damaged file. `internet` has the question for a page that needs the Internet. `work` keeps
//! what is done to the installed desktop, such as an update. `leave` closes it before the TV
//! turns off, and asks about unsaved work.
use super::{HUB, Input, Key, Row, Tv, Value};
use crate::language;
use crate::view::WebView;
use leave::Leave;
use lumo_line::desktop::{Access, CARD, Found, Job, NAME, Why};
use lumo_line::web::Frame;
use std::time::{Duration, Instant};

/// Where the card leads. The Hub's own process can't send a row with it, see `valid_page`.
pub(super) const LINK: &str = "tv.desktop";
const HELP: &str = "Files and a text editor";
const NO_BROWSER: &str = "The browser comes in a later version of Desktop.";
/// The desktop's own program gives up after 45 seconds and knows the reason. This is for a
/// program that hangs.
const LIMIT: Duration = Duration::from_secs(50);
/// How long a desktop that doesn't answer yet looks as if it did.
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Default)]
pub(in crate::tv) struct Desktop {
    found: Found,
    run: Option<Run>,
    work: Option<work::Work>,
    /// The TV wants to turn off or to start again.
    leaving: Option<leave::Leaving>,
    /// Somebody is on the way back to it, until then.
    wanted: Option<Instant>,
    /// A keyboard or a mouse is connected over USB.
    is_wired: bool,
    reports: controls::Reports,
}

/// One desktop from its opening to its end, over any number of pauses.
#[derive(Clone, Debug)]
struct Run {
    ticket: u64,
    /// Until the first picture.
    until: Option<Instant>,
    /// It has left the memory, so closing it takes longer.
    is_away: bool,
    /// It comes back from the storage. Its last picture stays until then, and later the page for
    /// opening shows that it can't answer yet.
    returns: Returns,
    picture: WebView,
    received: u32,
    /// A window with unsaved work has kept it from closing.
    is_unsaved: bool,
    /// A page needs the Internet, and nobody has seen the question yet.
    wants_internet: bool,
    /// Of the phones that type into it.
    visits: typing::Visits,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Returns {
    #[default]
    No,
    Until(Instant),
    Late,
}

/// What the desktop's program has to do now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Wish {
    /// Another number is another desktop.
    pub ticket: u64,
    /// Whether somebody sees it. Otherwise it has to pause.
    pub is_visible: bool,
    /// Whether it has the keyboard and the mouse. Otherwise no key may be down there.
    pub has_keys: bool,
    /// What its pages may reach, always the present answer.
    pub access: Access,
    /// It has to close, because the TV turns off or starts again.
    pub leave: Option<Leave>,
}

impl super::Visit {
    /// Whether an app fills the screen of the Hub and gets the keys.
    pub(super) fn has_app(&self) -> bool {
        self.web.is_some() || self.desktop
    }

    /// The row on the page of all apps, which also leads to its lock.
    pub(super) fn offer_desktop(&mut self, is_installed: bool) {
        self.page.rows.retain(|row| row.id != CARD);
        if is_installed {
            self.page.rows.push(card());
        }
    }
}

pub(super) fn card() -> Row {
    let value = Value::Page {
        id: LINK.into(),
        summary: "Ready".into(),
    };
    Row::new(CARD, NAME, value).with_help(HELP)
}

fn words(why: Why) -> &'static str {
    match why {
        Why::NotInstalled => "Desktop isn’t installed.",
        Why::WrongStamp => "Desktop is damaged. Install it again.",
        Why::InUse => "Desktop is still closing. Try again in a moment.",
        Why::NoSpace => "Desktop needs more free storage on the TV.",
        Why::HomeDamaged => "The files of Desktop are damaged. Nothing was changed.",
        Why::NoMemory => "Desktop needs more free memory. Restart the TV and try again.",
        Why::DidNotStart => "Desktop didn’t start. Try opening it again.",
        Why::Crashed => "Desktop closed unexpectedly.",
        Why::OtherVersion => {
            "Desktop is for another version of Lumo TV. Update it in the menu under System and Apps."
        }
        Why::UpdateFailed => "The new Desktop didn’t start. The one before is back.",
        Why::LoopBusy | Why::Other => "Desktop can’t open now. Restart the TV and try again.",
    }
}

impl Tv {
    /// Whether the desktop has the screen of the TV. A menu can be over it.
    pub(in crate::tv) fn desktop_shown(&self) -> bool {
        self.hub_shown() && self.hub.as_ref().is_some_and(|visit| visit.desktop)
    }

    fn hub_shown(&self) -> bool {
        self.input == Input::APP && self.screen_on()
    }

    /// The local inventory. It comes before that of the web apps, which fills the page.
    pub fn desktop_found(&mut self, found: Found) {
        self.desktop.found = found;
    }

    /// What is there, for the menu.
    pub fn desktop(&self) -> Found {
        self.desktop.found
    }

    pub(crate) fn offers_desktop(&self) -> bool {
        self.desktop.found.is_installed
    }

    /// Somebody has chosen the card. A paused desktop goes on with its last picture.
    pub(super) fn open_desktop(&mut self, now: Instant) {
        if self.wait_for_desktop_work(now) {
            return;
        }
        let Some(visit) = &mut self.hub else { return };
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        visit.desktop = true;
        visit.presented = false;
        self.desktop.run.get_or_insert(Run {
            ticket: self.hub_ticket,
            until: Some(now + LIMIT),
            is_away: false,
            returns: Returns::No,
            picture: WebView::Opening,
            received: 0,
            is_unsaved: false,
            wants_internet: false,
            visits: typing::Visits::default(),
        });
        self.ask_about_internet(now);
    }

    /// The keys of the remote control. Home and Exit work as they do in every app. Those of
    /// a keyboard come this way only until the first picture, see `controls`.
    pub(super) fn desktop_key(&mut self, key: Key) {
        match key {
            Key::Back => self.leave_desktop(),
            _ => self.tap_in_desktop(key),
        }
    }

    fn leave_desktop(&mut self) {
        if let Some(visit) = &mut self.hub
            && std::mem::take(&mut visit.desktop)
        {
            visit.presented = false;
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        }
    }

    /// What should run. An opening that nobody waits for any more ends, because nothing in it
    /// can be lost yet. Without a Hub nobody could come back, so its switch ends the desktop
    /// too, but a new start of the Hub's process doesn't.
    pub fn desktop_wish(&mut self) -> Option<Wish> {
        // It goes on below the question, like below a menu.
        let is_asked = self.hub.as_ref().is_some_and(|v| v.asks_about_internet());
        let leave = self.desktop.leaving.map(leave::Leaving::words);
        let is_seen = self.desktop_shown() || is_asked && self.hub_shown();
        let is_visible = is_seen && leave.is_none();
        let access = self.desktop_access();
        let has_keys = self.desktop_has_keys();
        let has_way_back = self.parts.contains(&&HUB) && self.value(&HUB) != 0;
        let run = &mut self.desktop.run;
        run.take_if(|run| !has_way_back || !is_visible && run.until.is_some());
        let run = run.as_mut()?;
        run.is_unsaved &= !is_visible;
        Some(Wish {
            ticket: run.ticket,
            is_visible,
            has_keys,
            access,
            leave,
        })
    }

    /// A picture also counts while the desktop is hidden: it can have crossed with the pause.
    pub fn desktop_picture(&mut self, ticket: u64, frame: Frame) {
        let run = self.desktop.run.as_mut().filter(|run| run.ticket == ticket);
        let Some(run) = run else { return };
        run.received = run.received.saturating_add(1);
        let was_late = std::mem::take(&mut run.returns) == Returns::Late;
        run.picture = WebView::Ready(frame.numbered(run.received));
        if run.until.take().is_some() || was_late {
            self.turn_desktop_page();
        }
    }

    pub fn desktop_is_away(&mut self, ticket: u64) {
        let run = self.desktop.run.as_mut().filter(|run| run.ticket == ticket);
        run.into_iter().for_each(|run| run.is_away = true);
    }

    /// Somebody has opened it, and it is still on its way from the storage into the memory.
    pub fn desktop_comes_back(&mut self, ticket: u64, now: Instant) {
        if let Some(run) = self.desktop.run.as_mut().filter(|run| run.ticket == ticket) {
            run.returns = Returns::Until(now + PATIENCE);
        }
    }

    /// Everything of it is in the memory again. A new picture says the same.
    pub fn desktop_is_back(&mut self, ticket: u64) {
        let run = self.desktop.run.as_mut().filter(|run| run.ticket == ticket);
        let Some(run) = run else { return };
        run.is_away = false;
        if std::mem::take(&mut run.returns) == Returns::Late {
            self.turn_desktop_page();
        }
    }

    fn turn_desktop_page(&mut self) {
        if let Some(visit) = self.hub.as_mut().filter(|visit| visit.desktop) {
            visit.presented = false;
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        }
    }

    /// It should have closed, but a window has unsaved work.
    pub fn desktop_unsaved(&mut self, ticket: u64) {
        if let Some(run) = self.desktop.run.as_mut().filter(|run| run.ticket == ticket) {
            run.is_unsaved = true;
        }
    }

    /// Somebody who sees the desktop has chosen the browser, and there is none yet.
    pub fn desktop_no_browser(&mut self, ticket: u64, now: Instant) {
        let is_open = self
            .desktop
            .run
            .as_ref()
            .is_some_and(|run| run.ticket == ticket);
        if is_open && self.desktop_shown() {
            self.say(NO_BROWSER, now);
        }
    }

    /// It has ended, and nothing of it runs any more. Without a reason, somebody has closed it.
    pub fn desktop_ended(&mut self, ticket: u64, why: Option<Why>, now: Instant) {
        let ended = self.desktop.run.take_if(|run| run.ticket == ticket);
        if ended.is_none() {
            return;
        }
        let was_seen = self.desktop_shown();
        self.leave_desktop();
        if let Some(visit) = self.hub.as_mut().filter(|v| v.asks_about_internet()) {
            visit.leave_sheet();
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        }
        if why == Some(Why::HomeDamaged) && was_seen {
            return self.begin_desktop_work(Job::Check);
        }
        // Nobody who watches something else needs to know now. The card says that it is not
        // paused any more.
        if let Some(why) = why.filter(|_| self.hub.is_some()) {
            self.say(words(why), now);
        }
    }

    /// What phones hear while somebody sees the desktop, from its first picture on. It only
    /// says what is there: no phone can open the desktop, see `lumo_line::hub::program`.
    pub(super) fn desktop_name(&self) -> Option<String> {
        let run = self.desktop.run.as_ref()?;
        run.until.is_none().then(|| CARD.into())
    }

    pub(super) fn desktop_until(&self) -> Option<Instant> {
        let run = self.desktop.run.as_ref()?;
        run.until.or(match run.returns {
            Returns::Until(late) => Some(late),
            _ => None,
        })
    }

    pub(super) fn desktop_late(&mut self, now: Instant) {
        if let Some(run) = self.desktop.run.as_mut().filter(|run| run.until.is_none()) {
            run.returns = Returns::Late;
            return self.turn_desktop_page();
        }
        if let Some(ticket) = self.desktop.run.as_ref().map(|run| run.ticket) {
            self.desktop_ended(ticket, Some(Why::DidNotStart), now);
        }
    }

    pub(super) fn desktop_view(&self, visit: &super::Visit) -> Option<WebView> {
        let run = self.desktop.run.as_ref().filter(|_| visit.desktop)?;
        Some(match run.returns {
            Returns::Late => WebView::Opening,
            _ => run.picture.clone(),
        })
    }

    /// The name in the language of the screen, and the state, always the present one. The page itself keeps no copy of it.
    pub(super) fn describe_desktop(&self, page: &mut super::Page) {
        let Some(row) = page.rows.iter_mut().find(|row| row.id == CARD) else {
            return;
        };
        row.title = language::say(NAME).into();
        if let Some(run) = &self.desktop.run
            && let Value::Page { summary, .. } = &mut row.value
        {
            *summary = match run.is_unsaved {
                true => "Unsaved changes",
                false => "Paused",
            }
            .into();
        }
    }
}

mod controls;
mod internet;
pub(crate) mod leave;
mod repair;
pub(super) mod sheet;
#[cfg(test)]
mod tests;
mod typing;
mod work;
