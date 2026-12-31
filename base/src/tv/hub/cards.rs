// SPDX-License-Identifier: GPL-2.0-or-later
//! The Hub owns the local catalog and the saved order. Only Base can add
//! Player, Desktop, installed Web apps, device names and the current source.
use super::{Input, Key, Move, Page, ROOT, Row, Tv, Value, Visit, hub, player, services};
use crate::language;
use lumo_line::streaming::{self, is_name};
use lumo_line::web::{App, LIMIT, valid_id};
use std::time::Instant;

/// The row in the App Store.
pub(super) const WEB_APPS: &str = "webapps";

#[derive(Clone, Debug, Default)]
pub(super) struct Cards {
    order: Vec<String>,
    revision: String,
    pub(super) wanted: Option<String>,
    /// The card above Settings, even after a horizontal scroll.
    pub(super) above: usize,
    /// The original position. Back undoes the uncommitted move.
    pub(super) moving: Option<usize>,
}

fn link(id: &str, title: &str, target: &str, note: &str, help: &str) -> Row {
    Row::new(
        id,
        title,
        Value::Page {
            id: target.into(),
            summary: note.into(),
        },
    )
    .with_help(help)
}

impl Cards {
    pub(super) fn read(&mut self, lines: &[String]) {
        self.moving = None;
        self.order.clear();
        self.revision.clear();
        let Some((revision, ids)) = lines.iter().find_map(|line| {
            let fields = lumo_line::json::read(line)?;
            match fields.as_slice() {
                [(key, lumo_line::json::Value::Text(text))] if key == "cards" => {
                    let (rev, ids) = text.split_once('/')?;
                    Some((rev.to_owned(), ids.to_owned()))
                }
                _ => None,
            }
        }) else {
            return;
        };
        if revision.len() == 16 && revision.bytes().all(|b| b.is_ascii_hexdigit()) {
            self.revision = revision;
            self.order = ids
                .split(',')
                .filter(|id| hub::card(id))
                .take(hub::PINS)
                .map(str::to_owned)
                .collect();
        }
    }
}

pub(super) fn add_cast(page: &mut Page) {
    let at = page.rows.len().saturating_sub(1);
    page.rows.insert(
        at,
        link(
            lumo_line::cast::ID,
            lumo_line::cast::NAME,
            "tv.cast",
            "Built in",
            "Cast from a phone.",
        ),
    );
}

/// Hub's own store has the small apps that came with it. Web apps are in the menu. The row is only
/// there if the list from the Internet has something, so nobody finds an empty page.
pub(super) fn add_web_apps(page: &mut Page) {
    page.rows.push(link(
        WEB_APPS,
        lumo_line::web::NAME,
        "tv.webapps",
        "From the Internet",
        "See which web apps Lumo TV offers, and install them.",
    ));
}

impl Tv {
    /// The list has come while somebody may be looking at the store.
    pub(super) fn show_web_apps(&mut self) {
        let has_some = !self.online_packages().is_empty();
        let Some(visit) = self.hub.as_mut().filter(|visit| visit.name == "store") else {
            return;
        };
        let rows = &mut visit.page.rows;
        if has_some == rows.iter().any(|row| row.id == WEB_APPS) {
            return;
        }
        rows.retain(|row| row.id != WEB_APPS);
        if has_some {
            add_web_apps(&mut visit.page);
        }
        let last = visit.page.rows.len().saturating_sub(1);
        visit.focus = visit.focus.map(|row| row.min(last));
        visit.presented = false;
    }
}

/// The only allowed launch targets here are the first screen of each
/// local package and the fixed controls. The extra order line cannot
/// add an app or choose a destination.
pub(super) fn valid(name: &str, rows: &[Row]) -> bool {
    let leads = |row: &Row, key: &str, target: &str| {
        row.id == key && matches!(&row.value, Value::Page { id, .. } if id == target)
    };
    let items = match rows {
        [items @ .., last] if name == ROOT && leads(last, "settings", "tools") => items,
        [items @ .., last] if name == "edit" && leads(last, "defaults", "defaults") => items,
        _ if name == "edit" => rows,
        _ => return false,
    };
    let [apps @ .., store, inputs] = items else {
        return false;
    };
    leads(store, "store", "store")
        && leads(inputs, "inputs", "devices")
        && apps.len() <= 12
        && apps.iter().all(|row| {
            row.id.strip_prefix("app.").is_some_and(|id| {
                hub::valid_package(id) && leads(row, &row.id, &format!("run.{id}.0.0.0"))
            })
        })
}

impl Visit {
    pub(super) fn on_cards(&self) -> bool {
        self.has_cards() && !self.has_app()
    }

