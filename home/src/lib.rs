// SPDX-License-Identifier: GPL-2.0-or-later
//! Lumo's local screen. A screen is separate from the underlying TV input.
//! Only an explicit request to change HDMI can create a switch intent.
//! The page for optional parts (extra/page.rs) likewise only names a choice.
//! The adapter around Home carries it out.
#![forbid(unsafe_code)]

pub mod apps;
pub mod browser;
pub mod extra;
pub mod fastcgi;
pub mod foreground;
pub mod inputs;
pub mod keys;
pub mod launch;
pub mod remote;
pub mod render;
pub mod settings;
pub mod setup;
pub mod signal;
pub mod smartcast;
pub mod state;
pub mod status;
pub mod tv;

use extra::page::{Change, Installed, Place, Row};
use lumo_manager::{Event, Input, Manager, Mode, Port, Signal, Source, Target, View};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub const WIDTH: usize = 1920;
pub const HEIGHT: usize = 1080;
pub const PIXEL_BYTES: usize = WIDTH * HEIGHT * 4;
pub const PORTS: [u8; 5] = [1, 2, 3, 4, 5];

pub fn port(n: u8) -> Port {
    Port::try_from(n).expect("internal HDMI number")
}

pub fn number(p: Port) -> u8 {
    PORTS.into_iter().find(|&n| port(n) == p).unwrap()
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Copy, Clone)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    Closed,
    Home,
    Signal,
    Guide,
    Extras,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Copy, Clone)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Hdmi(Port),
    Signal,
    Guide,
    Extras,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Copy, Clone)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Home,
    Up,
    Down,
    Left,
    Right,
    Ok,
    Back,
    Exit,
}

#[derive(Debug, PartialEq, Eq, Copy, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Notice {
    Switching,
    Refused,
    Unconfirmed,
    Unavailable,
    NoSource,
    /// A change of an extra is on its way, was not confirmed, or removed it.
    Changing,
    Unchanged,
    Removed,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub source: Source,
    #[serde(default)]
    pub signal: Signal,
    /// Optional, tied to this single platform observation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<signal::Video>,
    /// A port is selectable only if it is enabled and visible.
    pub available: [bool; 5],
}

impl Observation {
    pub fn hdmi(n: u8, signal: Signal) -> Self {
        Self {
            source: Source::Hdmi(port(n)),
            signal,
            video: None,
            available: [true; 5],
        }
    }

    fn normalized(mut self) -> Self {
        if !matches!(self.source, Source::Hdmi(_)) {
            self.signal = Signal::Unknown;
        }
        self.video = self.video.filter(|info| {
            self.signal == Signal::Present && self.source == Source::Hdmi(info.port())
        });
        self
    }

    pub fn allows(self, p: Port) -> bool {
        self.available[number(p) as usize - 1]
    }

    /// A timing from a different input cannot establish video here.
    pub fn with_video(mut self, video: signal::Video) -> Self {
        if self.source == Source::Hdmi(video.port()) {
            self.video = Some(video);
            self.signal = Signal::Present;
        } else {
            self.video = None;
        }
        self
    }
}

/// The screen receives sanitized evidence, never a URL, command or device name.
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Message {
    /// Delivered only by the lab's Lumo Remote endpoint. A production
    /// transport must establish the paired identity before this boundary.
    Remote {
        method: String,
        path: String,
        body: serde_json::Value,
    },
    Observe {
        seq: u64,
        id: Option<u64>,
        view: Observation,
    },
    Ack {
        id: u64,
        accepted: bool,
    },
    Presented {
        revision: u64,
    },
    /// The trusted platform has resolved an allowed local catalog entry.
    /// Neither this event nor Ended is accepted from the handset.
    Launch {
        app: launch::LocalApp,
    },
    Ended {
        revision: u64,
    },
    /// The trusted adapter asks the running Home instance for a fresh
    /// status. This is an internal message, never a phone endpoint.
    Foreground {
        request: std::num::NonZeroU64,
    },
    /// Every installed extra, in the order of the page. The trusted adapter
    /// sends a higher number each time, also after a change it has refused.
    Extras {
        report: u64,
        rows: Vec<Row>,
    },
    Lost,
    Status,
}

