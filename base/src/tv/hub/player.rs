// SPDX-License-Identifier: GPL-2.0-or-later
//! Player uses Hub's list and keys but never its socket. Only a row
//! inserted by Base can start a visit, after the app lock if present.
//! A fresh connection acknowledges it before the first page request.
//! `movie` has what plays, `posters` the pictures of the visit and `photo` the one on the whole screen.
use super::{
    Answer, Choice, Key, Move, PLAYER, Page, Pending, Place, Reply, Request, Row, Tv, Value,
};
use crate::keyboard::{Keyboard, Typed};
use crate::keys::Button;
use lumo_line::{
    hub,
    player::{self, FILM, ROOT, TRACKS},
};
use std::time::{Duration, Instant};

mod launch;
pub(in crate::tv) use launch::{Begin, Launch};
mod library;
mod litefin;
mod movie;
mod photo;
mod posters;
mod skip;
mod unfinished;
pub use movie::Picture;
pub use photo::{Photo, Words as PhotoWords};

pub(in crate::tv) use unfinished::Unfinished;

pub(super) const LINK: &str = "tv.player";
const HELP: &str = "Films, series and music from your Jellyfin server, music from Navidrome and photos from Immich.";
const UNAVAILABLE: &str = "Lumo Player is unavailable. Try again from Lumo Hub.";
// The guest thread waits ten seconds for a remote page. A local
// connection to a running process should arrive considerably sooner.
const PAGE: Duration = Duration::from_secs(11);
const LOGIN: Duration = Duration::from_secs(2);

#[derive(Clone, Debug)]
pub(super) struct Visit {
    movie: movie::Session,
    posters: posters::Posters,
    photo: Option<photo::Show>,
    /// A cut-off title cannot bypass the picker or open in a different source.
    unfinished: Option<Unfinished>,
    /// The page that comes next is another part of this list and takes its place.
    beside: bool,
    pub(super) ticket: u64,
    // Changes of source invalidate phones without reopening Player.
    library_ticket: u64,
    pub(super) opening: Option<Instant>,
    pub(super) poll: Option<Instant>,
    apps: Page,
    focus: Option<usize>,
    pub(super) name: String,
    // The local source page or a checked phone selection sets this.
    // Neither a title nor the opaque page token identifies a drive.
    usb: bool,
    pub(super) history: Vec<Place>,
    typing: Option<Editor>,
    library: Option<Box<library::Panel>>,
    library_shown: Option<Instant>,
    litefin: litefin::Offer,
}

#[derive(Clone, Debug)]
struct Editor {
    row: String,
    keyboard: Keyboard,
    shown: bool,
}

impl Visit {
    pub(super) fn presented(&mut self, picture: Option<&Picture>) {
        if self.library.is_some() {
            return;
        }
        self.movie.present(&self.name, picture);
    }
}

impl super::Visit {
    fn layout(&self) -> Option<crate::view::PlayerLayout> {
        crate::view::PlayerLayout::read(&self.player.as_ref()?.name, &self.page)
    }

