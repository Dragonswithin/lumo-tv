// SPDX-License-Identifier: GPL-2.0-or-later
//! Lumo Desktop, an optional extra. `docs/desktop.md` has the whole picture.
//!
//! The root program `lumo-desktop` (`main.rs`) uses `store`, `home`, `disk` and `place` to
//! put the image and Home together, `session` to run and pause the desktop as its own user,
//! and `visit` to serve Base. `repair` is for a damaged Home, and `install` takes the desktop
//! from a USB drive (feature `install`). `mcp` answers an assistant's questions about all that
//! and changes nothing, and `health` keeps a few numbers for it. `browser` and `network` are for the tabs. Only the helper in the image, `bin/bridge-guest.rs`, uses `bridge`,
//! `input`, `layer`, `request`, `window`, `windows` and `wire` (feature `inside`).
//!
//! Base never sees the Wayland socket. It gets a read-only picture file, rectangles and
//! fixed-size numbers, see `channel` and `visit`. `lumo_line::desktop` has the messages, the
//! size of the picture and the folder, which Base needs too.
#[cfg(feature = "inside")]
mod bridge;
pub mod browser;
pub mod channel;
pub mod disk;
mod exit;
pub use exit::RemoteExit;
pub mod health;
pub mod home;
#[cfg(feature = "inside")]
mod input;
#[cfg(feature = "install")]
pub mod install;
#[cfg(feature = "inside")]
mod keymap;
#[cfg(feature = "inside")]
mod layer;
#[cfg(feature = "install")]
pub mod mcp;
pub mod network;
mod offline;
pub mod pcm;
pub mod place;
mod policy;
pub mod repair;
#[cfg(feature = "inside")]
pub mod request;
pub mod session;
pub mod stages;
pub mod store;
mod trouble;
#[cfg(feature = "inside")]
mod typing;
pub use trouble::Trouble;
pub mod visit;
#[cfg(feature = "inside")]
mod window;
#[cfg(feature = "inside")]
pub mod windows;
#[cfg(feature = "inside")]
mod wire;

#[cfg(feature = "inside")]
pub use bridge::Bridge;
#[cfg(feature = "inside")]
pub use layer::Frame;
pub use lumo_line::desktop::{FRAME_BYTES, HEIGHT, Rect, WIDTH};
pub use lumo_line::hid::Input;
use std::io;

fn invalid(s: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
