// SPDX-License-Identifier: GPL-2.0-or-later
//! What the TV's own browser needs of the libraries around it, for the optional streaming apps.
//!
//! The browser is the unchanged program that the TV came with. It links libraries of the TV's maker
//! for the platform, the screen and sound settings, the device's description, copy protection and
//! messages between programs. This one file stands in for all of them but the media library, which
//! is in `media/`, and `lumo-streaming` shows it to the browser under each of their names:
//!
//! - `platform` starts an app and grants it the screen and the sound, and hands it the keys of
//!   `keys`.
//! - `graphics` and `directfb` are those of the Cast receiver, `cast/src`, which this browser's
//!   interface still matches. So is `sys_info`. `old_libc` gives Rust what the TV's glibc lacks.
//! - `av_settings` tells the size of the screen.
//! - `licence` of the Cast receiver stands in for Widevine's library: it passes each call to the
//!   process of `sealed`, which this library also is when the loader starts it, see `build.rs`.
//! - `refuse` answers no to FairPlay, PlayReady and the messages. Nothing here reads a key, a
//!   certificate or an identifier.
//!
//! What the interface is, was learned from the names that the browser asks for and from watching it.
/// The parts of the Cast receiver's library that this one shares, inside one module so that each
/// finds its own parts. The receiver calls more of them than this browser does.
#[path = "../../cast/src"]
mod shared {
    #[allow(dead_code)]
    pub mod cxx;
    pub mod directfb;
    pub mod frames;
    pub mod graphics;
    /// The media library asks on its own whether the other process is there.
    #[allow(dead_code)]
    pub mod licence;
    pub mod old_libc;
    pub mod sealed;
    pub mod straight;
    pub mod sys_info;
}

mod av_settings;
mod keys;
mod platform;
mod refuse;

use shared::cxx::This;
// The shared parts name each other from the root.
use shared::{cxx, directfb, frames, licence, straight};
// Only the TV has the part of it that names this one from the root.
#[cfg(target_arch = "arm")]
use shared::sealed;

/// This program opens no window of its own, see `directfb`.
const WINDOW_MORE: &[(usize, directfb::Call)] = &[];

fn say(text: &str) {
    eprintln!("lumo-streaming: {text}");
}

/// For objects that stay until the end of the program.
unsafe extern "C" fn keep(_: This) {}
