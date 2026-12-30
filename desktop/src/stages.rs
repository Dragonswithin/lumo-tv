// SPDX-License-Identifier: GPL-2.0-or-later
//! Where the time goes while the desktop opens: one line for each step on standard error,
//! with the milliseconds since `begin`. Base sends that to nowhere, so only a person at a
//! terminal and the guest's `visit` see it. The lines have fixed words and no names.
use std::sync::OnceLock;
use std::time::Instant;

static BEGIN: OnceLock<Instant> = OnceLock::new();

pub fn begin() {
    BEGIN.get_or_init(Instant::now);
}

/// This step is over. Without `begin` it says nothing.
pub fn over(step: &str) {
    if let Some(begin) = BEGIN.get() {
        eprintln!("{:>6} ms  {step}", begin.elapsed().as_millis());
    }
}
