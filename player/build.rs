// SPDX-License-Identifier: GPL-2.0-or-later
//! Host tests use the system Opus library. TV builds must supply the
//! matching static archive from tools/player-opus.sh.
use std::env;
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=LUMO_PLAYER_OPUS");
    let target = env::var("TARGET").unwrap();
    if target == "armv7-unknown-linux-musleabihf" {
        let path = env::var("LUMO_PLAYER_OPUS").expect("run tools/player-opus.sh");
        let archive = Path::new(&path);
        assert!(
            archive.is_absolute()
                && !path.contains(['\r', '\n'])
                && archive.ends_with("libopus.a")
                && archive
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file() && m.len() > 0),
            "LUMO_PLAYER_OPUS must name an absolute path to libopus.a"
        );
        println!("cargo:rerun-if-changed={path}");
        println!(
            "cargo:rustc-link-search=native={}",
            archive.parent().unwrap().display()
        );
        println!("cargo:rustc-link-lib=static=opus");
    } else {
        assert_eq!(
            target,
            env::var("HOST").unwrap(),
            "unexpected Player target"
        );
        println!("cargo:rustc-link-lib=dylib=opus");
    }
}
