// SPDX-License-Identifier: GPL-2.0-or-later
//! The loader of the TV can start the library as a program too: the helper, see `src/sealed.rs`.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The launcher takes this crate without the calls, and then there is no such step.
    let has_calls = std::env::var_os("CARGO_FEATURE_CALLS").is_some();
    if has_calls && std::env::var("TARGET").unwrap() == "armv7-unknown-linux-gnueabihf" {
        println!("cargo:rustc-cdylib-link-arg=--entry=lumo_webcrypto_start");
    }
}
