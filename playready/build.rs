// SPDX-License-Identifier: GPL-2.0-or-later
//! The loader of the TV starts this library as a program, see `src/sealed.rs`.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("TARGET").unwrap() == "armv7-unknown-linux-gnueabihf" {
        println!("cargo:rustc-cdylib-link-arg=--entry=lumo_playready_start");
    }
}
