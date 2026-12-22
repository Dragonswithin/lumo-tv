// SPDX-License-Identifier: GPL-2.0-or-later
//! Input list and current-leaf responses for an already authenticated client.
//! The platform supplies fresh observations. This module has no I/O and
//! never assumes that returning a command changed the selected source.
use crate::{Observation, remote};
use lumo_manager::{Port, Source};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The TV's word for the current input once it has slept, until the next change.
/// Its list of inputs is right all the same.
const UNKNOWN: &str = "unknown";

/// Only fields understood by the handset may cross this boundary.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct Input {
    pub cname: String,
    pub name: String,
    pub custom_name: String,
    pub enabled: bool,
    pub visible: bool,
    pub selected: bool,
}

/// A verified logical selection. A normal input needs an agreeing leaf, or a TV that
/// has no name for its current input after sleep. Only a scoped Cast launch can use
/// the separate physical HDMI-1 check.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Snapshot {
    rows: Vec<Input>,
    selected: usize,
}

/// The adapter chooses a fixed operation from the observed input list.
/// A phone never supplies a platform source name for an app launch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppsInput {
    Cast,
    SmartCast,
}

mod overlay;
pub use overlay::{CastOnHdmi1, CastSample};

fn label(value: &str) -> bool {
    value.len() <= 128 && !value.chars().any(char::is_control)
}

impl Snapshot {
    /// The adapter must bracket the current source with two independent
    /// lists. Never repair a mismatch by guessing which source won. A TV that
    /// says "unknown" contradicts nothing, so the two lists decide alone.
    pub fn reconcile(before: Vec<Input>, current: &str, after: &[Input]) -> Option<Self> {
        if before.is_empty() || before.len() > 32 || before != after {
            return None;
        }
        let mut selected = None;
        let mut ids = BTreeSet::new();
        for (i, row) in before.iter().enumerate() {
            if row.cname.is_empty()
                || row.cname.len() > 64
                || !row.cname.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-')
                })
                || !ids.insert(row.cname.as_str())
                || row.name.trim().is_empty()
                || !label(&row.name)
                || !label(&row.custom_name)
            {
                return None;
            }
            let agrees = current == row.cname || current == UNKNOWN;
            if row.selected && (!agrees || selected.replace(i).is_some()) {
                return None;
            }
        }
        Some(Self {
            selected: selected?,
            rows: before,
        })
    }

    pub fn list(&self) -> Value {
        json!({"STATUS":{"RESULT":"SUCCESS"},
               "ITEMS":[{"CNAME":"current_inputs","VALUE":self.rows}]})
    }

    pub fn view(&self) -> Observation {
        // Reconciliation guarantees a single selection and typed flags.
        remote::observe(&self.list()).expect("validated input list")
    }

    pub(crate) fn apps_input(&self) -> Option<(AppsInput, bool)> {
        let mut entries = self.rows.iter().filter_map(|row| {
            let input = match row.cname.as_str() {
                "cast" => AppsInput::Cast,
                "smartcast" => AppsInput::SmartCast,
                _ => return None,
            };
            Some((input, row))
        });
        let (input, row) = entries.next()?;
        (entries.next().is_none() && row.enabled && row.visible).then_some((input, row.selected))
    }

    /// The platform may change only selection flags between dispatch
    /// and readback. A rename or a permission change also invalidates it.
    pub(crate) fn same_inputs(mut self, after: &Self) -> bool {
        self.rows[self.selected].selected = false;
        let Some(row) = self.rows.get_mut(after.selected) else {
            return false;
        };
        row.selected = true;
        self.rows == after.rows
    }

    fn leaf(&self, hash: u64) -> Value {
        json!({"STATUS":{"RESULT":"SUCCESS"},"ITEMS":[{
            "CNAME":"current_input","VALUE":self.rows[self.selected].name,
            "ENABLED":"TRUE","READONLY":"FALSE","HASHVAL":hash
        }]})
    }
}

