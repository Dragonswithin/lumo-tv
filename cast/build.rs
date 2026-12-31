// SPDX-License-Identifier: GPL-2.0-or-later
//! Use the public FFmpeg headers to read its structures. Only the separate
//! launcher binary links the decoder. The browser's library has no need of it.
use std::env;
use std::path::PathBuf;
use std::process::Command;

fn run(command: &mut Command) {
    let status = command.status().expect("run the C compiler or archiver");
    assert!(status.success(), "{command:?} failed");
}

fn main() {
    // The loader of the TV can start the library itself, see src/sealed.rs. `lumo-cast-sign` has the
    // usual first step.
    if env::var("TARGET").unwrap() == "armv7-unknown-linux-gnueabihf" {
        println!("cargo:rustc-cdylib-link-arg=--entry=lumo_seal_start");
    }
    println!("cargo:rustc-check-cfg=cfg(cast_gpu_assets)");
    // Never set here. The libraries of streaming/media and streaming/programs share src/media.rs, and
    // each sets its own.
    println!("cargo:rustc-check-cfg=cfg(amazon, chrome_72, no_chromium)");
    println!("cargo:rerun-if-env-changed=LUMO_CAST_GPU");
    if env::var_os("CARGO_FEATURE_GPU_VIDEO").is_some()
        && env::var("TARGET").unwrap() == "armv7-unknown-linux-musleabihf"
    {
        let folder = PathBuf::from(env::var_os("LUMO_CAST_GPU").expect("run tools/cast-gpu.sh"));
        assert!(folder.is_absolute());
        for asset in ["boot", "renderer", "liblumo_window.so"] {
            let file = folder.join(asset);
            let meta = file.symlink_metadata().expect("missing graphics input");
            assert!(meta.is_file() && meta.len() != 0);
            println!("cargo:rerun-if-changed={}", file.display());
        }
        println!("cargo:rustc-cfg=cast_gpu_assets");
    }
    println!("cargo:rerun-if-changed=codec.c");
    println!("cargo:rerun-if-changed=../m60/media/color.c");
    println!("cargo:rerun-if-env-changed=LUMO_CAST_CODEC");
    if env::var_os("CARGO_FEATURE_SOFTWARE_VIDEO").is_none() {
        return;
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let arm = env::var("TARGET").unwrap() == "armv7-unknown-linux-musleabihf";
    let flags = [
        "-O3",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-ffunction-sections",
        "-fdata-sections",
    ];
    let object = out.join("codec.o");
    let color = out.join("color.o");
    let mut library = Command::new("llvm-ar");
    library
        .arg("rcs")
        .arg(out.join("libcastcodec.a"))
        .arg(&object);
    if arm {
        let dir = PathBuf::from(env::var_os("LUMO_CAST_CODEC").expect("run tools/cast-decoder.sh"));
        println!("cargo:rerun-if-changed={}/libavcodec.a", dir.display());
        println!("cargo:rerun-if-changed={}/libavutil.a", dir.display());
        let cc = dir.join("cc");
        run(Command::new(&cc)
            .args(flags)
            .arg("-I")
            .arg(dir.join("source"))
            .args(["-c", "codec.c", "-o"])
            .arg(&object));
        run(Command::new(&cc)
            .args(flags)
            .args(["-c", "../m60/media/color.c", "-o"])
            .arg(&color));
        library.arg(&color);
        println!("cargo:rustc-link-search=native={}", dir.display());
    } else {
        assert_eq!(env::var("TARGET"), env::var("HOST"));
        run(Command::new("cc")
            .args(flags)
            .args(["-c", "codec.c", "-o"])
            .arg(&object));
    }
    run(&mut library);
    println!("cargo:rustc-link-search=native={}", out.display());
}
