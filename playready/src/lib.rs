// SPDX-License-Identifier: GPL-2.0-or-later
//! The TV's PlayReady library in a process of its own, away from the program that shows the films.
//!
//! `libplayready2tee.so` is the maker's, runs unchanged and loads the signed `xtask_playready.aload`
//! into the sealed part of the chip itself. It reads this TV's credentials for that. A program that
//! talks to the internet must have neither, so both are only in this process:
//!
//! - `maker` is the library and the calls of it that Lumo makes, in their order.
//! - `credential` is the function through which the library reads and writes its certificates. It
//!   is Lumo's own. The Netflix program has one too, which is not used.
//! - `licence` makes the program's own calls here, which come as `wire` says from
//!   `playready/program`, the library that stands in for the maker's in the program.
//! - `serve` answers those, and Base's questions to open pictures.
//! - `sealed` is the process: what it is given, what the kernel still lets it do, and its first step.
//!
//! `playready check` starts PlayReady and ends it again, to show on a TV that the library accepts
//! what it is given. `playready serve` answers a film's calls. It talks to no service itself. No serial number is given to
//! the library, and nothing it reads goes to a log.
//!
//! `old_libc`, the Cast receiver's, gives Rust what the TV's glibc lacks.
mod check;
pub mod credential;
pub mod licence;
pub mod maker;
pub mod opened;
pub mod serve;
pub mod wire;

#[cfg(target_arch = "arm")]
#[path = "../../cast/src/old_libc.rs"]
mod old_libc;
// The kernel's filter is the one of the Cast receiver's helper. It reports through `sealed::say`.
mod sealed;
