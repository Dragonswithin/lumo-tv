// SPDX-License-Identifier: GPL-2.0-or-later
//! How the programs of Lumo TV speak with each other.
//!
//! The picture, the network and the phones each have a program of their own, so that a
//! fault in one of them leaves the others alone. A program that others may ask has a
//! socket in a folder of its own (`server`), and the others connect to it (`client`).
//! Both sides send `lines`, and each line is one JSON object (`json`).
//!
//! A client sends orders, such as `{"order":"state"}`. Each of them ends with one line for
//! this client alone: `{"done":"state"}`, or `{"failed":"state","why":"a reason"}`. What
//! the order has asked for comes before that. A program can also tell all of its clients
//! some news at any time. What orders and news there are is up to each program.
//!
//! A program can also bring a `page` along for the menu of the TV.
//!
//! `wait` sleeps until one of several files has something to read, and a `mailbox` is such
//! a file for things from another thread.
pub mod cast;
pub mod client;
#[cfg(feature = "dice")]
pub mod dice;
pub mod json;
pub mod lines;
pub mod mailbox;
pub mod page;
pub mod server;
mod wait;

pub use wait::wait;
