// SPDX-License-Identifier: GPL-2.0-or-later
//! Web apps from a USB drive. Base starts `lumo-web usb-look` and then `lumo-web usb-install
//! SHA256` from its menu, and no computer is needed. The exit status is an `Outcome`.
//!
//! `web/drive.sh` signs a package of `web/pack.py` and writes it as `FILE`. The head is that of
//! `lumo_start::usb`, and its text has the size and the SHA-256 of the package. The TV checks
//! the signature with the owner's key and then everything that `App::receive` checks for a
//! package from the owner's computer. A package fits into the memory, so nothing is written
//! before all of it is right, and the drive is free again by then.
//!
//! `look` changes nothing. It prints the digest and the package's own description, which Base
//! shows before anybody can agree. The exit status is then 0. `take` installs only the package
//! with that digest, also if somebody has changed drives meanwhile. An app that is there already
//! is replaced (`put`). It keeps its switch, and its sign-in if it is for the same server.
use crate::package::{App, MAX_APP, MAX_HEADER, digest, hash, read_small, require};
use crate::store::{RESERVE, Store, available, check_folder, discard, stage, sync};
use lumo_line::desktop::Outcome;
use lumo_line::web::{self, APPS, valid_id};
use lumo_start::{SYSTEM, clean, cover, usb};
use std::fs::{self, DirBuilder};
use std::io::{ErrorKind, Read, Result};
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

const FILE: &str = "lumo-app.bin";
const KIND: &[u8; usb::KIND] = b"Lumo web app 1\n\0";
/// An empty folder where only this process sees the drive.
const PLACE: &str = "/tmp/lumo-web-drive";

/// Print what the drive has: the digest, and the package's description in the next line. An
/// `Outcome` says why there is nothing.
pub fn look() -> Result<Option<Outcome>> {
    let body = match fetch()? {
        Ok(body) => body,
        Err(outcome) => return Ok(Some(outcome)),
    };
    println!(
        "{}\n{}",
        hash(&body),
        String::from_utf8_lossy(header(&body))
    );
    Ok(None)
}

/// Install the package with this digest from the drive. The caller holds `Store::lock`.
pub fn take(store: &Store<'_>, sha: &str) -> Result<Outcome> {
    require(digest(sha), "expected the digest from usb-look")?;
    match fetch()? {
        Ok(body) if hash(&body) == sha => store.put(&body, sha),
        // It is another drive than the one that somebody has agreed to.
        Ok(_) => Ok(Outcome::NoFile),
        Err(outcome) => Ok(outcome),
    }
}

/// Only once, in a process with a single thread.
fn fetch() -> Result<std::result::Result<Vec<u8>, Outcome>> {
    let place = Path::new(PLACE);
    match DirBuilder::new().mode(0o700).create(place) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
        _ => check_folder(place)?,
    }
    usb::alone(place)?;
    let system = Path::new(SYSTEM);
    cover::lift(system)?;
    let key = lumo_first::package::key_of(&system.join(clean::FIRST))?;
    let parts = usb::parts()?;
    let found = usb::lend(place, &parts, FILE, |file| Ok(read(file, &key)));
    usb::detach(place)?;
    fs::remove_dir(place)?;
    Ok(match found {
        _ if parts.is_empty() => Err(Outcome::NoDrive),
        Ok(found) => found,
        Err(e) if e.kind() == ErrorKind::NotFound => Err(Outcome::NoFile),
        Err(error) => {
            eprintln!("the drive: {error}");
            Err(Outcome::DriveFailed)
        }
    })
}

/// The whole package, if the owner has signed exactly this one and this version can read it.
fn read(file: impl Read, key: &[u8; clean::KEY]) -> std::result::Result<Vec<u8>, Outcome> {
    let body = whole(file, KIND, key, MAX_APP + MAX_HEADER as u64 + 1)?;
    match App::read(header(&body)) {
        Ok(_) => Ok(body),
        Err(_) => Err(Outcome::OtherVersion),
    }
}

/// What comes after the head, if this key has signed exactly that.
pub(crate) fn whole(
    mut file: impl Read,
    kind: &[u8; usb::KIND],
    key: &[u8; clean::KEY],
    most: u64,
) -> std::result::Result<Vec<u8>, Outcome> {
    let text = usb::signed(&mut file, kind, key).map_err(|_| Outcome::DriveFailed)?;
    let stamp = text.as_deref().and_then(stamp);
    let (bytes, sha) = stamp.ok_or(Outcome::NotOwners)?;
    if bytes > most {
        return Err(Outcome::OtherVersion);
    }
    let mut body = Vec::new();
    let done = file.take(bytes).read_to_end(&mut body);
    done.map_err(|_| Outcome::DriveFailed)?;
    if body.len() as u64 != bytes || hash(&body) != sha {
        return Err(Outcome::NotOwners);
    }
    Ok(body)
}

