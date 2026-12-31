// SPDX-License-Identifier: GPL-2.0-or-later
//! Where the time goes while the desktop opens: one line for each step on standard error,
//! with the milliseconds since `begin`. Base sends that to nowhere, so only a person at a
//! terminal and the guest's `visit` see it. The lines have fixed words and no names. How long the
//! first picture took is also for `health`.
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static BEGIN: OnceLock<Instant> = OnceLock::new();
static PICTURE: OnceLock<Duration> = OnceLock::new();

pub fn begin() {
    BEGIN.get_or_init(Instant::now);
}

/// This step is over. Without `begin` it says nothing.
pub fn over(step: &str) {
    if let Some(begin) = BEGIN.get() {
        eprintln!("{:>6} ms  {step}", begin.elapsed().as_millis());
    }
}

/// Base gets the first picture.
pub fn picture() {
    over("there is a wallpaper, Base gets the picture");
    if let Some(begin) = BEGIN.get() {
        PICTURE.get_or_init(|| begin.elapsed());
    }
}

/// From `begin` to `picture`, if there was one.
pub fn until_picture() -> Option<Duration> {
    PICTURE.get().copied()
}
