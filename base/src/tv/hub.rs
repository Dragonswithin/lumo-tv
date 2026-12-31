// SPDX-License-Identifier: GPL-2.0-or-later
//! Hub is the internal input, including while an app is playing.
//! Only Base can switch inputs. The optional process supplies bounded, ticketed pages.
//! No key waits for it, and a delayed reply cannot open a new visit.
use super::{Card, Goal, Input, Key, Menu, Order, Tv};
use crate::guest::{Ask, Reply};
use crate::settings::general::{HUB, NETWORK, PHONE_CONTROL, PLAYER};
use crate::view::{Hub, Scene};
use lumo_line::desktop::CARD;
use lumo_line::hub::{self, ROOT, Sockets};
use lumo_line::page::{Answer, Choice, Order as Request, Page, Row, Value};
use std::time::{Duration, Instant};

mod cards;
mod desktop;
pub(in crate::tv) use desktop::Desktop;
pub use desktop::Wish as DesktopWish;
pub(crate) use desktop::leave::Cause as OffCause;
pub use desktop::leave::Leave as DesktopLeave;
mod locks;
mod packages;
pub(in crate::tv) use packages::Packages;
#[cfg(test)]
pub(crate) use packages::tests as package_tests;
pub use packages::{End as PackageEnd, Job, Package, Reach};
mod player;
pub(crate) mod services;
mod shortcut;
mod streaming;
pub(in crate::tv) use player::{Begin, Launch, Unfinished};
pub use player::{Photo as PlayerPhoto, PhotoWords, Picture as PlayerPicture};
mod web;

/// The socket worker has two seconds for an answer. Always give the
/// input list back even if the worker has stopped altogether.
const PATIENCE: Duration = Duration::from_millis(2500);

#[derive(Clone, Debug)]
struct Place {
    name: String,
    row: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Move {
    Enter,
    Back,
    Refresh,
    Play,
    Edit,
}

#[derive(Clone, Debug)]
struct Pending {
    request: Request,
    sent: bool,
    until: Instant,
    step: Move,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Visit {
    shortcut: Option<shortcut::Shortcut>,
    cards: cards::Cards,
    /// The opt-in expires at the next page, even within a package.
    keep_awake: bool,
    player: Option<player::Visit>,
    web: Option<web::Visit>,
    /// The desktop fills the screen. `Tv` keeps its state over all visits.
    desktop: bool,
    web_offers: Vec<String>,
    account: Option<web::Account>,
    locks: Option<locks::Sheet>,
    review: Option<locks::Review>,
    sheet: Option<Box<desktop::sheet::Sheet>>,
    read_web: bool,
    history: Vec<Place>,
    name: String,
    page: Page,
    focus: Option<usize>,
    pending: Option<Pending>,
    /// A page and focus have to reach the display before OK works.
    presented: bool,
    /// Remains true when moving within this source.
    visible: bool,
}

impl Visit {
    fn display_name(&self) -> String {
        if self.library_focus().is_some() {
            return "player.tv-library".into();
        }
        match &self.player {
            Some(p) if !p.name.is_empty() => format!("player.{}", p.name),
            _ => self.name.clone(),
        }
    }

    fn row(&self) -> Option<&Row> {
        self.page.rows.get(self.focus?)
    }

    fn place(&self) -> Place {
        Place {
            name: self.name.clone(),
            row: self.row().map(|row| row.id.clone()),
        }
    }