fn stamp(text: &str) -> Option<(u64, &str)> {
    let (bytes, sha) = text.strip_prefix("bytes ")?.split_once("\nsha256 ")?;
    let sha = sha.strip_suffix('\n').filter(|sha| digest(sha))?;
    Some((bytes.parse().ok()?, sha))
}

pub(crate) fn header(body: &[u8]) -> &[u8] {
    let end = body.iter().position(|&byte| byte == b'\n');
    &body[..end.unwrap_or(body.len())]
}

impl Store<'_> {
    /// Install this package or replace the app with the same ID. The caller holds `Store::lock`.
    pub(crate) fn put(&self, body: &[u8], sha: &str) -> Result<Outcome> {
        require(self.state()? == "enabled", "enable the Web Engine first")?;
        let app = App::read(header(body))?;
        let apps = self.root.join(APPS);
        settle(&apps)?;
        if available(self.root)? < MAX_APP + RESERVE {
            return Ok(Outcome::NoSpace);
        }
        let listed = web::apps(self.root)?;
        let Some(old) = listed.iter().find(|old| old.id == app.id) else {
            self.add(body, sha)?;
            return Ok(Outcome::Installed);
        };
        require(
            app.remember.is_none() || self.release.viewer >= 2,
            "this viewer does not support saved accounts",
        )?;
        let name = match old.enabled {
            true => app.id.clone(),
            false => format!(".off-{}", app.id),
        };
        let live = apps.join(&name);
        check_folder(&live)?;
        let before = read_small(&live.join("digest")).unwrap_or_default();
        let before = String::from_utf8(before).ok().filter(|sha| digest(sha));
        // Whoever installs the same one again perhaps does so because it doesn't open.
        if before.as_deref() == Some(sha) && App::check(&live, &app.id).is_ok() {
            return Ok(Outcome::SameVersion);
        }
        let before = before.unwrap_or_else(|| "0".repeat(64));
        let part = |kind| apps.join(format!(".web-update-{name}-{before}-{sha}-{kind}"));
        let (incoming, retired) = (part("new"), part("old"));
        stage(&apps, |draft| {
            App::receive(draft, body, sha)?;
            let server = read_small(&live.join("receipt")).and_then(|old| App::read(&old));
            if app.remember.is_some() && server.is_ok_and(|old| old.remember == app.remember) {
                crate::profile::carry(&live, draft)?;
            }
            Ok(((), incoming.clone()))
        })?;
        // Linux 3.10 can't exchange two folders at once. After a power cut in between, the next
        // installation begins with `settle`, which brings the app back.
        fs::rename(&live, &retired)?;
        if let Err(error) = fs::rename(&incoming, &live) {
            fs::rename(&retired, &live)?;
            return Err(error);
        }
        sync(&apps)?;
        discard(&retired)?;
        sync(&apps)?;
        Ok(Outcome::Installed)
    }
}

/// Finish what an interrupted update has left: an app without its folder gets the former one
/// back, and everything else of it goes.
fn settle(apps: &Path) -> Result<()> {
    if !apps.try_exists()? {
        return Ok(());
    }
    check_folder(apps)?;
    for entry in fs::read_dir(apps)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(mark) = name.to_str().and_then(|n| n.strip_prefix(".web-update-")) else {
            continue;
        };
        // An ID can have the same sign in it, and a digest can't.
        let Some([kind @ ("new" | "old"), new, old, name]) = mark
            .rsplitn(4, '-')
            .collect::<Vec<_>>()
            .first_chunk()
            .copied()
        else {
            continue;
        };
        let id = name.strip_prefix(".off-").unwrap_or(name);
        if !(digest(new) && digest(old) && valid_id(id)) {
            continue;
        }
        let is_there =
            apps.join(id).try_exists()? || apps.join(format!(".off-{id}")).try_exists()?;
        if kind == "old" && !is_there {
            fs::rename(entry.path(), apps.join(name))?;
        } else {
            discard(&entry.path())?;
        }
    }
    sync(apps)
}

#[cfg(test)]
mod tests;