    /// The same page, also while an app or the desktop covers it.
    pub(super) fn has_cards(&self) -> bool {
        matches!(self.name.as_str(), ROOT | "edit") && self.player.is_none()
    }

    pub(super) fn fill_cards(
        &mut self,
        enabled: bool,
        desktop: bool,
        apps: &[App],
        streaming: &[streaming::App],
        has_more: bool,
    ) {
        let keep = self.cards.wanted.take();
        let rows = &mut self.page.rows;
        // Inventory can change while the owner has the TV menu open.
        // Undo an unsaved move before dropping or adding any cards.
        if let Some(from) = self.cards.moving.take()
            && let Some(at) = self.focus
            && from < rows.len()
            && at < rows.len()
        {
            let moving = rows.remove(at);
            rows.insert(from, moving);
        }
        rows.retain(|r| r.id != player::LINK && r.id != services::ALL && !r.id.starts_with("web."));
        self.web_offers.clear();
        if enabled {
            rows.insert(
                0,
                link(
                    player::LINK,
                    lumo_line::player::NAME,
                    player::LINK,
                    "Ready",
                    "Your media library",
                ),
            );
        }
        let mut at = rows
            .iter()
            .position(|row| row.id == "store")
            .unwrap_or(rows.len());
        let kind = |app: &App| if app.online { "Web app" } else { "Offline app" };
        let apps = apps.iter().filter(|app| app.enabled).take(LIMIT);
        let apps = apps.map(|app| (&app.id, &app.name, kind(app)));
        let streaming = streaming.iter();
        let streaming = streaming.map(|app| (&app.id, &app.name, super::streaming::KIND));
        for (app, name, help) in apps.chain(streaming) {
            let id = format!("web.{app}");
            if !valid_id(app) || !is_name(name) || self.web_offers.contains(&id) {
                continue;
            }
            rows.insert(at, link(&id, name, super::web::LINK, "Ready", help));
            self.web_offers.push(id);
            at += 1;
        }
        if desktop {
            rows.insert(at, super::desktop::card());
        }
        // Stable sort preserves the default order for newly installed cards.
        rows.sort_by_key(|r| {
            self.cards
                .order
                .iter()
                .position(|id| id == &r.id)
                .unwrap_or(usize::MAX)
        });
        // The way to all streaming apps comes after the last of them. It has no place in the saved
        // order, so the page for that does not show it.
        if has_more && self.name == ROOT {
            let last = rows.iter().rposition(|row| row.id.starts_with("web."));
            let store = || rows.iter().position(|row| row.id == "store");
            let at = last.map(|at| at + 1).or_else(store).unwrap_or(0);
            rows.insert(at, services::card());
        }
        self.focus = Some(
            keep.and_then(|id| rows.iter().position(|r| r.id == id))
                .unwrap_or(0),
        );
        if self.name == "edit" {
            for row in rows.iter_mut().filter(|row| hub::card(&row.id)) {
                row.help = "Press OK to move this card.".into();
            }
        }
        self.presented = false;
    }

    pub(super) fn card_keep(&mut self) {
        if self.has_cards() {
            self.cards.wanted = self.row().map(|r| r.id.clone());
        }
    }

    pub(super) fn move_card(&mut self, to: usize) -> bool {
        let Some(at) = self.focus else { return false };
        let rows = &mut self.page.rows;
        if at == to || !rows.get(to).is_some_and(|r| hub::card(&r.id)) {
            return false;
        }
        let item = rows.remove(at);
        rows.insert(to, item);
        self.focus = Some(to);
        true
    }

    pub(super) fn card_focus(&mut self, key: Key, at: usize) -> usize {
        let settings = self.page.rows.len() - 1;
        match key {
            Key::Left if at != settings => at.saturating_sub(1),
            Key::Right if at + 1 < settings => at + 1,
            Key::Down if at < settings => {
                self.cards.above = at;
                settings
            }
            Key::Up if at == settings => self.cards.above.min(settings.saturating_sub(1)),
            _ => at,
        }
    }
}