    fn receive(&mut self, step: Move, name: &str, page: Page) {
        self.read_web = matches!(name, ROOT | "apps" | "edit");
        self.account = None;
        self.locks = None;
        self.review = None;
        self.sheet = None;
        self.web_offers.clear();
        let current = self.place();
        let keep = match step {
            Move::Back => self.history.pop().and_then(|place| place.row),
            Move::Enter => {
                if !self.name.is_empty() {
                    self.history.push(current);
                }
                None
            }
            Move::Edit if self.name != name => {
                // A completed confirmation returns to the store or editor.
                // Drop the intermediate pages that are no longer valid.
                if let Some(index) = self.history.iter().rposition(|place| place.name == name) {
                    self.history.truncate(index + 1);
                    self.history.pop().and_then(|place| place.row)
                } else {
                    self.history.truncate(1);
                    None
                }
            }
            Move::Play if self.name.split('.').nth(2) != name.split('.').nth(2) => None,
            _ => current.row,
        };
        self.name = name.into();
        if matches!(name, ROOT | "edit") {
            // Resolve focus again after the local inventory has joined
            // the rows from the catalog. A missing card selects the first.
            self.cards.wanted = keep.clone();
        }
        self.focus = Some(
            keep.and_then(|id| page.rows.iter().position(|row| row.id == id))
                .unwrap_or(0),
        );
        self.page = page;
        self.presented = false;
    }

    fn move_focus(&mut self, key: Key, linear: bool) {
        let count = self.page.rows.len();
        if count == 0 {
            return;
        }
        let focus = self.focus.unwrap_or(count);
        let previous = matches!(key, Key::Up | Key::Left);
        let next = if self.name == ROOT && self.on_cards() && !linear && self.focus.is_some() {
            self.card_focus(key, focus)
        } else if self.on_services() && !linear && self.focus.is_some() {
            self.service_focus(key, focus)
        } else if previous {
            // The rear buttons have no Back. Moving once more reaches
            // the title. At the root, Input opens the source chooser.
            (focus + count) % (count + 1)
        } else {
            (focus + 1) % (count + 1)
        };
        if next != focus {
            self.focus = (next < count).then_some(next);
            self.presented = false;
        }
    }
}

impl Tv {
    pub(crate) fn player_enabled(&self) -> bool {
        self.has_hub() && self.parts.contains(&&PLAYER) && self.value(&PLAYER) != 0
    }

    pub fn player_online(&self) -> bool {
        self.parts.contains(&&NETWORK) && self.value(&NETWORK) != 0
    }

    pub fn has_hub(&self) -> bool {
        !self.hub_down && self.parts.contains(&&HUB) && self.value(&HUB) != 0
    }

    /// A failed or restarting extra must not take over the picture. Keep
    /// its System switch available, even when it cannot supply a page.
    pub fn hub_running(&mut self, running: bool, now: Instant) {
        if !running && self.hub.is_some() && self.has_hub() {
            self.hub_failed(now);
        }
        self.hub_down = !running;
        self.check_hub(now);
    }

    pub(super) fn cover_hub(&mut self) {
        if self.menu.is_some() || self.choice.is_some() || self.pin.is_some() || !self.screen_on() {
            self.cancel_shortcut();
        }
        if let Some(visit) = &mut self.hub
            && visit.presented
            && (self.menu.is_some()
                || self.choice.is_some()
                || self.pin.is_some()
                || self.listening)
        {
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
            visit.presented = false;
        }
    }

    fn active_app(&self) -> Option<&Visit> {
        self.hub.as_deref().filter(|visit| {
            self.input == Input::APP
                && self.screen_on()
                && self.hub_ready()
                && (visit.name.starts_with("run.")
                    || visit.player.is_some()
                    || visit.web.as_ref().is_some_and(web::Visit::shown))
        })
    }

    pub(super) fn app_keeps_awake(&self) -> bool {
        self.active_app().is_some_and(|visit| {
            visit.keep_awake || visit.web.as_ref().is_some_and(|web| web.keep_awake)
        })
    }

    pub fn hub_selected(&self) -> bool {
        self.input == Input::APP && self.hub.is_some()
    }

    pub fn hub_opening(&self) -> bool {
        self.hub.as_ref().is_some_and(|visit| !visit.visible)
    }

    /// The silent input is reserved, but nobody can enter a page yet.
    pub fn hub_unavailable(&self) -> bool {
        self.input == Input::APP && self.hub.is_none()
    }

    pub fn hub_ready(&self) -> bool {
        self.hub
            .as_ref()
            .is_some_and(|visit| visit.presented && !visit.busy())
            && self.choice.is_none()
            && self.menu.is_none()
            && self.pin.is_none()
            && !self.listening
    }

