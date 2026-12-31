// SPDX-License-Identifier: GPL-2.0-or-later
//! A paired shortcut can point at one enabled row of Apps. It cannot
//! supply an action, a page address or permission. A second request
//! can press that row once, after the display confirms this ticket.
use super::{Move, PATIENCE, ROOT, Tv, Value, Visit, hub, player, services};
use lumo_line::player::ID;
use std::time::Instant;

#[derive(Clone, Debug)]
pub(super) struct Shortcut {
    pub(super) ticket: u64,
    pub(super) until: Instant,
    pub(super) frame: u64,
    id: String,
    // Only the home page, Manage apps or the page with all streaming apps can be here. Never put a second shortcut,
    // a keyboard, a movie or an account in the saved page.
    previous: Option<Box<Visit>>,
}

impl Shortcut {
    pub(super) fn id(&self) -> &str {
        &self.id
    }
}

impl Visit {
    pub(in crate::tv) fn forget_shortcut(&mut self) {
        self.shortcut = None;
    }

    fn destination(&self, id: &str, tv: &Tv) -> Option<usize> {
        if self.name != ROOT || self.read_web || self.busy() {
            return None;
        }
        let wanted = if id == ID { player::LINK } else { id };
        let mut matches = self
            .page
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.id == wanted);
        let (index, row) = matches.next()?;
        if matches.next().is_some() || !row.obstacle.is_empty() || self.needs_pin(tv, row) {
            return None;
        }
        let Value::Page { id: target, .. } = &row.value else {
            return None;
        };
        let allowed = if id == ID {
            target == player::LINK && tv.player_enabled()
        } else if let Some(package) = id.strip_prefix("app.") {
            // Only the initial position. A guest cannot alias another
            // package, a counter action or an install as this shortcut.
            target == &format!("run.{package}.0.0.0")
        } else {
            target == super::web::LINK && self.web_offers.contains(&row.id)
        };
        allowed.then_some(index)
    }
}

impl Tv {
    /// An open streaming app closes for this, as with Home: a phone that asks for an app wants to
    /// leave the other one. If nothing comes of the request, Hub's first page is there.
    pub(in crate::tv) fn prepare_shortcut(&mut self, id: &str, now: Instant) -> bool {
        let key = if id == ID { "player" } else { id };
        let leaves = self.service_open().is_some();
        if !hub::program(id)
            || id == hub::ID
            || !self.has_hub()
            || self.hub_locked()
            || self.settings.app_locked(key)
            || (id == ID && !self.player_enabled())
            || self.held.is_some()
            || self.foreground().is_none()
            || self.hub.as_ref().is_some_and(|v| {
                v.shortcut.is_some()
                    || !matches!(v.name.as_str(), ROOT | "apps" | services::ALL)
                    || v.player.is_some()
                    || v.has_app() && !leaves
                    || v.read_web
            })
        {
            return false;
        }
        let previous = self.hub.take().filter(|_| !leaves);
        self.select_hub(now);
        self.hub = Some(Box::new(Visit {
            visible: previous.is_some(),
            ..Visit::default()
        }));
        self.request_hub(ROOT, Move::Enter, None, now);
        let ticket = self.hub_ticket;
        let visit = self.hub.as_mut().unwrap();
        visit.shortcut = Some(Shortcut {
            ticket,
            frame: ticket,
            until: now + PATIENCE,
            id: id.into(),
            previous,
        });
        true
    }

    pub(in crate::tv) fn shortcut(&self) -> Option<(u64, bool)> {
        let visit = self.hub.as_ref()?;
        let request = visit.shortcut.as_ref()?;
        let confirmed = self.hub_ready()
            && visit.visible
            && !visit.read_web
            && request.frame == self.hub_ticket;
        Some((request.ticket, confirmed))
    }

