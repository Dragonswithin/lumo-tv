// SPDX-License-Identifier: GPL-2.0-or-later
//! Gives the shared modules of the Cast receiver the shape that Amazon's media pipeline expects.
fn main() {
    println!("cargo:rustc-check-cfg=cfg(amazon, chrome_72, no_chromium)");
    println!("cargo:rustc-cfg=amazon");
    println!("cargo:rerun-if-changed=build.rs");
}
