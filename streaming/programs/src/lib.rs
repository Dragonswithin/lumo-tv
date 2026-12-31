// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV's own YouTube and Netflix programs need of the libraries around them.
//!
//! Both programs run unchanged, as they came with the TV: Cobalt, which shows YouTube and YouTube TV,
//! and Netflix. They link some twenty libraries of the TV's maker for the app manager, the facts about
//! the TV, the window, the keys, the decoder and copy protection. This one file stands in for all of
//! those, and their launcher shows it to them under each of the names. The two ask for nearly the same
//! functions, so there is one library for both:
//!
//! - `manager` tells a program that it is in front and has the screen and the sound.
//! - `window` gives it its window, and `keys` the keys of the remote through that window.
//! - `graphics` and `directfb` are those of the Cast receiver, `cast/src`. They bring the pictures of
//!   the graphics chip to the screen helper. `old_libc` gives Rust what the TV's glibc lacks.
//! - `about` answers what the TV is, and `utility` has a queue, a decoder for base64 and a log.
//! - `refuse` answers no to everything else: for now to films, and to copy protection.
//!
//! What the launcher has to leave open: the screen helper at `frames::SCREEN` and the keys at
//! `keys::FILE`. The environment has the facts of `about`. The program's name for itself is that of
//! the link it is started through, see `manager`.
//!
//! The interface was learned from the names the programs ask for, from how they call them and from
//! watching them on stand-ins. Each function here is written from what it has to do.
#![allow(
    dead_code,
    reason = "the Cast receiver uses more of the shared modules"
)]
#![allow(
    non_snake_case,
    non_upper_case_globals,
    reason = "the names are those of the maker's libraries"
)]

/// One module, so that each file finds its own parts.
#[path = "../../../cast/src"]
mod shared {
    pub mod cxx;
    pub mod directfb;
    pub mod frames;
    pub mod graphics;
    #[cfg(target_arch = "arm")]
    mod old_libc;
    pub mod straight;
}
// The shared files name each other from the root.
use shared::{cxx, directfb, frames, straight};

mod about;
mod keys;
mod manager;
mod refuse;
mod utility;
mod window;

use window::WINDOW_MORE;

/// What the libraries answer for "done" and for "did not work".
const DONE: i32 = 0;
const FAILED: i32 = -1;

fn say(text: &str) {
    eprintln!("lumo-programs: {text}");
}
