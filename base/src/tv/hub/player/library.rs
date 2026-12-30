// SPDX-License-Identifier: GPL-2.0-or-later
//! Library consent belongs to the displayed Player visit. The private
//! page replaces only the view. It never goes to Player or the menu.
use super::{Choice, Key, Page, Reply, Request, Row, Tv, Value, player};
use crate::controller::Press;
use crate::guest::Ask;
use crate::hid::Event;
use crate::settings::general::PHONE_CONTROL;
use crate::tv::Order;
use lumo_line::page::Answer;
use std::time::{Duration, Instant};

pub(super) const LINK: &str = "tv.library";
const LIST: &str = "library";
const REFUSE: &str = "library-refuse";
const TITLE: &str = "Library Access";
const WAIT: Duration = Duration::from_millis(700);
const ANSWER: Duration = Duration::from_secs(30);
const FAILED: &str = "Could not check Library Access. Try again in Player settings.";

pub(super) fn offer(page: &mut Page) {
    let index = page
        .rows
        .iter()
        .position(|r| r.id == "logout")
        .unwrap_or(page.rows.len());
    page.rows.insert(
        index,
        Row::new(LINK, TITLE, Value::Action).with_help("Use the arrow keys and OK."),
    );
}

#[derive(Clone)]
struct Phone {
    alias: String,
    name: String,
    allowed: bool,
}

impl Phone {
    fn read(alias: &str, name: &str, allowed: bool) -> Option<Self> {
        if alias.len() != 32
            || !alias
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        {
            return None;
        }
        // A name is literal text. Strip directional formatting as well
        // as line breaks so it cannot reorder the rest of the question.
        let text: String = name
            .chars()
            .filter(|c| !c.is_control())
            .filter(|c| !matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
            .take(32)
            .collect();
        let name = text.trim();
        Some(Self {
            alias: alias.into(),
            name: if name.is_empty() { "Phone" } else { name }.into(),
            allowed,
        })
    }
}

#[derive(Clone)]
enum Screen {
    List(Vec<Phone>),
    Confirm { phone: Phone, asked: bool },
    Waiting { order: Request, reload: bool },
}

#[derive(Clone)]
pub(super) struct Panel {
    screen: Screen,
    focus: usize,
    pub(super) ready: Option<Instant>,
    until: Instant,
}

impl std::fmt::Debug for Panel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Library Access")
    }
}

impl Panel {
    fn new(screen: Screen, now: Instant) -> Box<Self> {
        let until = match screen {
            Screen::List(_) | Screen::Confirm { .. } => now + ANSWER,
            Screen::Waiting { .. } => now + super::super::PATIENCE,
        };
        Box::new(Self {
            screen,
            focus: 0,
            ready: None,
            until,
        })
    }

    fn page(&self) -> Page {
        let mut page = Page {
            title: TITLE.into(),
            ..Page::default()
        };
        match &self.screen {
            Screen::Waiting { .. } => {
                page.rows.push(Row::new("wait", "Checking…", Value::Action));
            }
            Screen::List(phones) => {
                page.about = "Choose a paired phone".into();
                for (index, phone) in phones.iter().enumerate() {
                    let value = Value::Page {
                        id: "review".into(),
                        summary: if phone.allowed { "Allowed" } else { "Off" }.into(),
                    };
                    page.rows.push(
                        Row::new(&format!("device.{index}"), &phone.name, value)
                            .with_help("Select this phone to change its library access."),
                    );
                }
                if phones.is_empty() {
                    page.about = "No paired phones".into();
                }
                // The rear buttons have no Back key.
                page.rows.push(Row::new("return", "Back", Value::Leave));
            }
            Screen::Confirm { phone, .. } => {
                let (action, question) = if phone.allowed {
                    (
                        "Revoke",
                        format!("Stop letting {} browse your library?", phone.name),
                    )
                } else {
                    ("Allow", format!("Let {} browse your library?", phone.name))
                };
                page.about = phone.name.clone();
                page.summary = question;
                for (id, label) in [("decline", "Not Now"), ("change", action)] {
                    page.rows.push(
                        Row::new(id, label, Value::Action).with_help("Use the arrow keys and OK."),
                    );
                }
            }
        }
        page
    }
}