    /// Selection persists under covers. An app report requires the
    /// current presentation and must never carry a guest's page address.
    pub(super) fn foreground(&self) -> Option<String> {
        if !self.screen_on()
            || self.pin.is_some()
            || self.choice.is_some()
            || self.menu.is_some()
            || self.keyboard().is_some()
        {
            return None;
        }
        let Some(visit) = &self.hub else {
            return (Input::ALL.contains(&self.input)
                || (self.input == Input::CAST && self.receiver_available()))
            .then(|| self.input.id());
        };
        if !self.has_hub()
            || !self.hub_ready()
            || !visit.visible
            || visit.shortcut.is_some()
            || visit.locks.is_some()
            || visit.review.is_some()
            || visit.account.is_some()
            || visit.sheet.is_some()
        {
            return None;
        }
        if let Some(player) = &visit.player {
            return (self.player_enabled() && !player.name.is_empty())
                .then(|| lumo_line::player::ID.into());
        }
        if let Some(web) = &visit.web {
            return web.foreground();
        }
        if visit.desktop {
            return self.desktop_name();
        }
        if let Some(address) = visit.name.strip_prefix("run.") {
            let (id, _) = address.split_once('.')?;
            return hub::valid_package(id).then(|| format!("app.{id}"));
        }
        (!visit.name.is_empty()).then(|| hub::ID.into())
    }

    /// Report only destinations that Base recognizes. A visit can retain
    /// the previous selection while the next page is still being drawn.
    pub(super) fn hub_position(&self) -> (&'static str, Option<usize>, Option<String>) {
        let Some(visit) = &self.hub else {
            return ("none", None, None);
        };
        let hidden = ("other", None, None);
        if visit.read_web || self.library_open() {
            return hidden;
        }
        let row = visit.row();
        match self.foreground().as_deref() {
            Some(lumo_line::player::ID) if self.player_has_media() => ("movie", None, None),
            Some(lumo_line::player::ID) => {
                if let Some(action) = visit.photo_action() {
                    return ("photo", visit.focus, Some(action.into()));
                }
                let action = visit.focus.zip(row).map(|(i, row)| {
                    if visit.offers_address() {
                        "review-address".into()
                    } else if matches!(row.value, Value::Photo(_)) {
                        "photo".into()
                    } else {
                        super::report::player_row(i, &row.id)
                    }
                });
                ("player", visit.focus, action)
            }
            Some(hub::ID) => {
                let (page, link) = match visit.name.as_str() {
                    ROOT => ("watch", player::LINK),
                    "apps" => ("apps", player::LINK),
                    _ => return hidden,
                };
                let opens = row.filter(|r| {
                    r.id == link && matches!(&r.value, Value::Page { id, .. } if id == link)
                });
                (page, visit.focus, opens.map(|_| link.into()))
            }
            _ => hidden,
        }
    }

    pub(super) fn check_hub(&mut self, now: Instant) {
        if !self.has_hub() {
            self.hub = None;
            if self.choice.is_some_and(|choice| choice.focus == Card::Hub) {
                self.choice = None;
            }
        }
        if self.asleep {
            return;
        }
        if self.restore_hub && self.has_hub() {
            self.restore_hub = false;
            if !self.hub_locked() && self.menu.is_none() && self.pin.is_none() {
                self.open_hub_with_pin(now);
            }
        }
        self.ensure_input_choice(now);
    }

    pub(super) fn ensure_input_choice(&mut self, now: Instant) {
        if self.hub_unavailable()
            && self.choice.is_none()
            && self.menu.is_none()
            && self.pin.is_none()
            && self.screen_on()
        {
            // A timeout or Back must never uncover an empty video plane.
            let first = self.cards().into_iter().next().unwrap_or(Card::Menu);
            self.open(first, false, now);
        }
    }