    /// The local panel check can distinguish a review from a discovered server.
    pub(super) fn offers_address(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|p| p.litefin == litefin::Offer::Shown)
            && self.row().is_some_and(|r| r.id == litefin::ROW)
    }

    pub(super) fn offer_player(&mut self, enabled: bool) {
        self.page.rows.retain(|r| r.id != LINK);
        if enabled {
            self.page.rows.push(
                Row::new(
                    LINK,
                    player::NAME,
                    Value::Page {
                        id: LINK.into(),
                        summary: "Films, music and photos".into(),
                    },
                )
                .with_help(HELP),
            );
        }
    }

    fn code_page(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.name == ROOT)
            && self
                .page
                .rows
                .iter()
                .any(|r| r.id == "code" && matches!(r.value, Value::Fact(_)))
            && self
                .page
                .rows
                .iter()
                .any(|r| r.id == "cancel" && r.value == Value::Action)
    }

    // Checking for approval keeps the code and its controls on screen.
    // All choices, including a cancellation already sent, still block.
    fn checking_code(&self) -> bool {
        matches!(&self.pending, Some(Pending { request: Request::Page(address), .. })
            if self.code_page() && self.player.as_ref().is_some_and(|p|
                player::read_address(address) == Some((p.ticket, ROOT))))
    }

    pub(super) fn busy(&self) -> bool {
        self.pending.is_some() && !self.checking_code()
            || self.player.as_ref().is_some_and(|p| p.opening.is_some())
    }

    fn accept_player_page(&mut self, name: &str, page: Page, now: Instant) {
        let current = self.row().map(|r| r.id.clone());
        let Some(p) = &mut self.player else { return };
        let is_beside = std::mem::take(&mut p.beside);
        let keep = if p.name == name {
            current
        } else if let Some(index) = p.history.iter().rposition(|place| place.name == name) {
            // Back, a completed track choice or a return after sign-in.
            p.history.truncate(index + 1);
            p.history.pop().and_then(|place| place.row)
        } else if is_beside {
            // The page before has a row for each part.
            if let Some(place) = p.history.last_mut() {
                place.row = Some(name.into());
            }
            None
        } else {
            if name == ROOT {
                p.history.clear();
            } else if !p.name.is_empty() {
                p.history.push(Place {
                    name: p.name.clone(),
                    row: current,
                });
            }
            None
        };
        // A refreshed search should land on a result, even if the
        // Search Again button survived. Show a failed connection's
        // explanation before the still-editable address. Films and books
        // offer Resume above Play from Beginning after a stop. Keep an
        // explicit chapter or song selection when the list comes back.
        let prefer_first = page.rows.first().is_some_and(|row| {
            name == player::browse::Source::Usb.page() && keep.as_deref() == Some("retry")
                || name == "servers" && row.id.starts_with("server.")
                || matches!(name, ROOT | "setup") && row.id == "reconnect"
                || (name.starts_with("title.") || name.starts_with("list."))
                    && keep.as_deref() == Some("play")
                    && row.id == "resume"
        });
        let at = keep
            .filter(|_| !prefer_first)
            .and_then(|id| page.rows.iter().position(|row| row.id == id))
            .or_else(|| {
                page.rows
                    .iter()
                    .position(|r| matches!(r.value, Value::Pick { chosen: true, .. }))
            });
        self.focus = Some(at.unwrap_or(0));
        p.litefin = litefin::Offer::for_page(name, &page);
        p.name = name.into();
        p.movie.page(name);
        p.poll = if name == ROOT && page.rows.iter().any(|r| r.id == "code") {
            Some(now + LOGIN)
        } else if name == ROOT && page.rows.len() == 1 && page.rows[0].id == "refresh" {
            Some(now)
        } else {
            None
        };
        self.page = page;
        self.presented = false;
        self.go_on_with_photos();
    }
}

impl Tv {
    /// A local owner can finish linking Jellyfin away from the panel.
    /// Return only the public digits on the current approval page. The
    /// separate sign-in secret stays in Player. Never add this to a
    /// general display report or a network order.
    pub(in crate::tv) fn quick_connect_code(&self) -> Option<&str> {
        if self.foreground().as_deref() != Some(player::ID)
            || self.player_has_media()
            || self.hub_locked()
            || self.settings.app_locked("player")
            || self.notice().is_some()
            || self.shows_volume()
        {
            return None;
        }
        let visit = self.hub.as_ref()?;
        let [first, leave] = visit.page.rows.as_slice() else {
            return None;
        };
        if !visit.code_page() || first.id != "code" || leave.id != "cancel" {
            return None;
        }
        let Value::Fact(digits) = &first.value else {
            return None;
        };
        (digits.len() == 6 && digits.bytes().all(|c| c.is_ascii_digit())).then_some(digits)
    }

    pub fn player_visit(&self) -> Option<u64> {
        Some(self.hub.as_ref()?.player.as_ref()?.ticket)
    }

    pub(super) fn open_player(&mut self, now: Instant) {
        if !self.player_enabled() {
            return;
        }
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        if !matches!(visit.name.as_str(), "apps" | super::ROOT)
            || visit.player.is_some()
            || visit.row().is_none_or(|row| row.id != LINK)
        {
            return;
        }
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        visit.player = Some(Visit {
            movie: movie::Session::default(),
            posters: posters::Posters::default(),
            photo: None,
            unfinished: self.unfinished.take(),
            beside: false,
            ticket: self.hub_ticket,
            library_ticket: self.hub_ticket,
            opening: Some(now + super::PATIENCE),
            poll: None,
            apps: visit.page.clone(),
            focus: visit.focus,
            name: String::new(),
            usb: false,
            history: vec![],
            typing: None,
            library: None,
            library_shown: None,
            litefin: litefin::Offer::None,
        });
        visit.presented = false;
    }

    pub fn player_ready(&mut self, ticket: u64, now: Instant) {
        let Some(p) = self.hub.as_mut().and_then(|v| v.player.as_mut()) else {
            return;
        };
        if p.ticket == ticket
            && let Some(deadline) = p.opening.take()
        {
            if now >= deadline {
                self.player_failed(ticket, now);
            } else {
                self.ask_player(ROOT, None, now);
            }
        }
    }

