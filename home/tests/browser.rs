// SPDX-License-Identifier: GPL-2.0-or-later
//! home/src/browser.rs on made-up lists in a folder of each test's own. Whether
//! the real browser then returns the keys is checked in the emulator.
use lumo_home::browser::return_keys;
use serde_json::{Value, json};
use std::{
    fs::{self, Permissions},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

/// The folder and the list in it. Both go away together.
struct Tv(PathBuf, PathBuf);

impl Drop for Tv {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Tv {
    fn new(list: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("lumo-browser-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir(&folder).unwrap();
        let file = folder.join("scpl.capabilities.json");
        fs::write(&file, list).unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o640)).unwrap();
        Self(folder, file)
    }

    /// The list and everything else that must survive.
    fn state(&self) -> (String, u32, usize) {
        let files = fs::read_dir(&self.0).unwrap().count();
        let mode = fs::metadata(&self.1).unwrap().mode() & 0o777;
        (fs::read_to_string(&self.1).unwrap(), mode, files)
    }
}

fn list(page: bool) -> Value {
    json!({"AUDIO": ["a", "b"], "BLE": false, "CONJURE_SYSTEM_UI": page, "GeoLocation": "/x"})
}

#[test]
fn only_the_page_is_turned_off_and_only_once() {
    let tv = Tv::new(&list(true).to_string());
    assert!(return_keys(&tv.1).unwrap());
    let after = tv.state();
    let new: Value = serde_json::from_str(&after.0).unwrap();
    assert_eq!((new, after.1, after.2), (list(false), 0o640, 1));
    let written = fs::metadata(&tv.1).unwrap().ino();
    assert!(!return_keys(&tv.1).unwrap());
    assert_eq!(
        (tv.state(), fs::metadata(&tv.1).unwrap().ino()),
        (after, written)
    );
}

#[test]
fn a_list_that_already_keeps_the_page_off_is_left_alone() {
    for text in [
        list(false).to_string(),
        json!({"BLE": true}).to_string(),
        json!({"CONJURE_SYSTEM_UI": "true"}).to_string(),
        json!([true]).to_string(),
        "{\"CONJURE_SYSTEM_UI\": true".into(),
        String::new(),
    ] {
        let tv = Tv::new(&text);
        assert!(!return_keys(&tv.1).unwrap(), "{text}");
        assert_eq!(tv.state(), (text, 0o640, 1));
    }
    let tv = Tv::new("");
    fs::remove_file(&tv.1).unwrap();
    assert!(!return_keys(&tv.1).unwrap() && !tv.1.exists());
}

#[test]
fn a_power_cut_or_an_error_leaves_a_complete_list() {
    // What a power cut before the last step leaves does not matter later.
    let tv = Tv::new(&list(true).to_string());
    fs::write(tv.0.join("scpl.capabilities.lumo"), "{\"AUD").unwrap();
    assert!(return_keys(&tv.1).unwrap());
    assert_eq!(tv.state().2, 1);
    // The new list cannot be written.
    let tv = Tv::new(&list(true).to_string());
    fs::create_dir(tv.0.join("scpl.capabilities.lumo")).unwrap();
    let before = tv.state();
    assert!(return_keys(&tv.1).is_err());
    assert_eq!(tv.state(), before);
    // The TV interface would not read all of it.
    let mut long = list(true);
    long["GeoLocation"] = "x".repeat(4096).into();
    let tv = Tv::new(&long.to_string());
    let before = tv.state();
    assert!(return_keys(&tv.1).is_err());
    assert_eq!(tv.state(), before);
}