    pub(super) fn home_hub(&mut self, now: Instant) -> Option<Order> {
        if self.hub.is_none() {
            return self.open_hub(now);
        }
        // Already inside the unlocked input. Dropping the visit also
        // invalidates in-flight app requests and closes any media links.
        if let Some(visit) = &mut self.hub
            && visit.name == ROOT
            && visit.on_cards()
            && !visit.busy()
        {
            if visit.focus != Some(0) {
                visit.focus = Some(0);
                visit.presented = false;
                self.hub_ticket = self.hub_ticket.wrapping_add(1);
            }
        } else {
            self.hub = Some(Box::default());
            self.request_hub(ROOT, Move::Enter, None, now);
        }
        None
    }

    pub(super) fn open_hub(&mut self, now: Instant) -> Option<Order> {
        if self.hub.is_none() && self.hub_locked() {
            if self.has_hub() && !self.listening {
                return self.ask_for_pin(Goal::Hub, now);
            }
            return None;
        }
        self.open_hub_with_pin(now)
    }

    pub(crate) fn open_hub_with_pin(&mut self, now: Instant) -> Option<Order> {
        if !self.has_hub() || self.asleep || self.listening {
            return None;
        }
        if self.hub.is_some() {
            (self.menu, self.choice, self.label_until) = (None, None, None);
            return None;
        }
        let order = self.select_hub(now);
        self.hub = Some(Box::default());
        self.request_hub(ROOT, Move::Enter, None, now);
        order
    }

    fn select_hub(&mut self, now: Instant) -> Option<Order> {
        let order = self.show_open(Input::APP, now);
        self.label_until = None;
        order
    }

    /// The old wire format carries a socket number. Use the first
    /// visible one as its anchor. Never revive a hidden socket.
    fn sockets(&self) -> Sockets {
        let visible = self
            .visible_sockets()
            .fold(0, |mask, input| mask | 1 << (input.number() - 1));
        Sockets {
            retained: self
                .visible_sockets()
                .next()
                .map_or(0, |input| input.number()),
            visible,
        }
    }

    fn request_hub(&mut self, name: &str, step: Move, edit: Option<(&str, &str)>, now: Instant) {
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        let page = self.sockets().id(self.hub_ticket, name);
        let request = match edit {
            None => Request::Page(page),
            Some((id, action)) => Request::Choose {
                page,
                row: id.into(),
                choice: Choice::Text(action.into()),
            },
        };
        if let Some(visit) = &mut self.hub {
            visit.pending = Some(Pending {
                request,
                sent: false,
                step,
                until: now + PATIENCE,
            });
            visit.presented = false;
        }
    }

    pub(super) fn refresh_hub(&mut self, now: Instant) {
        let Some(visit) = &self.hub else {
            return;
        };
        if visit.pending.is_none()
            && visit.player.is_none()
            && !visit.has_app()
            && visit.account.is_none()
            && visit.locks.is_none()
            && visit.sheet.is_none()
        {
            if visit.on_services() {
                return self.refresh_services();
            }
            let name = visit.name.clone();
            self.request_hub(&name, Move::Refresh, None, now);
        }
    }

    pub(super) fn ask_hub(&mut self) -> Option<Ask> {
        let visit = self.hub.as_mut()?;
        let pending = visit.pending.as_mut()?;
        if std::mem::replace(&mut pending.sent, true) {
            return None;
        }
        Some(Ask {
            part: if visit.player.is_some() {
                &PLAYER
            } else {
                &HUB
            },
            order: pending.request.clone(),
        })
    }

    pub(super) fn hub_deadline(&self) -> Option<Instant> {
        let visit = self.hub.as_ref()?;
        if let Some(request) = &visit.shortcut {
            return Some(request.until);
        }
        visit
            .pending
            .as_ref()
            .map(|p| p.until)
            .or_else(|| visit.web.as_ref()?.until)
            .or_else(|| self.desktop_until().filter(|_| visit.desktop))
            .or_else(|| visit.player.as_ref().and_then(|p| p.opening.or(p.poll)))
    }

