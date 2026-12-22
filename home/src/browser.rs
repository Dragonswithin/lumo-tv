// SPDX-License-Identifier: GPL-2.0-or-later
//! Get volume and other remote keys back from the TV's browser.
//!
//! The stock app manager gives some keys to the browser before any other
//! program, volume and mute among them. An invisible page of the original
//! software may react to them. The browser hands back what that page does not
//! use, and only then the TV interface changes the volume. The whole way is in
//! docs/apps/browser-stacks.md, Remote keys.
//!
//! The browser finds the page in a file that the original manager writes when
//! it starts. Without that file it still waits for the page and keeps every
//! such key. Lumo does not use the page, so its manager calls `return_keys`
//! when it starts. That turns the page off in `CAPABILITIES`, the list of what
//! this TV can do. The browser notices the change by itself, even while it
//! runs, and from then on hands the keys back at once.
//!
//! Nothing else in the list changes, because the TV interface reads it too. The
//! original manager writes the whole list again whenever it starts. Going back
//! to it therefore brings its page back as well.
use serde_json::{Map, Value};
use std::{
    fs::{self, File},
    io::{self, ErrorKind, Write},
    os::unix::fs::{MetadataExt, chown},
    path::Path,
};

pub const CAPABILITIES: &str = "/data/tv/save/scpl.capabilities.json";
/// Whether the browser uses the page.
const PAGE: &str = "CONJURE_SYSTEM_UI";
/// The TV interface reads the list into this many bytes, with one for the end.
const LIMIT: usize = 4096;

/// Returns `true` if the list had to be changed. A list that is missing,
/// damaged or without the entry stays as it is: the browser then uses no page
/// either.
pub fn return_keys(capabilities: &Path) -> io::Result<bool> {
    let text = match fs::read(capabilities) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        text => text?,
    };
    let Ok(mut list) = serde_json::from_slice::<Map<String, Value>>(&text) else {
        return Ok(false);
    };
    match list.get_mut(PAGE) {
        Some(page @ Value::Bool(true)) => *page = false.into(),
        _ => return Ok(false),
    }
    let text = serde_json::to_vec_pretty(&list)?;
    if text.len() >= LIMIT {
        return Err(ErrorKind::FileTooLarge.into());
    }
    replace(capabilities, &text)?;
    Ok(true)
}

/// A power cut may leave the old or the new list, since the TV starts with
/// both. It must not leave half of one.
fn replace(file: &Path, text: &[u8]) -> io::Result<()> {
    let old = fs::metadata(file)?;
    let part = file.with_extension("lumo");
    let written = (|| {
        let mut new = File::create(&part)?;
        new.set_permissions(old.permissions())?;
        chown(&part, Some(old.uid()), Some(old.gid()))?;
        new.write_all(text)?;
        new.sync_all()?;
        fs::rename(&part, file)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
}