#[derive(Debug, PartialEq, Eq, Serialize, Clone, Copy)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Reply {
    Snapshot,
    Foreground {
        request: std::num::NonZeroU64,
    },
    Paint,
    Ready,
    Closed,
    Pass,
    Ignored,
    Switch {
        id: u64,
        port: Port,
    },
    /// The owner's choice for one row of the latest report of extras.
    Change {
        report: u64,
        row: u8,
        change: Change,
    },
    Waiting,
    Confirmed {
        id: u64,
    },
    Refused {
        id: u64,
    },
    Unconfirmed {
        id: u64,
    },
    Overridden {
        id: u64,
    },
    Lost,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct Screen {
    pub page: Page,
    pub focus: Choice,
    pub revision: u64,
    pub ready: bool,
    pub input: Option<Observation>,
    pub pending: Option<Port>,
    pub notice: Option<Notice>,
    /// Empty while no extra is installed. Home then has no tile for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extras: Option<Place>,
}

pub struct Home {
    pub(crate) screen: Screen,
    manager: Manager,
    launched: Option<launch::Launch>,
    installed: Installed,
    timeout: Duration,
    requests: u64,
    column: u8,
}

impl Home {
    pub fn new(timeout: Duration) -> Self {
        Self {
            manager: Manager::new(Mode::Simulate, Default::default(), timeout),
            launched: None,
            installed: Installed::default(),
            timeout,
            screen: Screen {
                page: Page::Closed,
                focus: Choice::Signal,
                revision: 0,
                ready: false,
                input: None,
                pending: None,
                notice: None,
                extras: None,
            },
            column: 1,
            requests: 0,
        }
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }
    pub fn deadline(&self) -> Option<Instant> {
        let launched = self.launched.as_ref().and_then(|app| app.deadline);
        let changing = self.installed.deadline();
        [self.manager.deadline(), launched, changing]
            .into_iter()
            .flatten()
            .min()
    }

    fn paint(&mut self, reply: Reply) -> Reply {
        if !self.retains_local_page() {
            self.launched = None;
        }
        self.screen.revision += 1;
        self.screen.ready = false;
        reply
    }

    fn close(&mut self, reply: Reply) -> Reply {
        self.screen.page = Page::Closed;
        self.screen.notice = None;
        self.paint(reply)
    }

    /// The local owner removed the controlling phone, or the phone opened one of
    /// the TV's own apps. Dismiss the page and its receipt without switching the
    /// source or retrying an input command already sent to the platform. This is
    /// not a remote key.
    pub fn release_control(&mut self) {
        if self.screen.page != Page::Closed {
            self.close(Reply::Closed);
        }
    }

    fn selectable(&self, p: Port) -> bool {
        self.screen.input.is_some_and(|view| view.allows(p))
    }

