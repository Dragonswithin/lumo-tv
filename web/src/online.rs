// SPDX-License-Identifier: GPL-2.0-or-later
//! Web apps from the Internet. Base starts `lumo-web net-look` when somebody opens Hub's
//! App Store or the page with the list, and `lumo-web net-install SHA256` when they have agreed to
//! one app. Nothing asks by itself. The exit status is an `Outcome`.
//!
//! `web/list.sh` makes the list and signs it with a key for this list alone. `KEY` is its public
//! half. The head is that of `lumo_start::usb`. The list names every app with its digest, so
//! the packages have no signature of their own, and from there on an app takes the same way
//! as one from a USB drive (`Store::put`).
//!
//! `lumo-player fetch` does the downloads, as its own user and without a word about the TV.
//! `look` keeps the last good list in `KEPT`, where Base reads it after a restart. A list with a
//! lower number is refused, so nobody can bring an old one back, and `take` installs only what the
//! kept list has.
use crate::package::{App, MAX_APP, MAX_HEADER, digest, hash, read_small, require, write_new};
use crate::store::{Store, sync};
use crate::usb::{header, whole};
use lumo_line::desktop::Outcome;
use lumo_line::web::{LIST as KEPT, valid_id};
use lumo_start::{clean, usb};
use serde::Deserialize;
use serde_json::Value;
use std::fs;
use std::io::{ErrorKind, Result};
use std::path::Path;
use std::process::{Command, Stdio};

/// The files of one release. GitHub replaces them without a commit, and the address stays.
const ADDRESS: &str = "https://github.com/Dragonswithin/lumo-tv/releases/download/web-apps/";
const FILE: &str = "lumo-web-apps.bin";
const KIND: &[u8; usb::KIND] = b"Lumo weblist 1\n\0";
/// 64 hexadecimal digits. Without them no list is good, and `look` contacts nobody.
const KEY: &str = include_str!("../list.pub");
const PLAYER: &str = "/system/bin/lumo-player";
/// Room for some hundred apps.
const MAX_LIST: u64 = 128 << 10;

#[derive(Deserialize)]
struct List {
    format: u8,
    /// Each list has a higher one than the list before it.
    number: u64,
    /// Descriptions as in the packages, without their files but with `sha256`, `size` of the
    /// package and `bytes` on the TV.
    apps: Vec<Value>,
}

/// Print the digest and the description of every app, in two lines each.
pub fn look(root: &Path) -> Result<Option<Outcome>> {
    // A build without a key takes no list, so it doesn't ask for one either.
    if public(KEY).is_none() {
        return Ok(Some(Outcome::NotOwners));
    }
    let list = match fetch(FILE, MAX_LIST)? {
        Ok(file) => accept(root, &file, KEY)?,
        Err(outcome) => Err(outcome),
    };
    match list {
        Ok(list) => list.apps.iter().filter_map(entry).for_each(|(sha, app)| {
            println!("{sha}\n{app}");
        }),
        Err(outcome) => return Ok(Some(outcome)),
    }
    Ok(None)
}

/// Install the app with this digest from the kept list. The caller holds `Store::lock`.
pub fn take(store: &Store<'_>, sha: &str) -> Result<Outcome> {
    require(digest(sha), "expected a digest from net-look")?;
    let kept = read_small(&store.root.join(KEPT)).unwrap_or_default();
    let Some((name, size)) = package(&kept, sha, KEY) else {
        return Ok(Outcome::NoFile);
    };
    match fetch(&name, size)? {
        Ok(body) if hash(&body) != sha => Ok(Outcome::NotOwners),
        Ok(body) if App::read(header(&body)).is_err() => Ok(Outcome::OtherVersion),
        Ok(body) => store.put(&body, sha),
        Err(outcome) => Ok(outcome),
    }
}

fn fetch(name: &str, most: u64) -> Result<std::result::Result<Vec<u8>, Outcome>> {
    if !Path::new(PLAYER).is_file() {
        return Ok(Err(Outcome::NoDrive));
    }
    let output = Command::new(PLAYER)
        .args(["fetch", &format!("{ADDRESS}{name}"), &most.to_string()])
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()?;
    let is_whole = output.status.success();
    Ok(is_whole
        .then_some(output.stdout)
        .ok_or(Outcome::DriveFailed))
}

/// The list in this file, which is then the kept one.
fn accept(root: &Path, file: &[u8], key: &str) -> Result<std::result::Result<List, Outcome>> {
    let list = match read(file, key) {
        Ok(list) => list,
        Err(outcome) => return Ok(Err(outcome)),
    };
    let (kept, draft) = (root.join(KEPT), root.join(".web-list-new"));
    let before = read_small(&kept).unwrap_or_default();
    // A damaged list, or one with the key of another build, says nothing about its age.
    if read(&before, key).is_ok_and(|before| before.number > list.number) {
        return Ok(Err(Outcome::NotOwners));
    }
    if before != file {
        match fs::remove_file(&draft) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => write_new(&draft, file, false)?,
        }
        fs::rename(&draft, &kept)?;
        sync(root)?;
    }
    Ok(Ok(list))
}

fn read(mut file: &[u8], key: &str) -> std::result::Result<List, Outcome> {
    let key = public(key).ok_or(Outcome::NotOwners)?;
    let body = whole(&mut file, KIND, &key, MAX_LIST)?;
    let list = serde_json::from_slice(&body).ok();
    list.filter(|list: &List| list.format == 1)
        .ok_or(Outcome::OtherVersion)
}

fn public(text: &str) -> Option<[u8; clean::KEY]> {
    let text = text.trim_end();
    let mut key = [0; clean::KEY];
    if !digest(text) {
        return None;
    }
    for (byte, pair) in key.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(key)
}

fn entry(app: &Value) -> Option<(&str, &Value)> {
    let sha = app["sha256"].as_str().filter(|sha| digest(sha))?;
    app["id"].as_str().filter(|id| valid_id(id))?;
    Some((sha, app))
}

/// The name of the package's file and its size.
fn package(list: &[u8], sha: &str, key: &str) -> Option<(String, u64)> {
    let list = read(list, key).ok()?;
    let (_, app) = list.apps.iter().filter_map(entry).find(|e| e.0 == sha)?;
    let most = MAX_APP + MAX_HEADER as u64 + 1;
    let size = app["size"].as_u64().filter(|&size| size <= most)?;
    let id = app["id"].as_str()?;
    Some((format!("{id}-{}.lwa", &sha[..12]), size))
}

#[cfg(test)]
mod tests;
