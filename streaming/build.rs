// SPDX-License-Identifier: GPL-2.0-or-later
//! The loader of the TV can start the browser's library as a program too: the process with the
//! sealed part of the chip, see `cast/src/sealed.rs`.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("TARGET").unwrap() == "armv7-unknown-linux-gnueabihf" {
        println!("cargo:rustc-cdylib-link-arg=--entry=lumo_seal_start");
    }
}