impl super::super::Visit {
    // Only the first acknowledgment of this row counts. Movement needs
    // its own acknowledgment, but never resets the initial 700 ms guard.
    pub(in crate::tv::hub) fn library_presented(&mut self) {
        let link = self.row().is_some_and(|r| r.id == LINK);
        let Some(p) = &mut self.player else { return };
        p.library_shown = (p.library.is_some() || link).then(Instant::now);
        if let (Some(panel), Some(shown)) = (&mut p.library, p.library_shown) {
            panel.ready.get_or_insert(shown + WAIT);
        }
    }

    fn library(&self) -> Option<&Panel> {
        self.player.as_ref()?.library.as_deref()
    }

    pub(in crate::tv::hub) fn library_focus(&self) -> Option<usize> {
        Some(self.library()?.focus)
    }

    pub(in crate::tv::hub) fn library_page(&self) -> Option<Page> {
        Some(self.library()?.page())
    }
}

impl Tv {
    pub(crate) fn library_ticket(&self) -> Option<u64> {
        let p = self.hub.as_ref()?.player.as_ref()?;
        (self.hub_selected()
            && self.player_enabled()
            && self.screen_on()
            && !self.hub_locked()
            && !self.settings.app_locked("player")
            && p.opening.is_none()
            && !p.name.is_empty())
        .then_some(p.library_ticket)
    }

    pub(super) fn library_changed(&mut self, ticket: u64) {
        let Some(p) = self
            .hub
            .as_mut()
            .and_then(|h| h.player.as_mut())
            .filter(|p| p.ticket == ticket)
        else {
            return;
        };
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        p.library_ticket = self.hub_ticket;
        self.library_jobs.clear();
    }

    fn library_panel(&self) -> Option<&Panel> {
        self.hub.as_ref()?.library()
    }

    pub(in crate::tv) fn library_open(&self) -> bool {
        self.library_panel().is_some()
    }

    pub(in crate::tv) fn library_deadline(&self) -> Option<Instant> {
        Some(self.library_panel()?.until)
    }

    fn library_clear(&self) -> bool {
        self.library_ticket().is_some()
            && self.parts.contains(&&PHONE_CONTROL)
            && self.value(&PHONE_CONTROL) != 0
            && self.menu.is_none()
            && self.choice.is_none()
            && self.pin.is_none()
            && self.keyboard().is_none()
            && self.hub.as_ref().is_some_and(|v| {
                v.pending.is_none()
                    && v.player.as_ref().is_some_and(|p| {
                        p.typing.is_none() && p.photo.is_none() && p.poll.is_none()
                    })
            })
    }

    fn show_library(&mut self, screen: Option<Screen>, now: Instant) {
        let Some(visit) = &mut self.hub else { return };
        let Some(p) = &mut visit.player else { return };
        p.library = screen.map(|screen| Panel::new(screen, now));
        visit.presented = false;
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        self.pointer.hide();
        self.touchpad.clear();
        self.release();
    }

    fn library_ready(&self) -> bool {
        self.library_clear()
            && self.library_wait.is_none()
            && self.foreground().as_deref() == Some(player::ID)
            && self.notice().is_none()
    }

    pub(crate) fn ask_library(&mut self, alias: &str, name: &str, now: Instant) -> bool {
        if self.library_open() || !self.library_ready() || self.shows_volume() {
            return false;
        }
        let Some(phone) = Phone::read(alias, name, false) else {
            return false;
        };
        if self.player_has_media() {
            self.say(
                "A phone wants to browse. See Library Access in Player settings.",
                now,
            );
        } else {
            self.show_library(Some(Screen::Confirm { phone, asked: true }), now);
        }
        true
    }