    pub(super) fn check_hub_time(&mut self, now: Instant) {
        self.await_controls(now);
        if self
            .hub
            .as_ref()
            .and_then(|v| v.shortcut.as_ref())
            .is_some_and(|r| now >= r.until || self.hub_ticket != r.frame)
        {
            self.cancel_shortcut();
        }
        if self.hub_deadline().is_some_and(|end| end <= now) {
            if let Some(p) = self.hub.as_ref().and_then(|v| v.player.as_ref()) {
                if p.poll.is_some_and(|at| at <= now) {
                    self.ask_player(lumo_line::player::ROOT, None, now);
                } else {
                    self.player_failed(p.ticket, now);
                }
            } else if let Some(web) = self.hub.as_ref().and_then(|visit| visit.web.as_ref()) {
                self.web_stopped(web.ticket, now);
            } else if self.hub.as_ref().is_some_and(|visit| visit.desktop) {
                self.desktop_late(now);
            } else {
                self.hub_failed(now);
            }
        }
    }

    fn hub_failed(&mut self, now: Instant) {
        // A bad local app page is different from a bad Hub page.
        // Keep its launching card, or ask for the parent if already
        // inside it. Only a failed parent can take us to Inputs.
        if let Some(visit) = &mut self.hub
            && let Some(pending) = visit.pending.as_ref()
            && let Request::Page(address) = &pending.request
            && Sockets::read(address).is_some_and(|(_, name)| name.starts_with("run."))
        {
            visit.pending = None;
            visit.presented = false;
            if visit.name.starts_with("run.") {
                self.back_hub(now);
            }
            self.say("The app closed. Try opening it again.", now);
            return;
        }
        if self.shortcut().is_some() {
            self.cancel_shortcut();
        } else {
            self.hub = None;
        }
        self.ensure_input_choice(now);
        self.say("Lumo Hub is unavailable. Try again from Inputs.", now);
    }

    pub(super) fn hear_hub(&mut self, reply: &Reply, now: Instant) -> bool {
        if self.hear_player(reply, now) {
            return true;
        }
        let address = match &reply.ask.order {
            Request::Page(name) | Request::Choose { page: name, .. } => name,
        };
        if reply.ask.part != &HUB || !address.starts_with(hub::PREFIX) {
            return false;
        }
        let has_web = !self.online_packages().is_empty();
        let Some(visit) = &mut self.hub else {
            return true;
        };
        let Some(pending) = &visit.pending else {
            return true;
        };
        if pending.request != reply.ask.order || !pending.sent {
            return true;
        }
        if now >= pending.until {
            self.hub_failed(now);
            return true;
        }
        let step = pending.step;
        let (Some(lines), Some((sockets, name))) = (&reply.lines, Sockets::read(address)) else {
            self.hub_failed(now);
            return true;
        };
        let answer = Answer::read(lines);
        if let Some(why) = answer.why {
            if visit.name.is_empty() || step == Move::Refresh || name.starts_with("run.") {
                self.hub_failed(now);
            } else {
                visit.pending = None;
                self.say(&why, now);
                self.refresh_hub(now);
            }
            return true;
        }
        // A read always answers its own page. Edits can only close the
        // confirmation and return to the store or favorite editor.
        if let Some(other) = answer.go.as_deref()
            && (step != Move::Edit || !matches!(other, "store" | "edit"))
        {
            self.hub_failed(now);
            return true;
        }
        let name = answer.go.as_deref().unwrap_or(name);
        let Some(mut page) = Page::read(lines, address).filter(|page| valid_page(name, page))
        else {
            self.hub_failed(now);
            return true;
        };
        if name == "devices" && self.parts.contains(&&crate::settings::cast::GOOGLE_TERMS) {
            cards::add_cast(&mut page);
        }
        if name == "store" && has_web {
            cards::add_web_apps(&mut page);
        }
        if matches!(name, ROOT | "edit") {
            visit.cards.read(lines);
        }
        visit.pending = None;
        visit.keep_awake =
            name.starts_with("run.") && lines.iter().any(|line| line == hub::KEEP_AWAKE);
        visit.receive(step, name, page);
        // Somebody has opened the store, so the TV may ask what the Internet has for it.
        if name == "store" && step == Move::Enter && self.has_web_engine() {
            self.begin_package_work(packages::Job::List);
        }
        if sockets != self.sockets() {
            self.refresh_hub(now);
        }
        true
    }