    pub fn player_failed(&mut self, ticket: u64, now: Instant) {
        if self.player_visit() == Some(ticket) {
            self.close_player();
            self.say(UNAVAILABLE, now);
        }
    }

    pub(in crate::tv) fn close_player(&mut self) {
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        let Some(p) = visit.player.take() else { return };
        visit.pending = None;
        visit.page = p.apps;
        visit.focus = p.focus;
        visit.card_keep();
        visit.read_web = true;
        visit.presented = false;
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
    }

    pub(in crate::tv) fn check_player(&mut self) {
        if !self.player_enabled() {
            self.close_player();
        }
        if let Some(visit) = self.hub.as_mut()
            && matches!(visit.name.as_str(), "apps" | super::ROOT | "edit")
            && visit.player.is_none()
            && visit.web.is_none()
            && visit.account.is_none()
            && visit.locks.is_none()
        {
            visit.review = None;
            visit.card_keep();
            visit.read_web = true;
            visit.presented = false;
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        }
    }

    pub(super) fn ask_player(
        &mut self,
        name: &str,
        choice: Option<(String, Choice)>,
        now: Instant,
    ) {
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        // Only Cancel may replace a poll. A late Page reply cannot match
        // the pending Choose in hear_player.
        let cancel =
            name == ROOT && matches!(&choice, Some((row, Choice::Action)) if row == "cancel");
        if visit.busy() || visit.pending.is_some() && !cancel {
            return;
        }
        let Some(p) = visit.player.as_mut() else {
            return;
        };
        p.movie.leaving(name);
        p.beside = false;
        p.poll = None;
        let page = player::address(p.ticket, name);
        let request = match choice {
            Some((row, choice)) => Request::Choose { page, row, choice },
            None => Request::Page(page),
        };
        // The visit and the page stack identify destinations here.
        // Hub's moves are for Hub replies only.
        visit.pending = Some(Pending {
            request,
            sent: false,
            step: Move::Refresh,
            until: now + PAGE,
        });
        if !visit.checking_code() {
            visit.presented = false;
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        }
    }

