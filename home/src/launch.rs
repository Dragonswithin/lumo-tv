// SPDX-License-Identifier: GPL-2.0-or-later
//! Local pages that a trusted, in-process catalog may expose to Lumo Remote.
//! This API cannot run a command or load a URL. The caller authenticates
//! the phone and resolves the requested value against its own catalog.
use crate::inputs::{AppsInput, CastOnHdmi1, Snapshot};
use crate::{Choice, Home, Page, Reply};
use lumo_manager::{AppId, Source};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalPage {
    Signal,
    Guide,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LocalApp {
    namespace: u32,
    id: AppId,
    page: LocalPage,
}

impl LocalApp {
    pub fn new(namespace: u32, id: AppId, page: LocalPage) -> Self {
        Self {
            namespace,
            id,
            page,
        }
    }

    pub fn identity(&self) -> Value {
        json!({"NAME_SPACE":self.namespace,"APP_ID":self.id,"MESSAGE":null})
    }

    pub fn requested(&self, body: &Value) -> bool {
        body == &json!({"VALUE":self.identity()})
    }

    /// Only the trusted catalog supplies a page. Refuse even identical
    /// duplicates so that ordering cannot change the selected handler.
    pub fn resolve<'a>(catalog: &'a [Self], body: &Value) -> Option<&'a Self> {
        let mut matches = catalog.iter().filter(|app| app.requested(body));
        let app = matches.next()?;
        matches.next().is_none().then_some(app)
    }

    pub(crate) fn page(&self) -> Page {
        match self.page {
            LocalPage::Signal => Page::Signal,
            LocalPage::Guide => Page::Guide,
        }
    }

    pub(crate) fn focus(&self) -> Choice {
        match self.page {
            LocalPage::Signal => Choice::Signal,
            LocalPage::Guide => Choice::Guide,
        }
    }
}

/// The existing app endpoint has one ITEM, unlike the array used for
/// settings and inputs. Pass the display-confirmed identity, if any.
pub fn current_reply(visible: Option<&LocalApp>) -> Value {
    json!({"STATUS":{"RESULT":"SUCCESS"},
           "ITEM":{"CNAME":"current","VALUE":visible.map(LocalApp::identity)}})
}

/// Consume a launch attempt on the first independent readback, including
/// a missing observation. An accepted input command is never proof of focus.
#[must_use]
pub struct LaunchPlan {
    before: Snapshot,
    app: LocalApp,
    switch: Option<AppsInput>,
}

impl LaunchPlan {
    pub fn begin(catalog: &[LocalApp], body: &Value, before: Snapshot) -> Option<Self> {
        let app = LocalApp::resolve(catalog, body)?.clone();
        let (input, selected) = before.apps_input()?;
        Some(Self {
            before,
            app,
            switch: (!selected).then_some(input),
        })
    }

    /// None means the apps source was already selected.
    pub fn switch(&self) -> Option<AppsInput> {
        self.switch
    }

    /// Only use this check after the adapter accepted this plan's Cast
    /// switch on a profile with an independently verified apps layout.
    /// Drop it on timeout, dismissal of the source or a failed read.
    pub fn cast_on_hdmi1(&self) -> Option<CastOnHdmi1> {
        if self.switch != Some(AppsInput::Cast) {
            return None;
        }
        CastOnHdmi1::new(&self.before)
    }

    /// Only the source is confirmed here. The app still needs its own
    /// matching display receipt before the phone can see its identity.
    pub fn confirm_source(self, after: Option<&Snapshot>) -> Option<LocalApp> {
        let after = after?;
        let (_, selected) = after.apps_input()?;
        (selected && self.before.same_inputs(after)).then_some(self.app)
    }
}

pub(super) struct Launch {
    app: LocalApp,
    pub(super) deadline: Option<Instant>,
}

impl Home {
    pub(super) fn retains_local_page(&self) -> bool {
        self.launched.as_ref().is_some_and(|entry| {
            self.screen.page == entry.app.page()
                && self.screen.input.is_some_and(|i| i.source == Source::Apps)
        })
    }

    /// Call only for a resolved local app after observing the apps source.
    /// A display receipt for the new revision is still required.
    pub fn launch_local(&mut self, app: &LocalApp, now: Instant) -> Reply {
        if let Some(event) = self.expire(now) {
            return event;
        }
        if self.deadline().is_some() || self.screen.input.is_none_or(|i| i.source != Source::Apps) {
            return Reply::Ignored;
        }
        let Some(until) = now.checked_add(self.timeout) else {
            return Reply::Ignored;
        };
        self.screen.focus = app.focus();
        self.screen.page = app.page();
        self.screen.notice = None;
        self.launched = Some(Launch {
            app: app.clone(),
            deadline: Some(until),
        });
        self.paint(Reply::Paint)
    }

    /// A cached identity is not evidence of a visible window.
    pub fn visible_local(&self) -> Option<&LocalApp> {
        let launch = self.launched.as_ref()?;
        (launch.deadline.is_none() && self.screen.ready && self.retains_local_page())
            .then_some(&launch.app)
    }

    /// Ignore an exit or drawing failure belonging to an older invocation.
    pub fn end_local(&mut self, revision: u64) -> Reply {
        if self.launched.is_none() || revision != self.screen.revision {
            return Reply::Ignored;
        }
        self.close(Reply::Closed)
    }
}
