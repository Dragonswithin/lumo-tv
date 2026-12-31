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
//! - `decoder` is the decoder for films, as the programs call it, and `place` where the picture goes.
//!   `memory` is where they leave the packets, `sound` prepares AAC, and `film` feeds the base through
//!   the `media` of the receiver.
//! - `licence` of the receiver passes on what Cobalt's Widevine part asks about keys, to a process
//!   that has the sealed part of the chip. `orders` reads which packets Cobalt wants to have opened.
//! - `certificate` fetches what that part needs once per TV, in place of the `curl` it would start.
//! - `about` answers what the TV is, and `utility` has a queue, a decoder for base64 and a log.
//! - `refuse` answers no to everything else, above all to PlayReady.
//! - `crash` writes into the log where a program stopped, and leaves the rest to the program.
//!
//! What the launcher has to leave open: the screen helper at `frames::SCREEN`, the keys at
//! `keys::FILE`, for films the connection `lumo_line::cast::media::SOCKET` with the memory beside it, and
//! for protected ones `lumo_line::cast::seal::SOCKET`. The environment has the facts of `about`. The
//! program's name for itself is that of the link it is started through, see `manager`.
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
    pub mod licence;
    pub mod media;
    #[cfg(target_arch = "arm")]
    mod old_libc;
    pub mod straight;
}
// The shared files name each other from the root.
use shared::{cxx, directfb, frames, graphics, licence, straight};

mod about;
mod certificate;
mod crash;
mod decoder;
mod fade;
mod film;
mod keys;
mod manager;
mod memory;
mod orders;
mod place;
mod refuse;
mod sound;
mod utility;
mod window;

use window::WINDOW_MORE;

/// What the libraries answer for "done" and for "did not work".
const DONE: i32 = 0;
const FAILED: i32 = -1;
fn answer(is_done: bool) -> i32 {
    if is_done { DONE } else { FAILED }
}

/// What the shared `media` asks other parts of the receiver.
mod av_settings {
    /// The programs show their films on a screen as large as the base's.
    pub fn on_page(area: [f32; 4]) -> [f32; 4] {
        area
    }
    pub fn has_dolby_vision() -> bool {
        false
    }
}
fn gain(_: i32) -> f32 {
    1.0
}
/// For objects that stay until the end of the program.
unsafe extern "C" fn keep(_: cxx::This) {}

fn say(text: &str) {
    eprintln!("lumo-programs: {text}");
}
