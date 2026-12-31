// SPDX-License-Identifier: GPL-2.0-or-later
//! Only Base can ask for a PIN. A correct one continues the very same
//! choice once. Neither the guest nor a favorite can supply an approval.
use super::{Goal, Page, Row, Tv, Value, Visit};
use crate::language;
use std::time::Instant;

pub(super) const LINK: &str = "tv.locks";
const TITLE: &str = "App Locks";
const HELP: &str = "Choose which apps need the PIN. Set or remove the PIN in Inputs.";
const TOGGLE: &str =
    "Press OK and enter the PIN to change this lock. A locked app asks again each time it opens.";

#[derive(Clone, Debug)]
pub(super) struct Sheet {
    apps: Page,
    focus: Option<usize>,
}

#[derive(Clone, Debug)]
pub(super) struct Review {
    ticket: u64,
    page: String,
    choice: Row,
}

fn app(target: &str) -> Option<&str> {
    let (id, _) = target.strip_prefix("run.")?.split_once('.')?;
    (!id.is_empty()).then_some(id)
}

fn action(row: &Row) -> Option<&str> {
    match &row.value {
        Value::Page { id, .. } => Some(id),
        _ => None,
    }
}

impl Visit {
    // The destination identifies a local app on the first page and in
    // the store, where its row has a different name. Web and native
    // apps come from the local inventory only.
    fn app_key(&self, row: &Row) -> Option<String> {
        let target = action(row)?;
        if let Some(id) = app(target) {
            return Some(format!("app.{id}"));
        }
        if matches!(self.name.as_str(), "apps" | super::ROOT)
            && row.id == super::player::LINK
            && target == super::player::LINK
        {
            return Some("player".into());
        }
        if matches!(self.name.as_str(), "apps" | super::ROOT)
            && row.id == super::CARD
            && target == super::desktop::LINK
        {
            return Some(row.id.clone());
        }
        if !matches!(
            self.name.as_str(),
            "apps" | super::ROOT | super::services::ALL
        ) || !self.web_offers.contains(&row.id)
        {
            return None;
        }
        match target {
            super::web::LINK if row.id.starts_with("web.") => Some(row.id.clone()),
            "tv.account" => Some(format!("web.{}", row.id.strip_prefix("account.")?)),
            _ => None,
        }
    }

    pub(super) fn needs_pin(&self, tv: &Tv, row: &Row) -> bool {
        let Some(target) = action(row) else {
            return false;
        };
        if target == "tv.lock" {
            return true;
        }
        if let Some((_, verb)) = target.strip_prefix("do.").and_then(|s| s.split_once('.'))
            && let Some((verb, id)) = verb.split_once('.')
        {
            return match verb {
                "remove" => tv.has_pin(),
                "install" | "enable" | "update" | "disable" => {
                    tv.settings.app_locked(&format!("app.{id}"))
                }
                _ => false,
            };
        }
        if let Some(running) = app(&self.name)
            && app(target) == Some(running)
        {
            // A button in the app, not a new launch.
            return false;
        }
        self.app_key(row)
            .is_some_and(|id| tv.settings.app_locked(&id))
    }

    fn switches(&self) -> Vec<Row> {
        let mut switches = Vec::new();
        for row in &self.page.rows {
            let Some(id) = self.app_key(row) else {
                continue;
            };
            if switches.iter().any(|r: &Row| r.id == id) {
                continue;
            }
            let title = if action(row) == Some("tv.account") {
                row.title.strip_suffix(" sign-in").unwrap_or(&row.title)
            } else {
                &row.title
            };
            switches.push(
                Row::new(
                    &id,
                    title,
                    Value::Page {
                        id: "tv.lock".into(),
                        summary: String::new(),
                    },
                )
                .with_help(TOGGLE),
            );
        }
        switches
    }

    pub(super) fn offer_locks(&mut self, has_pin: bool) {
        // One local control after the other rows. The streaming apps come after it in the end.
        self.page.rows.retain(|r| r.id != LINK);
        if has_pin && !self.switches().is_empty() {
            self.page.rows.push(
                Row::new(
                    LINK,
                    TITLE,
                    Value::Page {
                        id: LINK.into(),
                        summary: String::new(),
                    },
                )
                .with_help(HELP),
            );
        }
    }

    pub(super) fn show_locks(&mut self) {
        let rows = self.switches();
        if rows.is_empty() || self.locks.is_some() {
            return;
        }
        let page = Page {
            title: TITLE.into(),
            rows,
            ..Default::default()
        };
        self.locks = Some(Sheet {
            apps: std::mem::replace(&mut self.page, page),
            focus: self.focus,
        });
        self.focus = Some(0);
        self.presented = false;
    }

    pub(super) fn leave_locks(&mut self) {
        if let Some(sheet) = self.locks.take() {
            self.page = sheet.apps;
            self.focus = sheet.focus;
            self.review = None;
            self.presented = false;
        }
    }

    pub(super) fn describe_locks(&self, tv: &Tv, page: &mut Page) {
        if self.locks.is_some() {
            page.title = language::say(TITLE).into();
            for row in &mut page.rows {
                let on = tv.settings.app_locked(&row.id);
                if let Value::Page { summary, .. } = &mut row.value {
                    *summary = language::say(if on { "On" } else { "Off" }).into();
                }
                row.help = language::say(TOGGLE).into();
            }
        } else if self.name == "apps"
            && let Some(link) = page.rows.iter_mut().find(|r| r.id == LINK)
        {
            link.title = language::say(TITLE).into();
            link.help = language::say(HELP).into();
        }
    }
}

impl Tv {
    pub(super) fn ask_about_app(&mut self, now: Instant) {
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        let Some(choice) = visit.row().cloned() else {
            return;
        };
        self.hub_ticket = self.hub_ticket.wrapping_add(1);
        visit.review = Some(Review {
            ticket: self.hub_ticket,
            page: visit.name.clone(),
            choice,
        });
        visit.presented = false;
        self.ask_for_pin(Goal::App(self.hub_ticket), now);
    }

    pub(crate) fn approve_app(&mut self, ticket: u64, now: Instant) {
        if self.asleep || self.listening || !self.has_hub() || !self.has_pin() {
            return;
        }
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        let Some(review) = visit.review.take() else {
            return;
        };
        if review.ticket != ticket
            || visit.name != review.page
            || visit.row() != Some(&review.choice)
            || visit.pending.is_some()
            || visit.player.is_some()
            || visit.has_app()
            || visit.account.is_some()
        {
            return;
        }
        if visit.locks.is_some() {
            let id = &review.choice.id;
            self.settings.lock_app(id, !self.settings.app_locked(id));
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        } else {
            self.follow_hub(now);
        }
    }
}

#[cfg(test)]
mod tests;
