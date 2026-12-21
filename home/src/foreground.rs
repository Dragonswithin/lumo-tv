// SPDX-License-Identifier: GPL-2.0-or-later
//! Read the current local app over Home's private, ordered control stream.
//! The adapter authenticates the caller, pairs each request with a unique
//! number and brackets it with two independent platform observations.
use crate::{Message, Screen, inputs::Snapshot, launch::LocalApp};
use serde::Deserialize;
use serde_json::Value;
use std::num::NonZeroU64;

#[derive(Debug, PartialEq, Eq)]
pub enum Visibility<'a> {
    /// A valid reply says that no local app has a display receipt.
    Empty,
    /// No reliable answer. Do not reuse any previous identity.
    Unavailable,
    /// Return the trusted catalog entry, never JSON supplied by the display.
    Current(&'a LocalApp),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Status {
    event: String,
    request: NonZeroU64,
    screen: Screen,
    current_app: Option<Value>,
    bytes: usize,
}

#[must_use]
pub struct Query<'a> {
    request: NonZeroU64,
    expected: &'a LocalApp,
    before: &'a Snapshot,
}

impl<'a> Query<'a> {
    pub fn begin(request: u64, expected: &'a LocalApp, before: &'a Snapshot) -> Option<Self> {
        let (_, selected) = before.apps_input()?;
        if !selected {
            return None;
        }
        Some(Self {
            request: NonZeroU64::new(request)?,
            expected,
            before,
        })
    }

    pub fn message(&self) -> Message {
        Message::Foreground {
            request: self.request,
        }
    }

    /// Consume exactly one reply even if it belongs to a previous request.
    /// The transport must bound the read and discard any partial response.
    pub fn finish(self, line: &[u8], after: Option<&Snapshot>) -> Visibility<'a> {
        let unavailable = Visibility::Unavailable;
        if line.len() > 1024 || after != Some(self.before) {
            return unavailable;
        }
        let Ok(reply) = serde_json::from_slice::<Status>(line) else {
            return unavailable;
        };
        let screen = reply.screen;
        if reply.event != "foreground"
            || reply.request != self.request
            || reply.bytes != 0
            || screen.input != Some(self.before.view())
        {
            return unavailable;
        }
        let Some(identity) = reply.current_app else {
            return Visibility::Empty;
        };
        if screen.revision == 0
            || !screen.ready
            || screen.pending.is_some()
            || screen.notice.is_some()
            || screen.page != self.expected.page()
            || screen.focus != self.expected.focus()
            || identity != self.expected.identity()
        {
            return unavailable;
        }
        Visibility::Current(self.expected)
    }
}
