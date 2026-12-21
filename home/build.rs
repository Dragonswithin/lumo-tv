// SPDX-License-Identifier: GPL-2.0-or-later
use std::env;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=fonts.py");
    println!("cargo:rerun-if-changed=../m60/ui/assets.py");
    println!("cargo:rerun-if-env-changed=LUMO_FONTS");
    let ok = Command::new("python3")
        .args(["-Bs", "fonts.py"])
        .arg(env::var_os("OUT_DIR").unwrap())
        .status()
        .expect("Python 3 is required to prepare Home text");
    assert!(
        ok.success(),
        "Install Pillow and DejaVu Sans or set LUMO_FONTS"
    );
}