    fn back_hub(&mut self, now: Instant) {
        if self.leave_choice() {
            return;
        }
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        if visit.locks.is_some() {
            visit.leave_locks();
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
            return;
        }
        if visit
            .pending
            .as_ref()
            .is_some_and(|p| p.step == Move::Enter)
            && !visit.name.is_empty()
        {
            let name = visit.name.clone();
            self.request_hub(&name, Move::Refresh, None, now);
        } else if let Some(parent) = visit.history.last() {
            let name = parent.name.clone();
            self.request_hub(&name, Move::Back, None, now);
        }
    }

    pub(super) fn point_to_row(&mut self, ticket: u64, row: usize) -> bool {
        let Some(visit) = &mut self.hub else {
            return false;
        };
        if ticket != self.hub_ticket
            || visit.busy()
            || visit.library_focus().is_some()
            || !visit.presented
            || visit.has_app()
            || visit.read_web
            || row >= visit.page.rows.len()
        {
            return false;
        }
        if visit.name == "edit" && visit.cards.moving.is_some() && visit.focus != Some(row) {
            // A destination click previews the move. A fresh click on the
            // displayed result or OK is required before it can be saved.
            if visit.move_card(row) {
                visit.presented = false;
                self.hub_ticket = self.hub_ticket.wrapping_add(1);
            }
            return false;
        }
        if visit.on_cards()
            && visit.name == ROOT
            && visit.page.rows[row].id == "settings"
            && let Some(at) = visit.focus.filter(|&at| at < row)
        {
            visit.cards.above = at;
        }
        visit.focus = Some(row);
        true
    }

    pub(super) fn act_in_hub(&mut self, key: Key, linear: bool, now: Instant) -> Option<Order> {
        if self.pin.is_none() && self.edit_cards(key, now) {
            return None;
        }
        let visit = self.hub.as_mut()?;
        if visit.player.is_some() && key != Key::Exit {
            self.player_key(key, linear, now);
            return None;
        }
        if visit.web.is_some() && key != Key::Exit {
            self.web_key(key);
            return None;
        }
        if visit.desktop && key != Key::Exit {
            self.desktop_key(key);
            return None;
        }
        if visit.account.is_some() && key != Key::Exit {
            self.account_key(key, linear);
            return None;
        }
        if visit.sheet.is_some() && key != Key::Exit {
            self.sheet_key(key, linear, now);
            return None;
        }
        match key {
            Key::Exit => return self.home_hub(now),
            Key::Back => self.back_hub(now),
            _ if visit.pending.is_some() || self.pin.is_some() => {}
            Key::Left | Key::Right | Key::Up | Key::Down => {
                let was = visit.focus;
                visit.move_focus(key, linear);
                if was != visit.focus {
                    self.hub_ticket = self.hub_ticket.wrapping_add(1);
                }
            }
            Key::Ok if visit.presented => {
                let Some(row) = visit.row() else {
                    if visit.name == ROOT {
                        return self.open(Card::Hub, false, now);
                    }
                    self.back_hub(now);
                    return None;
                };
                if !row.obstacle.is_empty() {
                    let why = row.obstacle.clone();
                    self.say(&why, now);
                    return None;
                }
                let visit = self.hub.as_ref()?;
                if visit.needs_pin(self, visit.row()?) {
                    self.ask_about_app(now);
                } else {
                    return self.follow_hub(now);
                }
            }
            _ => {}
        }
        None
    }

