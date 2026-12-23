// SPDX-License-Identifier: GPL-2.0-or-later
//! Keeps the picture of a PC whole when the TV loses the setting for it without Lumo.
//!
//! Some pictures need Game Low Latency (`lumo_home::settings::keep_picture`), and nobody can
//! turn it off with Lumo then. The TV turns it on when a picture begins to need it. Two ways
//! are left to lose it:
//!
//! - Each picture mode has its own value for it, and one of the owner's modes has the same
//!   value on all inputs. Someone may have turned it off on HDMI-5, where that does no harm.
//!   If the TV then goes from one mode to another that needs it as well, it stays off.
//! - The TV's own menu lets anyone turn it off.
//!
//! The TV tells its manager about each new picture mode, whoever has chosen it. About its menu
//! it only says which key someone has pressed, on the TV's remote or on a phone. It says both
//! before the picture changes. `Picture` therefore looks a little later, and once more in case
//! the TV was busy.
use lumo_home::settings::keep_picture;
use lumo_home::tv::Tv;
use std::time::{Duration, Instant};

/// When to look after the TV has named a new picture mode or a key.
const LOOKS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(4)];

#[derive(Default)]
pub struct Picture {
    /// The looks that are still to come.
    due: [Option<Instant>; LOOKS.len()],
}

impl Picture {
    /// The picture may change now. Of several times in a row only the last one counts, so
    /// nothing happens while someone goes through the picture modes.
    pub fn changed(&mut self, now: Instant) {
        self.due = LOOKS.map(|after| Some(now + after));
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.due.into_iter().flatten().min()
    }

    pub fn expire(&mut self, tv: &mut impl Tv, now: Instant) {
        if self.deadline().is_none_or(|due| now < due) {
            return;
        }
        for look in &mut self.due {
            *look = look.filter(|due| now < *due);
        }
        // If the TV refuses the first time, there is a second one. After that it stays as it
        // is, and a phone can still turn the setting on.
        let _ = keep_picture(tv);
    }
}