    pub(super) fn hear_player(&mut self, reply: &Reply, now: Instant) -> bool {
        if reply.ask.part != &PLAYER {
            return false;
        }
        let address = match &reply.ask.order {
            Request::Page(id) | Request::Choose { page: id, .. } => id,
        };
        if address.is_empty() {
            return false;
        } // System settings
        let Some((ticket, name)) = player::read_address(address) else {
            return true;
        };
        if self.player_visit() != Some(ticket) {
            return true;
        }
        let live = self.library_ticket();
        let Some(visit) = self.hub.as_mut() else {
            return true;
        };
        let Some(pending) = &visit.pending else {
            return true;
        };
        if !pending.sent || reply.ask.order != pending.request {
            return true;
        }
        if now >= pending.until {
            self.player_failed(ticket, now);
            return true;
        }
        visit.pending = None;
        if let Some(title) = visit.player.as_mut().and_then(|p| p.movie.reload()) {
            self.ask_player(&title, None, now);
            return true;
        }
        let Some(lines) = &reply.lines else {
            self.player_failed(ticket, now);
            return true;
        };
        let answer = Answer::read(lines);
        if let Some(why) = answer.why {
            if visit.code_page()
                && matches!(&reply.ask.order, Request::Choose { row, .. } if row == "cancel")
            {
                // Approval or expiry may have removed Cancel before Player
                // received it. Read the current page without signing out.
                self.ask_player(ROOT, None, now);
                return true;
            }
            if visit.player.as_ref().is_some_and(|p| p.name.is_empty()) {
                self.close_player();
            }
            self.say(if why.is_empty() { UNAVAILABLE } else { &why }, now);
            return true;
        }
        let beside = visit.player.as_ref().is_some_and(|p| p.beside);
        if beside
            && visit
                .player
                .as_ref()
                .is_some_and(|p| !launch::beside(&p.name, answer.go.as_deref().unwrap_or(name)))
        {
            self.player_failed(ticket, now);
            return true;
        }
        let first = !beside
            && launch::private(name)
            && visit
                .player
                .as_ref()
                .is_some_and(|p| p.name != name && !p.history.iter().any(|h| h.name == name));
        if first && answer.go.as_deref().is_some_and(|next| next != name) {
            return true;
        }
        let name = answer.go.as_deref().unwrap_or(name);
        if name == FILM
            && let Some(p) = &mut visit.player
            && p.movie.close_pages()
        {
            visit.presented = false;
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
            return true;
        }
        let Some(mut page) = Page::read(lines, address).filter(|page| {
            hub::valid(name)
                && !page.title.is_empty()
                && !page.rows.is_empty()
                && page.rows.iter().all(|row| {
                    hub::valid(&row.id)
                        && row.id != library::LINK
                        && !row.title.is_empty()
                        && match &row.value {
                            Value::Page { id, .. } => hub::valid(id),
                            Value::Switch(_) => false,
                            _ => true,
                        }
                })
        }) else {
            self.player_failed(ticket, now);
            return true;
        };
        // A canceled launch cannot replace the current page with a
        // late answer. Reloads of an already shown page remain ordinary.
        let target = self
            .library_jobs
            .focus(live, self.hub_ticket, visit.focus, name, &page, now);
        if first && target.is_none() {
            return true;
        }
        let source = player::browse::Source::read(name);
        let is_signed_in =
            (name == ROOT || source.is_some()) && page.rows.iter().any(|row| row.id == "search");
        let picker = name == ROOT && page.summary == player::browse::Section::Sources.label();
        let unfinished = visit.player.as_mut().and_then(|p| {
            // Never go through setup or a sign-out to an old account's
            // title. Keep it only while the matching source is offered.
            if picker
                && p.unfinished
                    .as_ref()
                    .and_then(|film| film.source)
                    .is_some_and(|s| {
                        page.rows
                            .iter()
                            .any(|r| matches!(&r.value, Value::Page {id,..} if id==s.page()))
                    })
            {
                return None;
            }
            p.unfinished
                .take()
                .filter(|film| film.source == source)
                .and_then(|film| film.page(now))
        });
        if name == "settings"
            && self
                .parts
                .contains(&&crate::settings::general::PHONE_CONTROL)
        {
            library::offer(&mut page);
        }
        visit.accept_player_page(name, page, now);
        if let Some((i, usb)) = target
            && let Some(p) = &mut visit.player
        {
            // A phone can pick a different source. Back must not
            // lead through the previous source's private pages.
            p.history.clear();
            p.usb = usb;
            p.history.push(Place {
                name: ROOT.into(),
                row: None,
            });
            visit.focus = Some(i);
        } else if (name == ROOT || source.is_some())
            && let Some(p) = &mut visit.player
        {
            p.usb = source == Some(player::browse::Source::Usb);
        }
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        if let Some(page) = unfinished.filter(|_| is_signed_in) {
            self.ask_player(&page, None, now);
        }
        true
    }

    fn back_player(&mut self, now: Instant) {
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        if !visit.busy()
            && let Some(p) = &mut visit.player
            && p.name == TRACKS
            && p.movie.close_pages()
        {
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
            visit.presented = false;
            return;
        }
        if !visit.busy() && visit.code_page() {
            self.ask_player(ROOT, Some(("cancel".into(), Choice::Action)), now);
            return;
        }
        let previous = visit.player.as_ref().and_then(|p| p.history.last());
        if !visit.busy()
            && let Some(place) = previous
        {
            let name = place.name.clone();
            self.ask_player(&name, None, now);
        } else {
            // Even an unresponsive server cannot hold the viewer here.
            self.close_player();
        }
    }

