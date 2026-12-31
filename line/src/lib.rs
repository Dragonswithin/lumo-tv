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
//! A program can also bring a `page` along for the menu of the TV. All of them write English,
//! and `language` has the words for the other languages of the screen. The optional player
//! keeps an extra connection open for the duration of a visit.
//!
//! `sum` is the one SHA-256 of all programs, for a few bytes at a time, and `erase`
//! overwrites what was secret.
//!
//! `desktop` has the messages of the optional desktop. They are the only ones that are not lines.
//! `streaming` has the list of the streaming apps and how Base starts one, and `marks` what such an
//! app hears about the TV in the browser's name. `look` lets somebody see such an app from afar.
//!
//! `wait` sleeps until one of several files has something to read, and a `mailbox` is such
//! a file for things from another thread.
pub mod cast;
pub mod client;
pub mod desktop;
#[cfg(feature = "dice")]
pub mod dice;
pub mod erase;
pub mod graphics;
pub mod hid;
pub mod hub;
pub mod json;
pub mod language;
pub mod lines;
pub mod look;
pub mod mailbox;
pub mod marks;
pub mod page;
pub mod player;
pub mod pointer;
pub mod process;
pub mod radio;
pub mod reset;
pub mod server;
pub mod streaming;
pub mod sum;
pub mod transport;
#[cfg(any(test, feature = "typing"))]
pub mod typing;
mod wait;
pub mod web;

pub use wait::wait;

/// Nanoseconds on the TV's monotonic clock. Phone stamps a fresh controller
/// key before queuing it, so Base can compare it with a displayed question.
pub fn controller_time() -> Option<u64> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the kernel writes a single timespec into our local variable.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &raw mut time) } != 0 {
        return None;
    }
    u64::try_from(time.tv_sec)
        .ok()?
        .checked_mul(1_000_000_000)?
        .checked_add(u64::try_from(time.tv_nsec).ok()?)
}