impl Tv {
    /// All movement happens in this visit. Only a second OK on the
    /// displayed order may commit it, with the matching library revision.
    pub(super) fn edit_cards(&mut self, key: Key, now: Instant) -> bool {
        let Some(visit) = &mut self.hub else {
            return false;
        };
        if visit.name != "edit" || visit.pending.is_some() {
            return false;
        }
        let Some(at) = visit.focus else { return false };
        let Some(from) = visit.cards.moving else {
            if key != Key::Ok || !visit.presented || !visit.row().is_some_and(|r| hub::card(&r.id))
            {
                return false;
            }
            visit.cards.moving = Some(at);
            visit.presented = false;
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
            return true;
        };
        let rows = &mut visit.page.rows;
        match key {
            Key::Back => {
                let card = rows.remove(at);
                rows.insert(from, card);
                visit.focus = Some(from);
                visit.cards.moving = None;
            }
            Key::Ok if visit.presented => {
                visit.cards.moving = None;
                if at != from {
                    let ids = rows
                        .iter()
                        .filter(|r| hub::card(&r.id))
                        .map(|r| r.id.as_str())
                        .collect::<Vec<_>>()
                        .join(",");
                    let action = format!("{}/{ids}", visit.cards.revision);
                    self.request_hub("edit", Move::Edit, Some(("cards", &action)), now);
                    return true;
                }
            }
            Key::Left | Key::Up | Key::Down | Key::Right => {
                let to = if matches!(key, Key::Up | Key::Left) {
                    at.saturating_sub(1)
                } else {
                    at + 1
                };
                if !visit.move_card(to) {
                    return true;
                }
            }
            Key::Home | Key::Exit => return false,
            _ => return true,
        }
        visit.presented = false;
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        true
    }

    pub(super) fn describe_cards(&self, visit: &Visit, page: &mut Page) {
        if visit.player.is_some() || visit.has_app() {
            return;
        }
        if matches!(
            visit.name.as_str(),
            ROOT | "edit" | "devices" | "tools" | "guide" | "assistant" | "defaults"
        ) {
            page.title = language::tell(&page.title);
        }
        if matches!(
            visit.name.as_str(),
            "tools" | "guide" | "assistant" | "defaults"
        ) {
            // Pairing displays the actual TV name. Keep every personal
            // name verbatim even if it also occurs in the dictionary.
            if visit.name != "assistant" {
                page.about = language::tell(&page.about);
            }
            for row in &mut page.rows {
                row.title = language::tell(&row.title);
                row.help = language::tell(&row.help);
                if let Value::Page { summary, .. } = &mut row.value {
                    *summary = language::tell(summary);
                }
            }
        }
        if visit.name == "devices" {
            for row in &mut page.rows {
                let Value::Page { summary, .. } = &mut row.value else {
                    continue;
                };
                if let Some(input) = Input::ALL.into_iter().find(|i| i.id() == row.id) {
                    let state = match self.connected(input) {
                        Some(false) => "No signal",
                        Some(true) => "Connected",
                        None => "",
                    };
                    *summary = self
                        .shown_name(input)
                        .unwrap_or_else(|| language::tell(state));
                    row.help = language::tell(if self.is_locked(input) {
                        "PIN required"
                    } else {
                        state
                    });
                } else {
                    *summary = language::tell(summary);
                    row.help.clone_from(summary);
                }
            }
            if let Some(row) = visit.focus.and_then(|i| page.rows.get(i))
                && let Value::Page { summary, .. } = &row.value
            {
                page.about = if summary.is_empty() || *summary == row.help {
                    row.title.clone()
                } else {
                    summary.clone()
                };
                page.summary = if page.about == row.title || row.help.is_empty() {
                    row.help.clone()
                } else {
                    format!("{}   ·   {}", row.title, row.help)
                };
            }
        }
        if !visit.on_cards() {
            return;
        }
        let editing = visit.name == "edit";
        if editing && visit.cards.moving.is_some() {
            page.about = language::say("Up or Down Move · OK Save · Back Cancel").into();
        }
        for (i, row) in page.rows.iter_mut().enumerate() {
            let Value::Page { summary, .. } = &mut row.value else {
                continue;
            };
            let package = row.id.starts_with("app.");
            if !package && !row.id.starts_with("web.") && row.id != player::LINK {
                row.title = language::tell(&row.title);
            }
            if editing || !package {
                row.help = language::tell(&row.help);
            }
            *summary = language::tell(summary);
            if editing && hub::card(&row.id) {
                *summary = (i + 1).to_string();
                if visit.cards.moving.is_some() && visit.focus == Some(i) {
                    *summary = language::say("Moving").into();
                    row.help = language::say("Choose a position and press OK to save.").into();
                }
            } else if !editing && row.id == "inputs" {
                let count = self
                    .visible_sockets()
                    .filter(|i| self.connected(*i) == Some(true))
                    .count();
                if self.connected.is_some() {
                    *summary = language::tell(&format!("{count} connected"));
                }
                if let Some(input) = self.input_before().filter(|i| i.is_socket()) {
                    row.help = match self.shown_name(input).filter(|_| !self.is_locked(input)) {
                        Some(name) => format!("{input} · {name}"),
                        None => input.to_string(),
                    };
                }
            } else if !editing
                && visit.needs_pin(self, row)
                && let Value::Page { summary, .. } = &mut row.value
            {
                *summary = language::say("PIN required").into();
            }
        }
    }
}