    pub(super) fn player_key(&mut self, key: Key, linear: bool, now: Instant) {
        if self.library_open()
            || self.pin.is_some()
            || self.movie_key(key, now)
            || self.photo_key(key, now)
        {
            return;
        }
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        if key == Key::Back {
            self.back_player(now);
            return;
        }
        if visit.busy() || self.pin.is_some() {
            return;
        }
        if matches!(key, Key::Up | Key::Down | Key::Right | Key::Left) {
            let before = visit.focus;
            let jump = !linear && matches!(key, Key::Left | Key::Right);
            if !linear
                && let Some(layout) = visit.layout()
                && let Some(i) = visit.focus
            {
                visit.focus = Some(layout.moved(i, key));
            } else if jump && let Some(i) = visit.focus {
                let last = visit.page.rows.len().saturating_sub(1);
                visit.focus = Some(if key == Key::Left {
                    i.saturating_sub(7)
                } else {
                    (i + 7).min(last)
                });
            } else {
                visit.move_focus(key, linear);
            }
            if visit.focus != before {
                visit.presented = false;
                self.hub_ticket = self.hub_ticket.wrapping_add(1);
            }
            return;
        }
        if key != Key::Ok || !visit.presented {
            return;
        }
        let Some(row) = visit.row().cloned() else {
            self.back_player(now);
            return;
        };
        if !row.obstacle.is_empty() {
            self.say(&row.obstacle, now);
            return;
        }
        let Some(p) = &mut visit.player else { return };
        if row.id == library::LINK {
            // Only a fresh controller or physical key can open this page.
            return;
        }
        if row.id == litefin::ROW {
            // The program cannot request a review by putting this ID on its own row.
            if p.litefin == litefin::Offer::Shown {
                p.litefin = litefin::Offer::Review;
                visit.presented = false;
                self.hub_ticket = self.hub_ticket.wrapping_add(1);
            }
            return;
        }
        match row.value {
            _ if [player::NEXT, player::BEFORE].contains(&&*row.id) => {
                self.open_part(row.id == player::BEFORE, now);
            }
            Value::Page { id, .. } if p.history.len() < 24 => self.ask_player(&id, None, now),
            Value::Page { .. } => self.say("Go back before opening another page.", now),
            Value::Text(q) => {
                let mut keyboard =
                    Keyboard::new(&q.title, q.secret, q.shortest..=q.longest).with(&q.text);
                // Both a discovery suggestion and a failed address
                // can be accepted, corrected or replaced from the phone.
                if row.id == "address" || p.name == "servers" && row.id.starts_with("server.") {
                    keyboard.review_address();
                }
                p.typing = Some(Editor {
                    row: row.id,
                    keyboard,
                    shown: false,
                });
                visit.presented = false;
                self.hub_ticket = self.hub_ticket.wrapping_add(1);
            }
            Value::Action | Value::Pick { .. } => {
                let name = p.name.clone();
                self.ask_player(&name, Some((row.id, Choice::Action)), now);
            }
            Value::Leave => self.back_player(now),
            Value::Photo(_) => self.open_photo(now),
            Value::Fact(_) | Value::Switch(_) => {}
        }
    }

    pub(in crate::tv) fn player_keyboard(&self) -> Option<&Keyboard> {
        if self.choice.is_some()
            || self.menu.is_some()
            || self.pin.is_some()
            || self.asleep
            || self.listening
        {
            return None;
        }
        Some(
            &self
                .hub
                .as_ref()?
                .player
                .as_ref()?
                .typing
                .as_ref()?
                .keyboard,
        )
    }

    /// The editor hides the Hub. Acknowledge just this editor, never the
    /// page or a shortcut behind it, and ignore superseded draws.
    pub(crate) fn player_editor_shown(&mut self, scene: &crate::view::Scene, keyboard: &Keyboard) {
        let Some(frame) = &scene.hub else { return };
        if frame.ticket != self.hub_ticket
            || frame.covered
            || frame.pending
            || self.player_keyboard() != Some(keyboard)
        {
            return;
        }
        if let Some(editor) = self
            .hub
            .as_mut()
            .and_then(|v| v.player.as_mut())
            .and_then(|p| p.typing.as_mut())
        {
            editor.shown = true;
        }
    }

    pub(in crate::tv) fn player_edit(&mut self, event: crate::hid::Event, now: Instant) -> bool {
        self.hub
            .as_mut()
            .and_then(|v| v.player.as_mut())
            .and_then(|p| p.typing.as_mut())
            .is_some_and(|e| e.keyboard.edit(event, now))
    }

    pub(in crate::tv) fn player_take_text(&mut self, text: &str, now: Instant) -> bool {
        if self.player_keyboard().is_none() {
            return false;
        }
        let Some(editor) = self
            .hub
            .as_mut()
            .and_then(|v| v.player.as_mut())
            .and_then(|p| p.typing.as_mut())
        else {
            return false;
        };
        editor.keyboard.take(text, now);
        true
    }

    pub(in crate::tv) fn player_typing_key(
        &mut self,
        key: Key,
        held: Option<Duration>,
        now: Instant,
    ) -> bool {
        if self.player_keyboard().is_none() || key == Key::Exit {
            return false;
        }
        let Some(visit) = self.hub.as_mut() else {
            return false;
        };
        let Some(p) = visit.player.as_mut() else {
            return false;
        };
        let Some(editor) = &mut p.typing else {
            return false;
        };
        // A held key or another OK in the batch that opened review must
        // never submit the address before the viewer has seen it.
        if editor.keyboard.reviews_address()
            && matches!(key, Key::Ok | Key::Button(Button::Input))
            && (!editor.shown || held.is_some())
        {
            return true;
        }
        if let Some(done) = editor.keyboard.press(key, held, now) {
            let id = editor.row.clone();
            p.typing = None;
            visit.presented = false;
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
            if let Typed::Done(text) = done {
                let name = p.name.clone();
                self.ask_player(&name, Some((id, Choice::Text(text))), now);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