    pub(in crate::tv) fn check_library(&mut self, now: Instant) {
        if !self.library_open() {
            return;
        }
        let expired = self.library_deadline().is_some_and(|end| now >= end);
        if expired || !self.library_clear() || self.player_has_media() {
            let waiting = self.library_wait.is_some();
            self.show_library(None, now);
            if expired && waiting {
                self.say(FAILED, now);
            }
        }
    }

    fn read_library(&mut self, now: Instant) {
        self.show_library(
            Some(Screen::Waiting {
                order: Request::Page(LIST.into()),
                reload: false,
            }),
            now,
        );
    }

    // The phone service timestamps a whole KEYPRESS batch on arrival.
    // An OK already in that batch cannot choose a row displayed later.
    pub(in crate::tv) fn controller_press(
        &mut self,
        key: Key,
        at: Instant,
        now: Instant,
    ) -> Option<Order> {
        #[cfg(feature = "bluetooth-setup")]
        if self.setup_waits(key, at, now) {
            return None;
        }
        if self.library_owns(key)
            && let Some(v) = self.hub.as_ref()
            && let Some(p) = &v.player
        {
            if p.library
                .as_ref()
                .is_some_and(|b| b.ready.is_none_or(|ready| at < ready))
            {
                return None;
            }
            if self.meaning(key) == Key::Ok
                && (p.library.is_some()
                    || v.row().is_some_and(|r| r.id == LINK) && self.library_clear())
                && (!v.presented || p.library_shown.is_none_or(|shown| at < shown))
            {
                return None;
            }
        }
        self.physical_press(key, now)
    }

    /// A fresh key from the hardware controller or a checked phone tap.
    /// Holds, repeats and assistant presses do not use this path.
    pub fn physical_press(&mut self, key: Key, now: Instant) -> Option<Order> {
        if self.library_key(key, now) {
            return None;
        }
        #[cfg(feature = "bluetooth-setup")]
        self.setup_by_hand(true);
        let order = self.press(key, now);
        #[cfg(feature = "bluetooth-setup")]
        self.setup_by_hand(false);
        order
    }

    pub(in crate::tv) fn library_hid(&mut self, input: Event, now: Instant) -> bool {
        match input {
            Event::Key(key, Press::Down) => self.library_key(key, now),
            Event::Key(key, _) => self.library_open() && self.library_owns(key),
            _ => self.library_open(),
        }
    }

    pub(in crate::tv) fn library_owns(&self, key: Key) -> bool {
        matches!(
            self.meaning(key),
            Key::Up | Key::Down | Key::Left | Key::Right | Key::Ok | Key::Back
        )
    }

    pub(in crate::tv) fn leave_library_for(&mut self, key: Key, now: Instant) {
        if self.library_open()
            && matches!(
                self.meaning(key),
                Key::Off
                    | Key::Power
                    | Key::Home
                    | Key::Exit
                    | Key::Menu
                    | Key::Input
                    | Key::Socket(_)
                    | Key::Link
                    | Key::PictureMode
                    | Key::Size
                    | Key::Listen
            )
        {
            self.show_library(None, now);
        }
    }

