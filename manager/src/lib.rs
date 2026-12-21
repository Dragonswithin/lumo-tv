// SPDX-License-Identifier: GPL-2.0-or-later
//! Source and app selection policy. This module has no I/O.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Observe,
    Simulate,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "u8")]
pub struct Port(u8);

impl TryFrom<u8> for Port {
    type Error = &'static str;
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        (1..=5)
            .contains(&value)
            .then_some(Self(value))
            .ok_or("Expected HDMI 1-5")
    }
}

/// A stable catalog ID. Never pass a page, payload, filename or command here.
#[derive(Debug, Clone, Eq, PartialEq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct AppId(String);

impl TryFrom<String> for AppId {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        let valid = (1..=64).contains(&s.len())
            && s.as_bytes()[0].is_ascii_alphanumeric()
            && s.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
            });
        valid.then_some(Self(s)).ok_or("Invalid app ID")
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    Present,
    Absent,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Hdmi(Port),
    Apps,
    Other,
}

/// A visible failure for a specific application. An offline notice can
/// appear even after the launcher has acknowledged the request.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppError {
    Offline,
    Unavailable,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    pub source: Source,
    #[serde(default)]
    pub signal: Signal,
    #[serde(default)]
    pub app: Option<AppId>,
    #[serde(default)]
    pub ready: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<AppError>,
}

impl View {
    fn normalize(mut self) -> Self {
        // An app can remain resident and even be reported after leaving it.
        if self.source != Source::Apps {
            self.app = None;
        }
        if self.app.is_none() {
            self.error = None;
        }
        self.ready &= self.app.is_some() && self.error.is_none();
        if !matches!(self.source, Source::Hdmi(_)) {
            self.signal = Signal::Unknown;
        }
        self
    }