/// A consumed request and its exact starting point. Own this value
/// until one independent observation settles an ambiguous platform call.
#[must_use]
pub struct PendingSwitch {
    before: Snapshot,
    target: Port,
}

/// The result describes the selected input. It cannot establish who
/// changed the source or whether a video signal is present.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    Target,
    Unchanged,
    Overridden,
    Unknown,
}

impl PendingSwitch {
    pub fn target(&self) -> Port {
        self.target
    }

    /// Consume this observation opportunity even on a missing or conflicting
    /// reply. The caller must not replay the original request.
    pub fn resolve(self, observed: Option<&Snapshot>) -> Selection {
        let Some(after) = observed else {
            return Selection::Unknown;
        };
        if after == &self.before {
            return Selection::Unchanged;
        }
        if !self.before.same_inputs(after) {
            return Selection::Unknown;
        }
        if remote::source(&after.rows[after.selected].cname) == Source::Hdmi(self.target) {
            Selection::Target
        } else {
            Selection::Overridden
        }
    }
}

/// A leaf issued by this process may authorize at most one attempt.
/// HASHVAL is a version for concurrency control, never an identity check.
/// Start a new instance with a fresh seed on every service start.
pub struct Sources {
    serial: u64,
    end: u64,
    issued: Option<Snapshot>,
}

impl Sources {
    pub fn new(seed: u64) -> Self {
        Self {
            serial: seed,
            end: u64::MAX,
            issued: None,
        }
    }

    /// Reserve a separate range for each independently recorded service
    /// start. The caller must never reuse a generation. Keep all versions
    /// positive and within a signed 32-bit client field.
    pub fn for_start(generation: u16) -> Option<Self> {
        if generation == 0 || generation > i16::MAX as u16 {
            return None;
        }
        let serial = u64::from(generation) << 16;
        Some(Self {
            serial,
            end: serial + u64::from(u16::MAX),
            issued: None,
        })
    }

    /// Invalidate a pending leaf after any observed source or list change.
    /// Include observation loss, even if the previous source later reappears.
    pub fn observe(&mut self, snapshot: Option<&Snapshot>) {
        if self.issued.as_ref() != snapshot {
            self.issued = None;
        }
    }

    /// Consecutive readers of the same state share a token. A status refresh
    /// on a second phone should not invalidate a pending action by itself.
    pub fn current(&mut self, snapshot: &Snapshot) -> Option<Value> {
        self.observe(Some(snapshot));
        if self.issued.is_none() {
            self.serial = self.serial.checked_add(1).filter(|&n| n <= self.end)?;
            self.issued = Some(snapshot.clone());
        }
        Some(snapshot.leaf(self.serial))
    }

    /// Return a typed destination exactly once. The input goes by its name or,
    /// as for the original service, by its short ID. Refuse stale lists, hidden
    /// inputs, the owner's labels and extra fields.
    /// Even an uncertain transport outcome consumes the supplied token.
    pub fn request(&mut self, fresh: &Snapshot, body: &Value) -> Option<Port> {
        self.begin(fresh, body).map(|request| request.target())
    }

    /// Keep the pre-dispatch state for a transport that can return an
    /// indeterminate result. This consumes the same version as `request`.
    pub fn begin(&mut self, fresh: &Snapshot, body: &Value) -> Option<PendingSwitch> {
        self.observe(Some(fresh));
        let issued = self.issued.as_ref()?;
        let wanted = body.get("VALUE")?.as_str()?;
        let mut rows = issued.rows.iter();
        let row = rows.find(|row| row.name == wanted || row.cname == wanted)?;
        let mut body = body.clone();
        body["VALUE"] = row.name.as_str().into();
        let Source::Hdmi(target) = remote::source(&row.cname) else {
            return None;
        };
        let list = issued.list();
        let current = issued.leaf(self.serial);
        if remote::switch_body(&list, &current, &list, target) != Some(body) {
            return None;
        }
        Some(PendingSwitch {
            before: self.issued.take()?,
            target,
        })
    }
}
