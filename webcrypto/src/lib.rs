// SPDX-License-Identifier: GPL-2.0-or-later
//! The TV's Netflix program and its signed program in the sealed part of the chip, with a process
//! between them.
//!
//! The program runs unchanged and loads `xtask_webcrypto_NativeNf.aload` itself: it asks for memory
//! that the chip can see, puts a message there and sends its address over a numbered channel. That
//! takes 18 functions of four libraries of the maker, and devices that reach every register of the
//! chip. A program that talks to the internet must not have those. So this library stands in for the
//! four, and a helper has the real ones:
//!
//! - `calls` has the 18 functions under the maker's names, in the program's process.
//! - `client` keeps the program's copy of the chip's memory and passes each call on.
//! - `wire` is what goes between the two.
//! - `sealed` is the helper, started from this same file, with the maker's libraries unchanged.
//!
//! The addresses are the real ones. So the messages can name other memory of the program inside of
//! them, and nobody has to know their form. Before a message is sent, all memory of the program goes
//! to the helper, and after a reply all of it comes back.
//!
//! The one thing the helper cannot check is what a message says inside: a program that has been taken
//! over could name an address that is not its own. The signed program decides what it does with that.
//!
//! `old_libc`, the Cast receiver's, gives Rust what the TV's glibc lacks.
//!
//! `libwebcrypto.so` is shown to the program as `libarmorgate.so`, `librmchannel.so`, `libllad.so` and
//! `libCPUComm.so`, and the connection to the helper is file `client::FILE`.
pub mod client;
pub mod wire;

#[cfg(feature = "calls")]
mod calls;
#[cfg(all(feature = "calls", target_arch = "arm"))]
#[path = "../../cast/src/old_libc.rs"]
mod old_libc;
// The kernel's filter is the one of the Cast receiver's helper. It reports through `sealed::say`.
#[cfg(feature = "calls")]
mod sealed;