    /// Runs after the local inventory has joined the Hub rows.
    pub(super) fn focus_shortcut(&mut self) {
        let Some(visit) = &self.hub else { return };
        let Some(request) = &visit.shortcut else {
            return;
        };
        if request.frame != self.hub_ticket {
            self.cancel_shortcut();
            return;
        }
        let Some(index) = visit.destination(&request.id, self) else {
            self.cancel_shortcut();
            return;
        };
        let visit = self.hub.as_mut().unwrap();
        // Invalidate a draw from before the local rows arrived, even
        // when the first row happens to have the requested position.
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        visit.shortcut.as_mut().unwrap().frame = self.hub_ticket;
        visit.focus = Some(index);
        visit.presented = false;
    }

    pub(in crate::tv) fn cancel_shortcut(&mut self) {
        if let Some(request) = self.hub.as_mut().and_then(|v| v.shortcut.take()) {
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
            if let Some(mut previous) = request.previous {
                previous.presented = false;
                self.hub = Some(previous);
            } else {
                self.home_hub(Instant::now());
            }
        }
    }

    pub(in crate::tv) fn take_shortcut(&mut self, id: &str, ticket: &str, now: Instant) -> bool {
        let Some(visit) = &self.hub else { return false };
        let Some(request) = &visit.shortcut else {
            return false;
        };
        if id != request.id || ticket != request.ticket.to_string() {
            return false;
        }
        if self.shortcut() != Some((request.ticket, true))
            || now >= request.until
            || !self.screen_on()
            || !self.has_hub()
            || self.hub_locked()
            || visit.focus.is_none()
            || visit.destination(id, self) != visit.focus
        {
            self.cancel_shortcut();
            return false;
        }
        self.hub.as_mut().unwrap().shortcut = None;
        self.choose_during_cast(now);
        self.follow_hub(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest::Reply;
    use crate::keys::Key;
    use crate::screen::scene;
    use crate::settings::{
        Settings,
        general::{HUB, NETWORK, PLAYER},
    };
    use lumo_line::{
        page::{Order, Page, Row},
        web::App,
    };

    fn tv(now: Instant) -> Tv {
        let mut tv = Tv::new(Settings::default(), now);
        tv.found(vec![&HUB, &NETWORK, &PLAYER]);
        tv
    }

    fn row(id: &str, target: &str) -> Row {
        Row::new(
            id,
            "Open",
            Value::Page {
                id: target.into(),
                summary: String::new(),
            },
        )
    }

    fn reply(tv: &mut Tv, mut rows: Vec<Row>, now: Instant) {
        let ask = tv.ask_hub().unwrap();
        let Order::Page(address) = &ask.order else {
            panic!()
        };
        assert!(address.ends_with("/watch"));
        rows.extend([
            row("store", "store"),
            row("inputs", "devices"),
            row("settings", "tools"),
        ]);
        let page = Page {
            title: "Apps and inputs".into(),
            rows,
            ..Page::default()
        };
        let lines = Some(ask.order.answer(Ok(page.lines(address))));
        tv.hear_hub(&Reply { ask, lines }, now);
    }

    fn prepare(tv: &mut Tv, id: &str, now: Instant) -> String {
        assert!(tv.prepare_shortcut(id, now));
        let (ticket, ready) = tv.shortcut().unwrap();
        assert!(!ready);
        reply(tv, vec![], now);
        tv.web_offers(Some(&[App {
            id: "photos".into(),
            name: "Photos".into(),
            saved_login: false,
            enabled: true,
            online: false,
        }]));
        tv.presented(&scene(tv, false));
        assert_eq!(tv.shortcut(), Some((ticket, true)));
        assert_eq!(tv.foreground(), None);
        ticket.to_string()
    }

    #[test]
    fn a_local_receipt_must_postdate_inventory_and_match_the_entry_page() {
        let now = Instant::now();
        let mut t = tv(now);
        let id = "app.scores";
        for bad in [
            "run.other.0.0.0",
            "run.scores.0.1.0",
            "do.x.install.scores",
            "tv.return",
            "tv.web",
            "tv.account",
            "tv.hdmi1",
        ] {
            t.press(Key::Socket(crate::input::Input::HDMI_1), now);
            assert!(t.prepare_shortcut(id, now));
            reply(&mut t, vec![row(id, bad)], now);
            t.web_offers(None);
            assert!(
                t.shortcut().is_none()
                    && t.hub_selected()
                    && t.player_visit().is_none()
                    && t.web_visit().is_none(),
                "{bad}"
            );
        }
        t.press(Key::Socket(crate::input::Input::HDMI_1), now);
        assert!(t.prepare_shortcut(id, now));
        let ticket = t.shortcut().unwrap().0;
        reply(&mut t, vec![row(id, "run.scores.0.0.0")], now);
        let stale = scene(&t, false);
        t.web_offers(None);
        t.presented(&stale);
        assert_eq!(t.shortcut(), Some((ticket, false)));
        assert!(!t.take_shortcut(id, &ticket.to_string(), now));
        assert!(t.hub_selected() && t.player_visit().is_none() && t.web_visit().is_none());
    }

    #[test]
    fn only_local_offers_can_open_the_player_and_browser() {
        let now = Instant::now();
        let mut t = tv(now);
        assert!(t.prepare_shortcut("web.photos", now));
        reply(&mut t, vec![row("web.photos", "tv.web")], now);
        t.web_offers(None);
        assert!(t.hub_selected() && t.player_visit().is_none() && t.web_visit().is_none());
        t.press(Key::Socket(crate::input::Input::HDMI_1), now);
        let first = prepare(&mut t, "web.photos", now);
        assert!(!t.take_shortcut("web.other", &first, now));
        assert!(t.take_shortcut("web.photos", &first, now));
        assert!(t.web_visit().is_some());
        assert!(!t.take_shortcut("web.photos", &first, now));
        assert!(!t.prepare_shortcut(ID, now));
        t.press(Key::Back, now);
        t.release();
        t.web_offers(None);
        t.presented(&scene(&t, false));
        let next = prepare(&mut t, ID, now);
        assert!(!t.take_shortcut(ID, &first, now));
        assert!(t.take_shortcut(ID, &next, now));
        assert!(t.player_visit().is_some());
        assert!(t.foreground().is_none());
        assert!(!t.take_shortcut(ID, &next, now));
    }

    #[test]
    fn a_key_cover_timeout_or_new_lock_withdraws_the_request() {
        let now = Instant::now();
        for key in [Key::Back, Key::Menu, Key::Right, Key::Exit, Key::Off] {
            let mut t = tv(now);
            let ticket = prepare(&mut t, ID, now);
            t.press(key, now);
            assert!(!t.take_shortcut(ID, &ticket, now));
            assert!(t.player_visit().is_none());
        }
        let mut t = tv(now);
        let ticket = prepare(&mut t, ID, now);
        t.pass(now + PATIENCE);
        assert!(t.hub_selected() && t.player_visit().is_none() && t.web_visit().is_none());
        assert!(!t.take_shortcut(ID, &ticket, now + PATIENCE));
        let mut t = tv(now);
        let ticket = prepare(&mut t, ID, now);
        t.answer(r#"{"order":"pin","pin":"3141"}"#, now);
        assert!(!t.take_shortcut(ID, &ticket, now));
        assert!(!t.prepare_shortcut(ID, now));
        let mut t = tv(now);
        t.set_pin(Some("3141")).unwrap();
        for lock in ["player", "hub"] {
            let ticket = prepare(&mut t, ID, now);
            t.settings.lock_app(lock, true);
            assert!(!t.take_shortcut(ID, &ticket, now));
            assert!(!t.prepare_shortcut(ID, now));
            assert!(t.hub_selected() && t.player_visit().is_none() && t.web_visit().is_none());
            t.settings.lock_app(lock, false);
            t.press(Key::Socket(crate::input::Input::HDMI_1), now);
        }
        t.found(vec![&HUB]);
        for bad in [
            ID,
            "web.screen",
            "web.https://example.invalid",
            "run.x.0.1.0",
            "app.x.0.0.0",
            hub::ID,
            "hdmi1",
        ] {
            assert!(!t.prepare_shortcut(bad, now));
        }
        t.answer(r#"{"order":"do","path":"timers/blank_screen"}"#, now);
        assert!(!t.prepare_shortcut("app.scores", now));
        assert!(!t.screen_on());
    }
}
