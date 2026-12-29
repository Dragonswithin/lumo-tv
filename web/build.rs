// SPDX-License-Identifier: GPL-2.0-or-later
// Only the reviewed owner release is compiled with a payload. A development
// inspector has no permission or files to start a browser.
use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (var, file) in [
        ("LUMO_WEB_RECEIPT", "receipt.json"),
        ("LUMO_WEB_PREVIOUS_RECEIPT", "previous.json"),
        ("LUMO_WEB_RETURN_RECEIPT", "return.json"),
    ] {
        println!("cargo:rerun-if-env-changed={var}");
        let receipt = env::var_os(var).map(|name| {
            let path = PathBuf::from(name);
            assert!(path.is_absolute());
            let meta = path
                .symlink_metadata()
                .expect("inspect Web Engine manifest");
            assert!(meta.is_file() && (1..=192 << 10).contains(&meta.len()));
            println!("cargo:rerun-if-changed={}", path.display());
            fs::read(path).expect("read Web Engine manifest")
        });
        let mut bytes = receipt.unwrap_or_default();
        if file != "previous.json" {
            // Let later builds find the current receipt and the one fixed
            // return destination independently of the last transition.
            let mut record = if file == "receipt.json" {
                b"Lumo Web current 1\0".to_vec()
            } else {
                b"Lumo Web return 1\0".to_vec()
            };
            record.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            record.append(&mut bytes);
            bytes = record;
        }
        fs::write(out.join(file), bytes).unwrap();
    }
}
