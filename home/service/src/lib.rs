// SPDX-License-Identifier: GPL-2.0-or-later
//! Lumo's manager, which stands in for the TV's own one.
//!
//! The TV's web server hands each request of a phone to its manager, and the TV's
//! interface program tells the manager about some keys and changes. One thread handles
//! both, one after the other (main.rs). home/service/README.md shows the parts.
//!
//! - service.rs decides who gets which answer, and what an event of the TV leads to.
//! - phones.rs, pickle.rs, pairing.rs and programs.rs know who may ask.
//! - launcher.rs and window.rs show Lumo Home. extras.rs has the optional parts.
//! - picture.rs keeps the picture of a PC whole when the TV loses the setting for it.
//! - bridge.rs, color.rs, event.rs, properties.rs and television.rs are the connection to
//!   the TV.
//! - file.rs saves what has to survive a power cut.
//!
//! What a phone may read and change is not here. That is `lumo_home::smartcast`.
#![forbid(unsafe_code)]

pub mod bridge;
pub mod color;
pub mod event;
pub mod extras;
pub mod file;
pub mod launcher;
pub mod pairing;
pub mod phones;
pub mod pickle;
pub mod picture;
pub mod programs;
pub mod properties;
pub mod service;
pub mod television;
pub mod window;