    fn available(&self) -> impl Iterator<Item = Port> + '_ {
        PORTS.into_iter().map(port).filter(|&p| self.selectable(p))
    }

    fn focus_port(&mut self, candidate: Port) {
        let selected = if self.selectable(candidate) {
            Some(candidate)
        } else {
            self.available().next()
        };
        if let Some(p) = selected {
            self.column = number(p);
            self.screen.focus = Choice::Hdmi(p);
        } else {
            self.screen.focus = Choice::Signal;
        }
    }

    fn current_focus(&mut self) {
        let selected = match self.screen.input.map(|v| v.source) {
            Some(Source::Hdmi(p)) => p,
            _ => port(self.column),
        };
        self.focus_port(selected);
    }

    fn open(&mut self) -> Reply {
        self.current_focus();
        self.screen.page = Page::Home;
        self.screen.notice = self.screen.pending.map(|_| Notice::Switching);
        if self.screen.input.is_none() {
            self.screen.notice = Some(Notice::NoSource);
        }
        self.paint(Reply::Paint)
    }

    fn navigate(&mut self, key: Key) -> Reply {
        use Choice::*;
        use Key::*;
        let before = self.screen.focus;
        let extras = self.screen.extras.is_some();
        match (before, key) {
            (Hdmi(p), Left | Right) => {
                let left = key == Left;
                let next = self
                    .available()
                    .filter(|&q| {
                        if left {
                            number(q) < number(p)
                        } else {
                            number(q) > number(p)
                        }
                    })
                    .min_by_key(|&q| number(q).abs_diff(number(p)));
                if let Some(q) = next {
                    self.focus_port(q);
                }
            }
            // The tile below, with two or three of them in the row.
            (Hdmi(p), Down) => {
                self.screen.focus = match number(p) {
                    3 if extras => Guide,
                    1..=3 => Signal,
                    _ if extras => Extras,
                    _ => Guide,
                }
            }
            (Signal | Guide | Extras, Up) => self.focus_port(port(self.column)),
            (Signal, Right) | (Extras, Left) => self.screen.focus = Guide,
            (Guide, Left) => self.screen.focus = Signal,
            (Guide, Right) if extras => self.screen.focus = Extras,
            _ => {}
        }
        if before == self.screen.focus {
            return Reply::Ignored;
        }
        self.screen.notice = None;
        self.paint(Reply::Paint)
    }

    fn key(&mut self, key: Key, now: Instant) -> Reply {
        if self.screen.page == Page::Closed {
            return Reply::Pass;
        }
        if key == Key::Exit || key == Key::Back && self.screen.page == Page::Home {
            // Dismissing the overlay neither retries nor undoes an in-flight action.
            return self.close(Reply::Closed);
        }
        if self.screen.pending.is_some() {
            return Reply::Ignored;
        }
        if self.screen.page == Page::Extras {
            return self.extras_key(key, now);
        }
        if self.screen.page != Page::Home {
            if key != Key::Back {
                return Reply::Ignored;
            }
            self.screen.page = Page::Home;
            self.screen.notice = None;
            return self.paint(Reply::Paint);
        }
        if key != Key::Ok {
            return self.navigate(key);
        }
        // An unseen focus must never select something on a repeated key.
        if !self.screen.ready {
            return Reply::Ignored;
        }
        match self.screen.focus {
            Choice::Hdmi(p) => {
                if !self.selectable(p) {
                    return Reply::Ignored;
                }
                self.requests += 1;
                let request = Input::Request {
                    id: self.requests,
                    target: Target::Hdmi(p),
                };
                match self.manager.handle(request, now) {
                    Event::AlreadyCurrent { .. } => self.close(Reply::Closed),
                    Event::Simulate {
                        id,
                        target: Target::Hdmi(port),
                    } => {
                        self.screen.pending = Some(port);
                        if let Some(input) = &mut self.screen.input {
                            input.video = None;
                        }
                        self.screen.notice = Some(Notice::Switching);
                        self.paint(Reply::Switch { id, port })
                    }
                    _ => Reply::Ignored,
                }
            }
            choice => {
                self.screen.page = match choice {
                    Choice::Signal => Page::Signal,
                    Choice::Extras => Page::Extras,
                    _ => Page::Guide,
                };
                self.screen.extras = self.screen.extras.map(|_| Place::default());
                self.screen.notice = None;
                self.paint(Reply::Paint)
            }
        }
    }

    fn complete(&mut self, event: Event) -> Reply {
        match event {
            Event::Confirmed { id } => {
                self.screen.pending = None;
                self.current_focus();
                self.close(Reply::Confirmed { id })
            }
            Event::Rejected { id } => {
                self.screen.pending = None;
                self.screen.notice = Some(Notice::Refused);
                self.paint(Reply::Refused { id })
            }
            Event::TimedOut { id } => {
                self.screen.input = None;
                self.screen.pending = None;
                self.screen.focus = Choice::Signal;
                self.screen.notice = Some(Notice::Unconfirmed);
                self.paint(Reply::Unconfirmed { id })
            }
            Event::Overridden { id } => {
                self.screen.pending = None;
                self.current_focus();
                self.close(Reply::Overridden { id })
            }
            Event::Accepted { .. } => Reply::Waiting,
            _ => Reply::Ignored,
        }
    }

    pub fn expire(&mut self, now: Instant) -> Option<Reply> {
        if self
            .launched
            .as_ref()
            .and_then(|app| app.deadline)
            .is_some_and(|until| now >= until)
        {
            return Some(self.close(Reply::Closed));
        }
        if let Some(event) = self.extras_expire(now) {
            return Some(event);
        }
        let expired = self.manager.expire(now)?;
        Some(self.complete(expired))
    }

    pub fn handle(&mut self, msg: Message, now: Instant) -> Reply {
        if let Some(event) = self.expire(now) {
            return event;
        }
        match msg {
            Message::Status => Reply::Snapshot,
            Message::Foreground { request } => Reply::Foreground { request },
            Message::Extras { report, rows } => self.extras_report(report, rows),
            Message::Launch { app } => self.launch_local(&app, now),
            Message::Ended { revision } => self.end_local(revision),
            Message::Remote { method, path, body } => {
                match remote::navigation(self.screen.page, &method, &path, &body) {
                    Some(Key::Home) => self.open(),
                    Some(key) => self.key(key, now),
                    None => Reply::Pass,
                }
            }
            Message::Presented { revision } => {
                if self.screen.page == Page::Closed
                    || self.screen.revision != revision
                    || self.screen.ready
                {
                    return Reply::Ignored;
                }
                self.screen.ready = true;
                if let Some(launch) = &mut self.launched {
                    launch.deadline = None;
                }
                Reply::Ready
            }
            Message::Lost => {
                self.manager.handle(Input::Lost {}, now);
                self.screen.input = None;
                self.screen.focus = Choice::Signal;
                self.screen.pending = None;
                self.screen.notice = Some(Notice::NoSource);
                if self.launched.is_some() {
                    return self.close(Reply::Lost);
                }
                self.paint(Reply::Lost)
            }
            Message::Ack { id, accepted } => {
                let event = self.manager.handle(Input::Ack { id, accepted }, now);
                self.complete(event)
            }
            Message::Observe { seq, id, view } => {
                let view = view.normalized();
                let observed = View {
                    source: view.source,
                    signal: view.signal,
                    app: None,
                    ready: false,
                    error: None,
                };
                let event = self.manager.handle(
                    Input::Observe {
                        seq,
                        id,
                        view: observed,
                    },
                    now,
                );
                if matches!(event, Event::Ignored { .. }) {
                    return Reply::Ignored;
                }
                let old = self.screen.input.replace(view);
                if event != Event::Observed {
                    return self.complete(event);
                }
                if id.is_none() && old.is_some_and(|v| v.source != view.source) {
                    self.current_focus();
                    return self.close(Reply::Closed);
                }
                if old == Some(view) {
                    return Reply::Snapshot;
                }
                if self.screen.notice == Some(Notice::NoSource)
                    || self.screen.notice == Some(Notice::Unconfirmed)
                {
                    self.screen.notice = None;
                }
                if let Choice::Hdmi(p) = self.screen.focus
                    && !view.allows(p)
                {
                    self.current_focus();
                    self.screen.notice = Some(Notice::Unavailable);
                }
                // A repaint needs a new display receipt. Further input
                // updates cannot extend an already outstanding deadline.
                if let Some(launch) = &mut self.launched
                    && launch.deadline.is_none()
                {
                    let Some(until) = now.checked_add(self.timeout) else {
                        return self.close(Reply::Closed);
                    };
                    launch.deadline = Some(until);
                }
                self.paint(if self.screen.page == Page::Closed {
                    Reply::Snapshot
                } else {
                    Reply::Paint
                })
            }
        }
    }
}