    fn follow_hub(&mut self, now: Instant) -> Option<Order> {
        let visit = self.hub.as_mut()?;
        let row = visit.row()?;
        let Value::Page { id: target, .. } = &row.value else {
            return None;
        };
        if visit.name == "edit" && row.id != "defaults" {
            return None;
        }
        let (target, id, name) = (target.clone(), row.id.clone(), visit.name.clone());
        match target.as_str() {
            player::LINK if matches!(name.as_str(), ROOT | "apps") && id == player::LINK => {
                self.open_player(now)
            }
            desktop::LINK if matches!(name.as_str(), ROOT | "apps") && id == CARD => {
                self.choose_desktop(now)
            }
            locks::LINK if name == "apps" && id == locks::LINK => {
                visit.show_locks();
                self.hub_ticket = self.hub_ticket.wrapping_add(1);
            }
            services::LINK if name == ROOT && id == services::ALL => {
                self.open_services(services::ALL)
            }
            services::CHOOSE if name == services::ALL => self.open_services(services::CHOICE),
            services::SWITCH if name == services::CHOICE => self.switch_service(&id, now),
            web::LINK
                if matches!(name.as_str(), ROOT | "apps" | services::ALL)
                    && visit.web_offers.contains(&id) =>
            {
                self.hub_ticket = self.hub_ticket.wrapping_add(1);
                visit.web = Some(web::Visit::open(self.hub_ticket, &id, now));
                visit.presented = false;
                if self.streaming_open() {
                    // It has to end first, and starts again afterwards.
                    self.forget_receiver();
                }
            }
            "tv.account" if name == "apps" && visit.web_offers.contains(&id) => {
                self.review_account(&id);
            }
            "tv.settings" if name == "tools" && id == "tvtools" => {
                self.menu = Some(Menu::open(now))
            }
            "tv.cast"
                if name == "devices"
                    && id == lumo_line::cast::ID
                    && self.parts.contains(&&crate::settings::cast::GOOGLE_TERMS) =>
            {
                return self.show(Input::CAST, now);
            }
            "tv.webapps" if name == "store" && id == cards::WEB_APPS => {
                self.menu = Some(Menu::online_apps(self, now));
            }
            "tv.hub" if name == "devices" && id == hub::ID => return self.home_hub(now),
            "tv.back" => self.back_hub(now),
            "tv.next" if matches!(name.as_str(), "assistant" | "guide") => {
                visit.move_focus(Key::Down, false);
                self.hub_ticket = self.hub_ticket.wrapping_add(1);
            }
            "tv.phone" if name == "assistant" => {
                if self.parts.contains(&&PHONE_CONTROL) {
                    self.menu = Some(Menu::pairing(self, now));
                } else {
                    self.say("Phone Control is not installed.", now);
                }
            }
            _ if target.starts_with("tv.") => {
                let input = self
                    .inputs()
                    .into_iter()
                    .find(|input| format!("tv.hdmi{}", input.number()) == target)?;
                return self.show(input, now);
            }
            _ if target.starts_with("do.") => {
                self.request_hub(&name, Move::Edit, Some((&id, &target)), now)
            }
            _ if name.starts_with("run.") && target.starts_with("run.") => {
                self.request_hub(&target, Move::Play, None, now)
            }
            _ if visit.history.len() < 8 => self.request_hub(&target, Move::Enter, None, now),
            _ => self.back_hub(now),
        }
        None
    }

    /// Called by the layer only on a successful draw. The scene can already
    /// be obsolete in a test or when a key comes in before the next frame.
    pub fn presented(&mut self, scene: &Scene) {
        let (Some(visit), Some(frame)) = (&mut self.hub, &scene.hub) else {
            return;
        };
        if frame.ticket != self.hub_ticket
            || frame.name != visit.display_name()
            || frame.focus != visit.library_focus().or(visit.focus)
            || frame.covered
            || scene.pin.is_some()
            || frame.pending
            || visit.read_web
                && (visit.shortcut.is_some() || visit.on_cards() || visit.on_services())
            || visit.busy()
            || self.listening
            || self.asleep
            || self.menu.is_some()
            || self.choice.is_some()
            || self.pin.is_some()
        {
            return;
        }
        if !visit.presented {
            visit.library_presented();
        }
        visit.presented = true;
        visit.visible = true;
        if let Some(p) = &mut visit.player {
            p.presented(frame.player.as_ref());
        }
        if let Some(web) = visit.web.as_mut() {
            web.presented(frame.web.as_ref());
        }
        self.library_jobs
            .presented(frame.ticket, frame.photo.is_some());
    }

