// SPDX-License-Identifier: GPL-2.0-or-later
//! Tells the shared files of `cast/src/media` that these programs do not know Chromium's classes.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(amazon, chrome_72, no_chromium)");
    println!("cargo:rustc-cfg=no_chromium");
}