    fn library_key(&mut self, key: Key, now: Instant) -> bool {
        if !self.library_owns(key) {
            return false;
        }
        let key = self.meaning(key);
        let Some(panel) = self.library_panel() else {
            if key != Key::Ok
                || !self.library_clear()
                || !self.hub.as_ref().is_some_and(|v| {
                    v.player.as_ref().is_some_and(|p| p.name == "settings")
                        && v.row().is_some_and(|r| r.id == LINK)
                })
            {
                return false;
            }
            if self.library_ready() && !self.player_has_media() {
                self.read_library(now);
            }
            return true;
        };
        if panel.ready.is_none_or(|at| at > now) || now >= panel.until {
            return true;
        }
        if !self.library_clear()
            || self.player_has_media()
            || (key == Key::Ok && !self.library_ready())
        {
            return true;
        }
        let selected = panel.focus;
        let count = match &panel.screen {
            Screen::List(phones) => phones.len() + 1,
            Screen::Confirm { .. } => 2,
            Screen::Waiting { .. } => return true,
        };
        let focus = match key {
            Key::Up | Key::Left => Some(selected.saturating_sub(1)),
            Key::Down | Key::Right => Some((selected + 1).min(count - 1)),
            _ => None,
        };
        if let Some(focus) = focus {
            if focus != selected
                && let Some(v) = &mut self.hub
                && let Some(panel) = v.player.as_mut().and_then(|p| p.library.as_mut())
            {
                panel.focus = focus;
                if matches!(panel.screen, Screen::List(_)) {
                    panel.until = now + ANSWER;
                }
                v.presented = false;
                self.hub_ticket = self.hub_ticket.wrapping_add(1);
            }
            return true;
        }
        let next = match (&panel.screen, key) {
            (Screen::Confirm { asked: false, .. }, Key::Back) => {
                self.read_library(now);
                return true;
            }
            (_, Key::Back) => None,
            (Screen::List(phones), Key::Ok) => {
                phones.get(selected).cloned().map(|phone| Screen::Confirm {
                    phone,
                    asked: false,
                })
            }
            (Screen::Confirm { asked: false, .. }, Key::Ok) if selected == 0 => {
                self.read_library(now);
                return true;
            }
            (Screen::Confirm { phone, asked }, Key::Ok) => {
                let (page, choice) = if selected == 0 {
                    (REFUSE, Choice::Action)
                } else {
                    (LIST, Choice::Switch(!phone.allowed))
                };
                let order = Request::Choose {
                    page: page.into(),
                    row: phone.alias.clone(),
                    choice,
                };
                Some(Screen::Waiting {
                    order,
                    reload: !asked,
                })
            }
            _ => return true,
        };
        self.show_library(next, now);
        true
    }

    pub(in crate::tv) fn library_order(ask: &Ask) -> bool {
        let page = match &ask.order {
            Request::Page(page) | Request::Choose { page, .. } => page,
        };
        ask.part == &PHONE_CONTROL && matches!(page.as_str(), LIST | REFUSE)
    }

    // The phone guest has one FIFO. Keep exactly one order outstanding
    // even if the user exits before the reply or switches the TV off.
    pub(in crate::tv) fn send_library(&mut self) -> Option<Ask> {
        let Screen::Waiting { order, .. } = &self.library_panel()?.screen else {
            return None;
        };
        if self.library_wait.is_some() || !self.library_clear() || self.player_has_media() {
            return None;
        }
        let order = order.clone();
        self.library_wait = Some(order.clone());
        Some(Ask {
            part: &PHONE_CONTROL,
            order,
        })
    }

    pub(in crate::tv) fn hear_library(&mut self, reply: &Reply, now: Instant) -> bool {
        if !Self::library_order(&reply.ask) {
            return false;
        }
        if self.library_wait.as_ref() != Some(&reply.ask.order) {
            return true;
        }
        self.library_wait = None;
        self.check_library(now);
        let Some(Screen::Waiting { order, reload }) = self.library_panel().map(|p| &p.screen)
        else {
            return true;
        };
        if order != &reply.ask.order {
            return true;
        }
        let lines = reply.lines.as_deref().filter(|lines| {
            let answer = Answer::read(lines);
            answer.why.is_none() && answer.go.as_deref().is_none_or(|go| go == LIST)
        });
        if lines.is_some() && matches!(order, Request::Choose { .. }) {
            if *reload {
                self.read_library(now);
            } else {
                self.show_library(None, now);
            }
            return true;
        }
        let page = lines.and_then(|lines| Page::read(lines, LIST));
        let phones = page.and_then(|page| {
            page.rows
                .into_iter()
                .map(|row| {
                    let Value::Switch(allowed) = row.value else {
                        return None;
                    };
                    Phone::read(&row.id, &row.title, allowed)
                })
                .collect::<Option<Vec<_>>>()
        });
        self.show_library(phones.map(Screen::List), now);
        if !self.library_open() {
            self.say(FAILED, now);
        }
        true
    }
}
