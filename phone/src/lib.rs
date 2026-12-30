// SPDX-License-Identifier: GPL-2.0-or-later
//! Lets phones and other remotes in the home network control Lumo TV.
//!
//! The TV has the same interface as with its original programs, so everything that was
//! made for them goes on working: Lumo Remote, Home Assistant and others. This program is
//! only the door. What the TV shows and does is up to the base, and the network belongs
//! to `lumo-net`. It asks both over their sockets (`program`) and keeps no copy of what
//! they answer.
//!
//! - `service`: the program at work.
//! - `server`, `connection`, `http`: the encrypted connections and the requests on them.
//! - `announce`, `responder`, `dns`: how others in the home network find the TV.
//! - `identity`: the certificate by which a phone recognizes its TV.
//! - `api`: who may ask for what. The answers are in the modules after it.
//! - `pairing`, `phones`: how a phone gets its key, and which ones have one.
//! - `pages`: the same in the menu of the TV.
//! - `setup`: the first pairing over Bluetooth with a code on the TV. Only with the feature
//!   `bluetooth-setup`, which no release has.
//! - `about`, `device`: what this TV is.
//! - `settings`, `inputs`: everything that can be set, and what the TV tells about itself.
//! - `network`: how the TV is connected, and the radio networks.
//! - `keys`: the keys of a remote control.
//! - `launch`: shortcuts to installed Hub programs.
//! - `mcp`: the door for AI assistants, and what they can do.
//! - `reply`: the form of all answers.
//! - `state`: what the base says about the TV.
//! - `store`: the files of the program.
//! - `chance`: random numbers.
//! - `system`: calls to the kernel.
pub mod about;
pub mod announce;
pub mod api;
mod bluetooth;
pub mod chance;
pub mod connection;
pub mod device;
pub mod dns;
#[cfg(test)]
mod hostile;
pub mod http;
pub mod identity;
pub mod inputs;
pub mod keys;
mod launch;
pub mod mcp;
pub mod network;
pub mod pages;
pub mod pairing;
pub mod phones;
pub mod program;
pub mod reply;
pub mod responder;
pub mod server;
pub mod service;
pub mod settings;
#[cfg(feature = "bluetooth-setup")]
pub mod setup;
pub mod state;
pub mod store;
pub mod system;