    fn matches(&self, target: &Target) -> bool {
        match target {
            Target::Hdmi(port) => self.source == Source::Hdmi(*port),
            Target::App(app) => {
                self.source == Source::Apps && self.ready && self.app.as_ref() == Some(app)
            }
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Hdmi(Port),
    App(AppId),
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Input {
    Observe {
        seq: u64,
        id: Option<u64>,
        view: View,
    },
    Request {
        id: u64,
        target: Target,
    },
    Return {
        id: u64,
    },
    Ack {
        id: u64,
        accepted: bool,
    },
    Lost {},
    Status {},
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Observed,
    Status,
    Lost,
    /// The sole output that asks a simulator to perform work.
    Simulate {
        id: u64,
        target: Target,
    },
    Accepted {
        id: u64,
    },
    Confirmed {
        id: u64,
    },
    Rejected {
        id: u64,
    },
    Failed {
        id: u64,
        error: AppError,
    },
    Overridden {
        id: u64,
    },
    TimedOut {
        id: u64,
    },
    AlreadyCurrent {
        id: u64,
    },
    Ignored {
        reason: Reason,
    },
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    ObservationOnly,
    StaleObservation,
    UnrelatedReply,
    RepeatedRequest,
    NoObservation,
    NoPreviousInput,
    UnknownApp,
    Busy,
    InvalidRecord,
}

#[derive(Debug, Serialize)]
pub struct Pending {
    id: u64,
    target: Target,
    accepted: bool,
    #[serde(skip)]
    deadline: Instant,
}

#[derive(Debug, Serialize)]
pub struct Manager {
    mode: Mode,
    #[serde(skip)]
    catalog: BTreeSet<AppId>,
    #[serde(skip)]
    timeout: Duration,
    #[serde(skip)]
    last_id: u64,
    seq: u64,
    current: Option<View>,
    last_hdmi: Option<Port>,
    pending: Option<Pending>,
}

impl Manager {
    pub fn new(mode: Mode, catalog: BTreeSet<AppId>, timeout: Duration) -> Self {
        Self {
            mode,
            catalog,
            timeout,
            last_id: 0,
            seq: 0,
            current: None,
            last_hdmi: None,
            pending: None,
        }
    }

    pub fn current(&self) -> Option<&View> {
        self.current.as_ref()
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.pending.as_ref().map(|p| p.deadline)
    }

    /// The caller checks the deadline before handling every input, including
    /// input already in the receive buffer. No message can renew the timer.
    pub fn expire(&mut self, now: Instant) -> Option<Event> {
        if now < self.deadline()? {
            return None;
        }
        let id = self.pending.take()?.id;
        // The effect may still have happened. Wait for a new independent view.
        self.current = None;
        Some(Event::TimedOut { id })
    }

    pub fn handle(&mut self, input: Input, now: Instant) -> Event {
        // Never accept late evidence, even if a caller missed the timer.
        // Drivers should call expire first so they can emit both events.
        if let Some(event) = self.expire(now) {
            return event;
        }
        use Input::*;
        match input {
            Status {} => Event::Status,
            Lost {} => {
                self.current = None;
                self.last_hdmi = None;
                self.pending = None;
                // Keep high-water marks to reject buffered replies on reconnect.
                Event::Lost
            }
            Request { id, target } => self.request(id, Some(target), now),
            Return { id } => self.request(id, self.last_hdmi.map(Target::Hdmi), now),
            Observe { seq, id, view } => self.observe(seq, id, view.normalize()),
            Ack { id, accepted } => {
                let Some(p) = self.pending.as_mut().filter(|p| p.id == id && !p.accepted) else {
                    return Event::Ignored {
                        reason: Reason::UnrelatedReply,
                    };
                };
                if !accepted {
                    self.pending = None;
                    return Event::Rejected { id };
                }
                p.accepted = true;
                self.confirm_or(Event::Accepted { id })
            }
        }
    }

    fn request(&mut self, id: u64, target: Option<Target>, now: Instant) -> Event {
        let ignore = |reason| Event::Ignored { reason };
        if self.mode != Mode::Simulate {
            return ignore(Reason::ObservationOnly);
        }
        if id <= self.last_id {
            return ignore(Reason::RepeatedRequest);
        }
        // A refused request must never become executable on a late replay.
        self.last_id = id;
        if self.pending.is_some() {
            return ignore(Reason::Busy);
        }
        let Some(view) = &self.current else {
            return ignore(Reason::NoObservation);
        };
        let Some(target) = target else {
            return ignore(Reason::NoPreviousInput);
        };
        if matches!(&target, Target::App(app) if !self.catalog.contains(app)) {
            return ignore(Reason::UnknownApp);
        }
        if view.matches(&target) {
            return Event::AlreadyCurrent { id };
        }
        let Some(deadline) = now.checked_add(self.timeout) else {
            return ignore(Reason::InvalidRecord);
        };
        self.pending = Some(Pending {
            id,
            target: target.clone(),
            accepted: false,
            deadline,
        });
        Event::Simulate { id, target }
    }

    fn observe(&mut self, seq: u64, id: Option<u64>, view: View) -> Event {
        if seq <= self.seq {
            return Event::Ignored {
                reason: Reason::StaleObservation,
            };
        }
        if id.is_some() && self.pending.as_ref().map(|p| p.id) != id {
            return Event::Ignored {
                reason: Reason::UnrelatedReply,
            };
        }
        self.seq = seq;
        if let Source::Hdmi(port) = view.source {
            self.last_hdmi = Some(port);
        }
        self.current = Some(view);
        if id.is_none() {
            // An independent source change (e.g. the existing remote) wins.
            return self
                .pending
                .take()
                .map_or(Event::Observed, |p| Event::Overridden { id: p.id });
        }
        if let Some(p) = &self.pending
            && let Target::App(app) = &p.target
            && let Some(current) = &self.current
            && current.app.as_ref() == Some(app)
            && let Some(error) = current.error
        {
            let id = p.id;
            self.pending = None;
            return Event::Failed { id, error };
        }
        self.confirm_or(Event::Observed)
    }

    fn confirm_or(&mut self, fallback: Event) -> Event {
        let Some(p) = &self.pending else {
            return fallback;
        };
        // A matching view cannot predate the request: such a target returns
        // AlreadyCurrent above. Only a newly correlated match can confirm.
        if p.accepted && self.current.as_ref().is_some_and(|v| v.matches(&p.target)) {
            let id = p.id;
            self.pending = None;
            return Event::Confirmed { id };
        }
        fallback
    }
}
