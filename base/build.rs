// SPDX-License-Identifier: GPL-2.0-or-later
//! Prepares the letters for `src/text.rs` with `fonts.py`, so that the TV needs no font.
use std::env;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=fonts.py");
    println!("cargo:rerun-if-env-changed=LUMO_FONTS");
    let mut script = Command::new("python3");
    script.args(["-Bs", "fonts.py"]);
    script.arg(env::var_os("OUT_DIR").expect("Cargo names a folder"));
    let done = script.status().expect("Python 3 must be installed");
    assert!(
        done.success(),
        "fonts.py needs Pillow and DejaVu Sans, see above"
    );
}
