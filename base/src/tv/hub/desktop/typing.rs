// SPDX-License-Identifier: GPL-2.0-or-later
//! What a paired phone types into the desktop, one `Batch` of `/lumo/keyboard` at a time
//! (docs/phone-api.md). It is there whenever the desktop has the keyboard and the mouse, see
//! `Tv::desktop_has_keys`, and goes into the same queue as their reports, so a click after a
//! text can't overtake it.
//!
//! A phone that lost an answer sends the same batch again. `Visits` knows the last number of
//! each visit until the desktop ends, and then nothing is typed twice. Nothing here logs,
//! counts or prints what somebody types.
use super::Tv;
use lumo_line::desktop::Ask;
use lumo_line::typing::{Batch, Event};
use std::collections::VecDeque;
use std::time::Instant;

/// So many visits of phones are known at a time. The oldest goes first.
const VISITS: usize = 8;
/// Characters and keys that can wait, about four seconds at `AT_ONCE`.
const ROOM: usize = 2048;
/// Characters and keys per turn of the main loop, and at least a picture between two turns
/// with a rest. The desktop's programs draw each one, and `lumo-desktop` counts as gone if
/// its socket is ever full.
pub(super) const AT_ONCE: usize = 8;

#[derive(Clone, Default)]
pub(super) struct Visits(VecDeque<(u32, u64)>);

impl std::fmt::Debug for Visits {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Visits")
    }
}

impl Visits {
    fn has(&self, batch: &Batch) -> bool {
        let mut known = self.0.iter();
        known.any(|&(visit, seq)| visit == batch.visit && batch.seq <= seq)
    }

    fn note(&mut self, batch: &Batch) {
        self.0.retain(|&(visit, _)| visit != batch.visit);
        self.0.push_back((batch.visit, batch.seq));
        if self.0.len() > VISITS {
            self.0.pop_front();
        }
    }
}

impl Tv {
    /// All of the batch or nothing. Success also for one that has come before.
    pub(in crate::tv) fn type_in_desktop(
        &mut self,
        batch: &Batch,
        now: Instant,
    ) -> Result<(), &'static str> {
        let known = self.desktop.run.as_ref();
        if known.is_some_and(|run| run.visits.has(batch)) {
            return Ok(());
        }
        if !self.desktop_has_keys() {
            return Err("unavailable");
        }
        let typed: Vec<_> = batch.typed().map(Ask::Type).collect();
        if self.desktop.reports.waiting.len() + typed.len() > ROOM {
            return Err("busy");
        }
        if let Some(run) = &mut self.desktop.run {
            run.visits.note(batch);
        }
        // A key can be there only to keep the TV on, like one of a keyboard. A text never is.
        let has_text = batch.events.iter().any(|e| matches!(e, Event::Text(_)));
        if !self.only_keeps_on(false, now) || has_text {
            self.desktop.reports.waiting.extend(typed);
        }
        Ok(())
    }

    /// When the rest of a long text goes on.
    pub(in crate::tv) fn desktop_typing_at(&self) -> Option<Instant> {
        self.desktop.reports.more_at
    }
}

#[cfg(test)]
mod tests;
