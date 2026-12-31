// SPDX-License-Identifier: GPL-2.0-or-later
//! This state owns no process. Each visit to a web page has one fresh ticket,
//! independent of the changing presentation tickets for overlays and keys.
//! `streaming` has what is different for an app that draws on a layer of its own.
use super::{Key, Row, Tv, Value};
use crate::keyboard::{Keyboard, Typed};
use crate::view::WebView;
use lumo_line::page::Page;
use lumo_line::web::{App, CHECK, Frame, LIMIT, valid_id, valid_title};
use lumo_line::web::{Input as Command, MAX_TEXT};
use std::time::{Duration, Instant};

/// Where the card of an app leads. Only the local inventory makes it work, see `web_offers`.
pub(super) const LINK: &str = "tv.web";

/// A local confirmation sheet. Neither a web page nor the optional
/// Hub process can supply the target, confirmation or owner command.
#[derive(Clone, Debug)]
pub(super) struct Account {
    id: String,
    apps: Page,
    focus: Option<usize>,
    pending: Option<(u64, bool)>,
}

impl super::Visit {
    fn leave_account(&mut self) {
        if let Some(account) = self.account.take() {
            self.page = account.apps;
            self.focus = account.focus;
            self.presented = false;
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Visit {
    pub(super) ticket: u64,
    pub(super) keep_awake: bool,
    pub(super) until: Option<Instant>,
    id: String,
    key: Option<Command>,
    /// Whether somebody has pressed OK in this app.
    is_used: bool,
    back_inside: bool,
    typing: Option<Keyboard>,
    received: u32,
    shown: u32,
    graphics: crate::graphics::Status,
    picture: WebView,
}

impl Visit {
    pub(super) fn open(ticket: u64, row: &str, now: Instant) -> Self {
        Self {
            ticket,
            until: Some(now + Duration::from_secs(45)),
            keep_awake: false,
            id: row.strip_prefix("web.").unwrap_or_default().to_owned(),
            key: None,
            is_used: false,
            back_inside: false,
            typing: None,
            received: 0,
            shown: 0,
            graphics: crate::graphics::Status::default(),
            picture: WebView::Opening,
        }
    }
    pub(super) fn id(&self) -> &str {
        &self.id
    }

    /// The picture of the app is on the layer below from now on. False if that is nothing new.
    pub(super) fn show_below(&mut self) -> bool {
        self.until = None;
        self.received = 1;
        std::mem::replace(&mut self.picture, WebView::Below) != WebView::Below
    }

    pub(super) fn shown(&self) -> bool {
        self.shown != 0 && valid_id(&self.id)
    }

    pub(super) fn foreground(&self) -> Option<String> {
        self.shown().then(|| format!("web.{}", self.id))
    }

    pub(super) fn picture(&self) -> WebView {
        self.picture.clone()
    }
    pub(super) fn presented(&mut self, scene: Option<&WebView>) {
        // Movie ordinals come from the completed layer exchange.
        if scene == Some(&self.picture)
            && !matches!(scene, Some(WebView::Ready(f)) if f.video().is_some())
        {
            self.shown = self.received;
        }
    }
}

impl Tv {
    pub(crate) fn web_visit(&self) -> Option<u64> {
        self.hub.as_ref()?.web.as_ref().map(|web| web.ticket)
    }

    pub(crate) fn web_graphics(&mut self, status: crate::graphics::Status) {
        if let Some(web) = self.hub.as_mut().and_then(|v| v.web.as_mut())
            && status.visit == Some(web.ticket)
        {
            // A newer picture can already be queued. Count only a new
            // successful exchange and never advance to an unseen ordinal.
            if status.video > web.graphics.video
                && status.video_serial <= web.received
                && matches!(&web.picture, WebView::Ready(f) if f.video().is_some())
            {
                web.shown = web.shown.max(status.video_serial);
            }
            web.graphics = status;
        }
    }

    /// A Web page can continue on the canvas. A movie requires a
    /// renderer, even while paused. Ignore stale reports and startup.
    pub fn close_unplayable_video(&mut self, now: Instant) -> bool {
        let Some(web) = self.hub.as_ref().and_then(|v| v.web.as_ref()) else {
            return false;
        };
        if web.graphics.visit != Some(web.ticket)
            || !matches!(web.graphics.phase, None | Some("unavailable"))
            || !matches!(&web.picture, WebView::Ready(f) if f.video().is_some())
        {
            return false;
        }
        self.web_stopped(web.ticket, now);
        true
    }

    /// A narrow read for the owner. It never includes a field value, URL,
    /// account, image or keyboard contents.
    pub(in crate::tv) fn web_display(&self) -> lumo_line::json::Value {
        use lumo_line::json::Value;
        let visit = self.hub.as_ref();
        let app = visit.and_then(|visit| visit.web.as_ref());
        let graphics = app.map(|w| w.graphics).unwrap_or_default();
        Value::Object(vec![
            ("hub", self.has_hub().into()),
            ("selected", self.hub_selected().into()),
            ("page", visit.map(|v| v.name.as_str()).into()),
            (
                "focus",
                visit
                    .filter(|v| v.player.is_none())
                    .and_then(|v| v.row())
                    .map(|r| r.id.as_str())
                    .into(),
            ),
            ("app", app.map(|w| w.id.as_str()).into()),
            ("frames", i64::from(app.map_or(0, |w| w.shown)).into()),
            ("graphics", graphics.phase.unwrap_or("cpu").into()),
            ("motion_flips", i64::from(graphics.motion).into()),
            ("video_flips", i64::from(graphics.video).into()),
            ("video_redraws", i64::from(graphics.redraws).into()),
            ("cancelled", i64::from(graphics.cancelled).into()),
            ("keyboard", self.web_keyboard().is_some().into()),
            ("ready", self.hub_ready().into()),
        ])
    }
    pub fn needs_web_offers(&self) -> bool {
        self.hub.as_ref().is_some_and(|v| v.read_web)
    }

    /// Only this local inventory can open a web app. Rows received over the
    /// guest socket do not acquire that authority from a matching destination.
    pub fn web_offers(&mut self, installed: Option<&[App]>) {
        if self.needs_web_offers() {
            self.fill_apps(installed);
            self.focus_shortcut();
        }
    }

    fn fill_apps(&mut self, installed: Option<&[App]>) {
        if self.hub.as_ref().is_some_and(|visit| visit.on_services()) {
            return self.refresh_services();
        }
        let wanted = self.hub.as_ref().and_then(|visit| visit.shortcut.as_ref());
        let cards = self.cards_of_services(wanted.map(|shortcut| shortcut.id()));
        let (streaming, kept) = (&self.streaming, &self.streaming_kept);
        let has_pin = self.has_pin();
        let enabled = self.player_enabled();
        let desktop = self.offers_desktop();
        let Some(visit) = &mut self.hub else { return };
        if !std::mem::take(&mut visit.read_web)
            || !matches!(visit.name.as_str(), "apps" | super::ROOT | "edit")
            || visit.account.is_some()
            || visit.locks.is_some()
            || visit.player.is_some()
        {
            return;
        }
        // The inventory can come while the desktop is already back on the screen.
        if visit.has_cards() {
            let has_more = !streaming.is_empty();
            let apps = installed.unwrap_or_default();
            visit.fill_cards(enabled, desktop, apps, &cards, has_more);
            return;
        }
        // On returning from an app, its own logout may have removed the
        // saved session. Refresh only the rows we added to this page.
        let keep = visit.row().map(|row| row.id.clone());
        visit.page.rows.retain(|r| {
            !visit.web_offers.contains(&r.id)
                && r.id != super::locks::LINK
                && r.id != super::player::LINK
                && r.id != super::CARD
        });
        visit.web_offers.clear();
        let Some(apps) = installed else {
            visit.offer_streaming(streaming, kept);
            visit.offer_player(enabled);
            visit.offer_desktop(desktop);
            visit.offer_locks(has_pin);
            visit.put_streaming_last(streaming);
            visit.focus = visit.focus.filter(|&f| f < visit.page.rows.len());
            return;
        };
        let mut add = |name: &str, title: &str, detail: &str, help: &str| {
            let id = format!("web.{name}");
            if visit.page.rows.len() >= 24 || visit.page.rows.iter().any(|r| r.id == id) {
                return;
            }
            visit.web_offers.push(id.clone());
            visit.page.rows.push(Row {
                id,
                title: title.into(),
                help: help.into(),
                obstacle: String::new(),
                value: Value::Page {
                    id: LINK.into(),
                    summary: detail.into(),
                },
                art: String::new(),
                progress: None,
            });
        };
        add(
            CHECK,
            "Lumo Web Engine",
            "Screen check",
            "Check edges, shades and colors in a web page. Use the arrows and OK. Back returns to Apps.",
        );
        for app in apps.iter().filter(|a| a.enabled).take(LIMIT) {
            if valid_id(&app.id) && valid_title(&app.name) {
                add(
                    &app.id,
                    &app.name,
                    if app.online { "Online" } else { "Offline" },
                    if app.online {
                        "This app can use the network. Press OK on a text field to type. Back returns to Apps. Exit opens Lumo Hub."
                    } else {
                        "Runs offline in Lumo Web Engine. Use the arrows and OK. Back returns to Apps. Exit opens Lumo Hub."
                    },
                );
            }
        }
        for app in apps
            .iter()
            .filter(|a| a.saved_login && a.online)
            .take(LIMIT)
        {
            let id = format!("account.{}", app.id);
            if !matches!(app.id.as_str(), "litefin" | "immich-lite")
                || !valid_title(&app.name)
                || visit.page.rows.len() >= 24
                || visit.page.rows.iter().any(|r| r.id == id)
            {
                continue;
            }
            visit.web_offers.push(id.clone());
            visit.page.rows.push(Row {
                id,
                title: format!("{} sign-in", app.name),
                help: "Manage the sign-in saved on this TV. You can forget it even if the server is offline.".into(),
                obstacle: String::new(),
                value: Value::Page { id: "tv.account".into(), summary: "Saved".into() },
                art: String::new(),
                progress: None,
            });
        }
        visit.offer_streaming(streaming, kept);
        visit.offer_player(enabled);
        visit.offer_desktop(desktop);
        visit.offer_locks(has_pin);
        visit.put_streaming_last(streaming);
        if let Some(id) = keep {
            visit.focus = visit
                .page
                .rows
                .iter()
                .position(|r| r.id == id)
                .or_else(|| {
                    id.strip_prefix("account.").and_then(|name| {
                        visit
                            .page
                            .rows
                            .iter()
                            .position(|r| r.id == format!("web.{name}"))
                    })
                })
                .or_else(|| (!visit.page.rows.is_empty()).then_some(0));
        }
    }

    pub(super) fn review_account(&mut self, row: &str) {
        let Some(visit) = &mut self.hub else { return };
        let Some(id) = row.strip_prefix("account.") else {
            return;
        };
        let is_service = self.streaming_kept.iter().any(|kept| kept == id);
        let is_known = is_service || matches!(id, "litefin" | "immich-lite");
        if !is_known || !visit.web_offers.iter().any(|r| r == row) {
            return;
        }
        let (forget, explained) = match is_service {
            true => super::streaming::REMOVE,
            false => (
                "Forget sign-in",
                "Remove this sign-in from the TV. You’ll need to sign in again here. Other devices keep their sign-ins.",
            ),
        };
        let title = visit.row().map(|r| r.title.clone()).unwrap_or_default();
        let item = |id: &str, title: &str, help: &str| Row {
            id: id.into(),
            title: title.into(),
            help: help.into(),
            obstacle: String::new(),
            value: Value::Page {
                id: "tv.account".into(),
                summary: String::new(),
            },
            art: String::new(),
            progress: None,
        };
        let review = Page {
            title,
            rows: vec![
                item(
                    "keep",
                    "Keep signed in",
                    "Return to Manage apps without changing the saved sign-in.",
                ),
                item("forget", forget, explained),
            ],
            ..Default::default()
        };
        visit.account = Some(Account {
            id: id.into(),
            apps: std::mem::replace(&mut visit.page, review),
            focus: visit.focus,
            pending: None,
        });
        visit.focus = Some(0);
        visit.presented = false;
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
    }

    pub(super) fn account_key(&mut self, key: Key, linear: bool) {
        let Some(visit) = &mut self.hub else { return };
        let Some(account) = &mut visit.account else {
            return;
        };
        if account.pending.is_some() {
            return;
        }
        match key {
            Key::Left | Key::Right | Key::Up | Key::Down => visit.move_focus(key, linear),
            Key::Back => visit.leave_account(),
            Key::Ok if visit.presented && visit.focus == Some(1) => {
                account.pending = Some((self.hub_ticket.wrapping_add(1), false));
                visit.page.rows[1].help = "Removing this sign-in from the TV…".into();
            }
            Key::Ok if visit.presented => visit.leave_account(),
            _ => return,
        }
        visit.presented = false;
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
    }

    pub fn forget_command(&mut self) -> Option<(u64, String)> {
        let account = self.hub.as_mut()?.account.as_mut()?;
        let (ticket, sent) = account.pending.as_mut()?;
        (!std::mem::replace(sent, true)).then(|| (*ticket, account.id.clone()))
    }

    pub fn forget_result(&mut self, ticket: u64, ok: bool, now: Instant) {
        let Some(visit) = &mut self.hub else { return };
        if visit.account.as_ref().and_then(|a| a.pending) != Some((ticket, true)) {
            return;
        }
        visit.leave_account();
        visit.read_web = true;
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        self.say(
            if ok {
                "Sign-in removed from this TV."
            } else {
                "Couldn’t remove the sign-in. Try again."
            },
            now,
        );
    }

    pub fn web_begin_entry(&mut self, ticket: u64, secret: bool) {
        let covered = self.menu.is_some()
            || self.choice.is_some()
            || self.pin.is_some()
            || self.asleep
            || self.listening;
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        let title = visit.row().map(|r| r.title.clone()).unwrap_or_default();
        if let Some(web) = visit.web.as_mut()
            && web.ticket == ticket
            && web.typing.is_none()
        {
            // The view waits for exactly one response to its published
            // keyboard request. A covered or opening page cannot ask for
            // text, but still needs its cancellation to resume navigation.
            if covered || web.until.is_some() || !visit.presented {
                web.key = Some(Command::Cancel);
                return;
            }
            web.typing = Some(Keyboard::new(
                &format!("Text for {title}"),
                secret,
                0..=MAX_TEXT,
            ));
            visit.presented = false;
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        }
    }

    pub(in crate::tv) fn web_keyboard(&self) -> Option<&Keyboard> {
        if self.choice.is_some()
            || self.menu.is_some()
            || self.pin.is_some()
            || self.asleep
            || self.listening
        {
            return None;
        }
        self.hub.as_ref()?.web.as_ref()?.typing.as_ref()
    }

    pub(in crate::tv) fn web_edit(&mut self, event: crate::hid::Event, now: Instant) -> bool {
        self.hub
            .as_mut()
            .and_then(|v| v.web.as_mut())
            .and_then(|w| w.typing.as_mut())
            .is_some_and(|k| k.edit(event, now))
    }

    pub(in crate::tv) fn web_take_text(&mut self, text: &str, now: Instant) -> bool {
        if self.web_keyboard().is_none() {
            return false;
        }
        if let Some(k) = self
            .hub
            .as_mut()
            .and_then(|v| v.web.as_mut())
            .and_then(|w| w.typing.as_mut())
        {
            k.take(text, now);
            return true;
        }
        false
    }

    pub(in crate::tv) fn web_typing_key(
        &mut self,
        key: Key,
        held: Option<Duration>,
        now: Instant,
    ) -> bool {
        if self.web_keyboard().is_none() || key == Key::Exit {
            return false;
        }
        let Some(visit) = self.hub.as_mut() else {
            return false;
        };
        let Some(web) = visit.web.as_mut() else {
            return false;
        };
        let Some(k) = web.typing.as_mut() else {
            return false;
        };
        if let Some(result) = k.press(key, held, now) {
            web.key = Some(match result {
                Typed::Done(text) => Command::Text(text),
                Typed::Left => Command::Cancel,
            });
            web.typing = None;
            visit.presented = false;
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        }
        true
    }

    /// The engine's viewer decides which apps have something to go back to. A page can't send this.
    pub fn web_back_inside(&mut self, ticket: u64, available: bool) {
        if let Some(web) = self.hub.as_mut().and_then(|v| v.web.as_mut())
            && web.ticket == ticket
        {
            web.back_inside = available;
        }
    }

    pub(super) fn web_key(&mut self, key: Key) {
        let Some(visit) = &mut self.hub else { return };
        if matches!(
            visit.web.as_ref().and_then(|w| w.key.as_ref()),
            Some(Command::Text(_) | Command::Cancel)
        ) {
            return;
        }
        if key == Key::Back {
            // Grant one Back to the displayed inner screen. If the app
            // stalls or ignores it, another Back still closes the visit.
            // A streaming app gets every Back.
            if let Some(web) = &mut visit.web
                && visit.presented
                && web.until.is_none()
                && (std::mem::take(&mut web.back_inside) || web.picture == WebView::Below)
            {
                web.key = Some(Command::Key(b'B'));
                return;
            }
            visit.web = None;
            visit.card_keep();
            visit.read_web = true;
            visit.presented = false;
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        } else if let Some(web) = &mut visit.web
            && visit.presented
            && web.until.is_none()
        {
            web.is_used |= key == Key::Ok;
            web.key = match key {
                Key::Left => Some(b'L'),
                Key::Right => Some(b'R'),
                Key::Up => Some(b'U'),
                Key::Down => Some(b'D'),
                Key::Ok => Some(b'O'),
                _ => None,
            }
            .map(Command::Key)
        }
    }

    /// The driver reads each key at most once, after all input and power actions.
    pub fn web_command(&mut self) -> Option<(u64, &str, Option<Command>)> {
        if self.asleep || self.listening {
            return None;
        }
        let web = self.hub.as_mut()?.web.as_mut()?;
        Some((web.ticket, &web.id, web.key.take()))
    }

    /// Whether the app of this visit may play films. In a web app somebody has to press OK first, so
    /// that no page begins by itself. To open a service of the streaming list, from Hub or a phone, is
    /// such a choice already: many of them load their first film together with the page, and ask only once.
    pub fn web_may_play(&self, ticket: u64) -> bool {
        let web = self.hub.as_ref().and_then(|visit| visit.web.as_ref());
        web.is_some_and(|web| web.ticket == ticket)
            && (self.service_open().is_some() || web.is_some_and(|web| web.is_used))
    }

    /// Applied once by the local launcher. A web page cannot request it.
    pub fn web_keep_awake(&mut self, ticket: u64) {
        if let Some(web) = self.hub.as_mut().and_then(|visit| visit.web.as_mut())
            && web.ticket == ticket
        {
            web.keep_awake = true;
        }
    }

    pub fn web_picture(&mut self, ticket: u64, frame: Frame) {
        if let Some(visit) = &mut self.hub
            && let Some(web) = &mut visit.web
            && web.ticket == ticket
        {
            if web.until.take().is_some() {
                self.hub_ticket = self.hub_ticket.wrapping_add(1);
                visit.presented = false;
            }
            web.received = web.received.saturating_add(1);
            web.picture = WebView::Ready(frame.numbered(web.received));
        }
    }

    pub fn web_stopped(&mut self, ticket: u64, now: Instant) {
        if let Some(visit) = &mut self.hub
            && visit.name == "apps"
            && visit.web.is_none()
            && visit.account.is_none()
        {
            visit.read_web = true;
            return;
        }
        let is_streaming = self.may_close_itself();
        if self.close_web(ticket) {
            let words = match is_streaming {
                true => super::streaming::CLOSED,
                false => "The web app closed. Try opening it again.",
            };
            self.say(words, now);
        }
    }

    /// The Hub comes back, unless the app of this visit is gone already.
    pub(super) fn close_web(&mut self, ticket: u64) -> bool {
        let Some(visit) = &mut self.hub else {
            return false;
        };
        let is_open = visit.web.take_if(|web| web.ticket == ticket).is_some();
        if is_open {
            visit.card_keep();
            visit.read_web = true;
            visit.presented = false;
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        }
        is_open
    }
}

#[cfg(test)]
impl Tv {
    /// A TV that shows an app.
    pub(in crate::tv) fn with_app(now: Instant) -> Self {
        let mut tv = Self::new(crate::settings::Settings::default(), now);
        tv.found(vec![&crate::settings::general::HUB]);
        tv.select_hub(now);
        tv.hub = Some(Box::new(super::Visit {
            name: "apps".into(),
            web: Some(Visit::open(7, "web.test", now)),
            presented: true,
            visible: true,
            ..Default::default()
        }));
        tv
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use lumo_line::web::{HEIGHT, MAGIC, WIDTH};
    use std::io::Read;

    fn tv(now: Instant, list: Option<&[App]>) -> Tv {
        let mut tv = Tv::new(Settings::default(), now);
        tv.select_hub(now);
        tv.hub = Some(Box::new(super::super::Visit {
            name: "apps".into(),
            read_web: true,
            presented: true,
            visible: true,
            ..Default::default()
        }));
        tv.web_offers(list);
        tv.hub.as_mut().unwrap().focus = Some(0);
        tv
    }
    fn frame() -> Frame {
        Frame::read(
            MAGIC
                .as_slice()
                .chain(std::io::repeat(0).take((WIDTH * HEIGHT * 4) as u64)),
        )
        .unwrap()
    }
    #[test]
    fn foreground_web_waits_for_the_current_visits_first_frame() {
        use crate::screen::scene;
        use crate::settings::general::HUB;
        let now = Instant::now();
        let mut tv = Tv::with_app(now);
        tv.found(vec![&HUB]);
        tv.presented(&scene(&tv, false));
        assert_eq!(tv.foreground(), None);
        let stale = scene(&tv, false);
        tv.web_picture(7, frame());
        tv.presented(&stale);
        assert_eq!(tv.foreground(), None);
        tv.presented(&scene(&tv, false));
        assert_eq!(tv.foreground().as_deref(), Some("web.test"));
        tv.web_begin_entry(7, true);
        assert_eq!(tv.foreground(), None);
    }

    #[test]
    fn a_web_opt_in_needs_the_matching_visit_and_a_shown_picture() {
        use crate::screen::scene;
        let now = Instant::now();
        let mut tv = Tv::with_app(now);
        tv.web_keep_awake(6);
        tv.web_picture(7, frame());
        tv.presented(&scene(&tv, false));
        assert!(!tv.app_keeps_awake());
        tv.web_keep_awake(7);
        assert!(tv.app_keeps_awake());
        tv.web_stopped(7, now);
        assert!(!tv.app_keeps_awake());
        let mut opening = Tv::with_app(now);
        opening.web_keep_awake(7);
        assert!(!opening.app_keeps_awake());
    }

    #[test]
    fn only_a_confirmed_exchange_from_this_visit_counts_its_movie_ordinal() {
        use crate::graphics::Status;
        use lumo_line::web::Message;
        let now = Instant::now();
        let mut tv = tv(now, None);
        tv.hub.as_mut().unwrap().web = Some(Visit::open(7, "web.test", now));
        let visit = |tv: &Tv| tv.hub.as_ref().unwrap().web.as_ref().unwrap().shown;
        let mut source = frame();
        tv.web_picture(7, source.clone());
        let scene = tv.hub_frame().unwrap();
        tv.hub
            .as_mut()
            .unwrap()
            .web
            .as_mut()
            .unwrap()
            .presented(scene.web.as_ref());
        assert_eq!(visit(&tv), 1);
        for expected in 2..=4 {
            let Message::Picture(decoded) = Message::following(
                b"LWV1\x02\0\x02\0\0\0\x10\x20\x30\x40\x80\x80".as_slice(),
                Some(&source),
            )
            .unwrap() else {
                panic!("expected video")
            };
            assert_eq!(decoded.serial(), 0);
            tv.web_picture(7, decoded.clone());
            let Some(WebView::Ready(local)) = tv.hub_frame().unwrap().web else {
                panic!("expected the numbered copy");
            };
            assert_eq!(local, decoded);
            assert_eq!(local.serial(), expected);
            source = local;
        }
        let mut status = Status {
            visit: Some(7),
            phase: Some("ready"),
            video: 1,
            video_serial: 2,
            ..Status::default()
        };
        tv.web_graphics(status);
        assert_eq!(visit(&tv), 2);
        status.video += 1;
        status.video_serial = 3;
        tv.web_graphics(status);
        // Picture 4 is already the desired scene. Only 3 reached the layer.
        assert_eq!(visit(&tv), 3);
        status.video_serial = 4;
        tv.web_graphics(status);
        assert_eq!(visit(&tv), 3);
        status.video += 1;
        tv.web_graphics(Status {
            visit: Some(6),
            ..status
        });
        assert_eq!(visit(&tv), 3);
        tv.web_graphics(status);
        assert_eq!(visit(&tv), 4);
    }

    #[test]
    fn lost_renderer_closes_only_the_current_movie_and_keeps_ordinary_pages() {
        use crate::graphics::Status;
        use lumo_line::web::Message;
        let now = Instant::now();
        let mut tv = tv(now, None);
        let page = frame();
        let Message::Picture(movie) = Message::following(
            b"LWV1\x02\0\x02\0\0\0\x10\x20\x30\x40\x80\x80".as_slice(),
            Some(&page),
        )
        .unwrap() else {
            panic!("expected video")
        };
        for phase in [Some("unavailable"), None] {
            let status = |ticket, phase| Status {
                visit: Some(ticket),
                phase,
                ..Status::default()
            };
            tv.hub.as_mut().unwrap().web = Some(Visit::open(7, "web.test", now));
            tv.web_picture(7, page.clone());
            tv.web_graphics(status(7, phase));
            assert!(!tv.close_unplayable_video(now));
            tv.web_graphics(status(7, Some("starting")));
            tv.web_picture(7, movie.clone());
            tv.web_graphics(status(6, phase));
            assert!(!tv.close_unplayable_video(now));
            tv.web_graphics(status(7, Some("ready")));
            assert!(!tv.close_unplayable_video(now));
            tv.web_graphics(status(7, phase));
            assert!(tv.close_unplayable_video(now));
            assert!(!tv.close_unplayable_video(now));
            assert_eq!(tv.web_visit(), None);
            assert!(tv.needs_web_offers());
        }
    }

    #[test]
    fn only_enabled_apps_from_this_tv_can_run() {
        let now = Instant::now();
        let a = App {
            id: "gallery".into(),
            name: "Gallery".into(),
            enabled: true,
            online: true,
            saved_login: false,
        };
        let mut t = tv(now, None);
        assert!(t.hub.as_ref().unwrap().page.rows.is_empty());
        let mut real = tv(
            now,
            Some(&[
                a.clone(),
                App {
                    enabled: false,
                    id: "hidden".into(),
                    ..a
                },
            ]),
        );
        assert_eq!(real.hub.as_ref().unwrap().page.rows.len(), 2);
        // A matching row from the Hub process cannot confer permission.
        t.hub.as_mut().unwrap().page = real.hub.as_ref().unwrap().page.clone();
        t.act_in_hub(Key::Ok, false, now);
        assert!(t.web_command().is_none());
        real.hub.as_mut().unwrap().focus = Some(1);
        real.act_in_hub(Key::Ok, false, now);
        assert_eq!(real.web_command().unwrap().1, "gallery");
    }
    #[test]
    fn forgetting_requires_local_inventory_two_visible_choices_and_matching_completion() {
        let now = Instant::now();
        let mut app = App {
            id: "litefin".into(),
            name: "Litefin".into(),
            enabled: true,
            online: true,
            saved_login: true,
        };
        let mut t = tv(now, Some(std::slice::from_ref(&app)));
        assert_eq!(t.hub.as_ref().unwrap().page.rows[2].id, "account.litefin");
        let mut other = tv(now, None);
        other.hub.as_mut().unwrap().page = t.hub.as_ref().unwrap().page.clone();
        other.hub.as_mut().unwrap().focus = Some(2);
        other.act_in_hub(Key::Ok, false, now);
        assert!(other.hub.as_ref().unwrap().account.is_none());
        t.hub.as_mut().unwrap().focus = Some(2);
        let press = |tv: &mut Tv, key| {
            tv.hub.as_mut().unwrap().presented = true;
            tv.act_in_hub(key, false, now);
        };
        press(&mut t, Key::Ok);
        assert_eq!(t.hub.as_ref().unwrap().row().unwrap().id, "keep");
        press(&mut t, Key::Ok);
        assert!(t.forget_command().is_none());
        press(&mut t, Key::Ok);
        press(&mut t, Key::Down);
        t.act_in_hub(Key::Ok, false, now);
        assert!(t.forget_command().is_none());
        press(&mut t, Key::Back);
        assert_eq!(t.hub.as_ref().unwrap().row().unwrap().id, "account.litefin");
        for ok in [false, true] {
            for k in [Key::Ok, Key::Down, Key::Ok] {
                press(&mut t, k);
            }
            let (ticket, name) = t.forget_command().unwrap();
            assert_eq!(name, app.id);
            assert!(t.forget_command().is_none());
            t.forget_result(ticket.wrapping_add(1), true, now);
            assert!(!t.needs_web_offers());
            t.forget_result(ticket, ok, now);
            assert!(t.needs_web_offers());
            app.saved_login = !ok;
            t.web_offers(Some(std::slice::from_ref(&app)));
        }
        assert_eq!(t.hub.as_ref().unwrap().page.rows.len(), 2);
        assert_eq!(t.hub.as_ref().unwrap().row().unwrap().id, "web.litefin");
        assert!(t.web_command().is_none());
    }
    #[test]
    fn hid_wheel_goes_to_the_viewer_without_a_cursor_or_clicks() {
        use crate::controller::Press;
        use crate::hid::{Button, Event};
        let now = Instant::now();
        let mut t = tv(now, Some(&[]));
        t.act_in_hub(Key::Ok, false, now);
        let ticket = t.web_command().unwrap().0;
        t.web_picture(ticket, frame());
        t.hub.as_mut().unwrap().presented = true;
        t.hid(Event::Motion { dx: 10, dy: 10 }, now);
        for press in [Press::Down, Press::Up] {
            t.hid(Event::Button(Button::Left, press), now);
        }
        assert!(t.pointer().is_none());
        assert!(t.web_command().unwrap().2.is_none());
        t.hid(Event::Wheel { x: 0, y: -120 }, now);
        assert!(matches!(
            t.web_command().unwrap().2,
            Some(Command::Key(b'D'))
        ));
        t.web_begin_entry(ticket, true);
        t.hid(Event::Text('x'), now);
        t.hid(Event::Key(Key::Ok, Press::Down), now);
        assert!(matches!(t.web_command().unwrap().2, Some(Command::Text(_))));
    }

    #[test]
    fn mouse_back_only_leaves_a_visible_web_page_on_press() {
        use crate::controller::Press;
        use crate::hid::{Button, Event};
        let now = Instant::now();
        for button in [Button::Back, Button::Right] {
            let mut t = tv(now, Some(&[]));
            t.act_in_hub(Key::Ok, false, now);
            let ticket = t.web_command().unwrap().0;
            t.hid(Event::Button(button, Press::Down), now);
            assert_eq!(t.web_visit(), Some(ticket));
            t.web_picture(ticket, frame());
            t.hub.as_mut().unwrap().presented = true;
            t.hid(Event::Button(button, Press::Up), now);
            assert_eq!(t.web_visit(), Some(ticket));
            t.hid(Event::Button(button, Press::Down), now);
            assert!(t.hub_selected() && t.web_visit().is_none());
            assert!(t.pointer().is_none());
        }
    }

    #[test]
    fn keys_need_a_visible_page_and_stale_events_do_not_reopen_it() {
        let now = Instant::now();
        let mut t = tv(now, Some(&[]));
        t.act_in_hub(Key::Ok, false, now);
        let ticket = t.web_command().unwrap().0;
        t.act_in_hub(Key::Ok, false, now);
        assert_eq!(t.web_command(), Some((ticket, CHECK, None)));
        let f = frame();
        t.web_picture(ticket, f.clone());
        t.act_in_hub(Key::Right, false, now);
        assert_eq!(t.web_command().unwrap().2, None);
        t.hub.as_mut().unwrap().presented = true;
        for (key, byte) in [
            (Key::Up, b'U'),
            (Key::Down, b'D'),
            (Key::Left, b'L'),
            (Key::Right, b'R'),
            (Key::Ok, b'O'),
        ] {
            t.act_in_hub(key, false, now);
            assert_eq!(t.web_command().unwrap().2, Some(Command::Key(byte)));
            assert_eq!(t.web_command().unwrap().2, None);
        }
        t.act_in_hub(Key::Back, false, now);
        assert!(t.web_command().is_none());
        t.hub.as_mut().unwrap().presented = true;
        t.act_in_hub(Key::Ok, false, now);
        let next = t.web_command().unwrap().0;
        assert_ne!(next, ticket);
        t.web_picture(ticket, f);
        t.web_stopped(ticket, now);
        assert_eq!(t.web_command(), Some((next, CHECK, None)));
        assert!(t.hub_deadline().is_some());
        t.act_in_hub(Key::Exit, false, now);
        assert!(t.hub_selected() && t.web_visit().is_none());
        t.web_stopped(next, now);
        assert!(t.hub_selected() && t.web_visit().is_none());
    }
    #[test]
    fn back_can_leave_one_detail_then_escape_a_stalled_app() {
        let now = Instant::now();
        let mut t = tv(
            now,
            Some(&[App {
                id: "service".into(),
                name: "A service".into(),
                enabled: true,
                online: true,
                saved_login: false,
            }]),
        );
        t.hub.as_mut().unwrap().focus = Some(1);
        t.act_in_hub(Key::Ok, false, now);
        let ticket = t.web_command().unwrap().0;
        t.web_picture(ticket, frame());
        t.hub.as_mut().unwrap().presented = true;
        t.web_back_inside(ticket, true);
        t.web_back_inside(ticket.wrapping_add(1), false);
        t.act_in_hub(Key::Back, false, now);
        assert_eq!(t.web_command().unwrap().2, Some(Command::Key(b'B')));
        t.act_in_hub(Key::Back, false, now);
        assert!(t.web_command().is_none());
        assert!(t.hub.is_some());
        assert!(t.needs_web_offers());
    }
    #[test]
    fn keyboard_keeps_text_private_and_tracks_the_displayed_frame() {
        let now = Instant::now();
        let mut tv = tv(now, Some(&[]));
        tv.act_in_hub(Key::Ok, false, now);
        let ticket = tv.web_command().unwrap().0;
        tv.web_begin_entry(ticket, true);
        assert!(tv.keyboard().is_none());
        assert_eq!(tv.web_command().unwrap().2, Some(Command::Cancel));
        tv.web_picture(ticket, frame());
        let status = |tv: &Tv| tv.web_display().to_string();
        assert!(status(&tv).contains("\"frames\":0"));
        let scene = crate::view::Scene {
            hub: tv.hub_frame().map(Box::new),
            ..Default::default()
        };
        tv.presented(&scene);
        assert!(status(&tv).contains("\"frames\":1"));
        tv.web_begin_entry(ticket.wrapping_add(1), true);
        assert!(tv.keyboard().is_none());
        assert_eq!(tv.web_command().unwrap().2, None);
        tv.answer(r#"{"order":"pin","pin":"1234"}"#, now);
        tv.web_begin_entry(ticket, true);
        tv.pin = None;
        tv.web_key(Key::Right);
        assert_eq!(tv.web_command().unwrap().2, Some(Command::Cancel));
        tv.web_begin_entry(ticket, true);
        tv.web_begin_entry(ticket, false);
        assert!(tv.keyboard().unwrap().is_secret());
        assert!(tv.web_take_text("example.test", now));
        assert!(!status(&tv).contains("example.test"));
        assert!(!format!("{:?}", tv.keyboard()).contains("example.test"));
        assert!(tv.web_typing_key(Key::Ok, None, now));
        assert!(tv.keyboard().is_none());
        tv.web_key(Key::Right);
        assert_eq!(
            tv.web_command().unwrap().2,
            Some(Command::Text("example.test".into()))
        );
        assert!(!tv.web_take_text("unused", now));
        tv.act_in_hub(Key::Exit, false, now);
        assert!(tv.web_command().is_none() && tv.keyboard().is_none());
    }
    #[test]
    fn only_the_open_app_plays_and_only_after_ok() {
        let now = Instant::now();
        let mut tv = Tv::with_app(now);
        // OK on the page that has opened the app is not among them.
        assert!(!tv.web_may_play(7));
        tv.web_key(Key::Ok);
        assert!(!tv.web_may_play(7));
        tv.web_picture(7, frame());
        tv.hub.as_mut().unwrap().presented = true;
        tv.web_key(Key::Down);
        assert!(!tv.web_may_play(7));
        tv.web_key(Key::Ok);
        assert!(tv.web_may_play(7) && !tv.web_may_play(6));
        tv.web_key(Key::Back);
        assert!(!tv.web_may_play(7));
    }
    #[test]
    fn opening_times_out_and_returns_to_apps() {
        let now = Instant::now();
        let mut t = tv(now, Some(&[]));
        t.act_in_hub(Key::Ok, false, now);
        let due = t.hub_deadline().unwrap();
        t.check_hub_time(due);
        assert!(t.web_command().is_none());
        assert_eq!(t.hub.as_ref().unwrap().name, "apps");
        assert!(t.hub_deadline().is_none());
    }
}