    pub(crate) fn hub_frame(&self) -> Option<Hub> {
        let visit = self.hub.as_ref()?;
        if let Some(page) = visit.library_page() {
            return Some(Hub {
                player: None,
                web: None,
                ticket: self.hub_ticket,
                covered: self.menu.is_some() || self.choice.is_some(),
                film: false,
                pending: false,
                name: visit.display_name(),
                depth: 3 + visit.history.len(),
                page,
                focus: visit.library_focus(),
                clock: self.clock(),
                art: None,
                covers: vec![],
                photo: None,
            });
        }
        let mut page = visit.page.clone();
        visit.describe_locks(self, &mut page);
        // Match the configured name without sending it over the Hub socket.
        // A shortened name or a font fallback could identify the wrong TV.
        if visit.name == "assistant" {
            let name = self.own_name();
            if name == self.settings().tv_name() {
                page.about = name;
            }
        }
        for row in &mut page.rows {
            let Value::Page { id, summary } = &mut row.value else {
                continue;
            };
            if id == "tv.phone" {
                *summary = if !self.parts.contains(&&PHONE_CONTROL) {
                    "Missing"
                } else if !self.parts.contains(&&NETWORK) {
                    "No network"
                } else if self.value(&NETWORK) == 0 {
                    "Network off"
                } else if self.value(&PHONE_CONTROL) == 0 {
                    "Off"
                } else {
                    "On"
                }
                .into();
                if !self.parts.contains(&&PHONE_CONTROL) {
                    row.help = "This TV needs Phone Control for pairing. You can still read the setup steps below.".into();
                } else if !self.parts.contains(&&NETWORK) || self.value(&NETWORK) == 0 {
                    row.help = "Connect the TV to your home network in System before pairing with Home Assistant.".into();
                } else if self.value(&PHONE_CONTROL) == 0 {
                    row.help =
                        "Open Phone Control and turn it on before pairing with Home Assistant."
                            .into();
                }
            }
        }
        self.describe_desktop(&mut page);
        self.describe_cards(visit, &mut page);
        self.describe_services(visit, &mut page);
        let player = self.player_picture();
        let opening = player.as_ref().is_some_and(|p| p.first) || visit.photo_opens();
        let photo = visit.photo();
        Some(Hub {
            // Until Player has confirmed a picture, keep the title
            // details and show the ordinary delayed opening hint.
            player: player.filter(|p| !p.first),
            web: visit
                .web
                .as_ref()
                .map(web::Visit::picture)
                .or_else(|| self.desktop_view(visit)),
            ticket: self.hub_ticket,
            covered: self.menu.is_some() || self.choice.is_some(),
            film: self.film.is_shown,
            pending: visit.busy() || opening,
            name: visit.display_name(),
            depth: 1
                + visit.history.len()
                + visit.player.as_ref().map_or(0, |p| 1 + p.history.len())
                + usize::from(photo.is_some())
                + usize::from(visit.locks.is_some())
                + usize::from(visit.account.is_some())
                + usize::from(visit.sheet.is_some())
                + usize::from(visit.has_app()),
            page,
            focus: visit.focus,
            clock: self.clock(),
            art: visit.poster(),
            covers: visit.covers(),
            photo,
        })
    }
}

fn valid_page(name: &str, page: &Page) -> bool {
    hub::valid(name)
        && !page.title.is_empty()
        && (1..=24).contains(&page.rows.len())
        && (!matches!(name, ROOT | "edit") || cards::valid(name, &page.rows))
        && page.rows.iter().all(|row| {
            hub::valid(&row.id)
                && row.id != locks::LINK && row.id != player::LINK && row.id != CARD
                && ( !name.starts_with("run.") || matches!(&row.value, Value::Page{id,..} if id.starts_with("run.") && name.split('.').nth(1) == id.split('.').nth(1)))
                && !row.title.is_empty()
                && matches!(&row.value,Value::Page{id,..} if hub::valid(id))
        })
}
