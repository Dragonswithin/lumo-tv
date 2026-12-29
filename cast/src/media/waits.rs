// SPDX-License-Identifier: GPL-2.0-or-later
//! Who waited for whom before each packet of a track: we for the receiver or the receiver for us.
//!
//! The receiver hands over one packet and waits for our word before it gets the next one. `session`
//! says when, and each packet takes the two times along, see `lumo_line::cast::late`.
use super::session::Track;
use lumo_line::cast::late::{Way, now};

#[derive(Default)]
struct Wait {
    /// When the latest packet came, and when the receiver could hand over another one.
    pushed: u32,
    free: u32,
    idle: u32,
    blocked: u32,
}

#[derive(Default)]
pub(super) struct Waits([Wait; 2]);

impl Waits {
    /// The receiver hands over a packet.
    pub fn push(&mut self, track: Track) {
        let wait = &mut self.0[track as usize];
        wait.pushed = now();
        wait.idle = wait.pushed.wrapping_sub(wait.free);
    }

    /// It can hand over the next one.
    pub fn free(&mut self, track: Track) {
        let wait = &mut self.0[track as usize];
        wait.free = now();
        wait.blocked = wait.free.wrapping_sub(wait.pushed);
    }

    /// For the packet that has just come.
    pub fn way(&self, track: Track) -> Way {
        let wait = &self.0[track as usize];
        Way {
            pushed: wait.pushed,
            passed: 0,
            idle: wait.idle,
            blocked: wait.blocked,
        }
    }
}
