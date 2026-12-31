// SPDX-License-Identifier: GPL-2.0-or-later
//! Installs or updates the desktop from a USB drive: `lumo-desktop install`, which Base starts
//! from the menu while no desktop is open.
//!
//! `package` checks the owner's signature before anything is written. The image is hashed
//! while it goes into a draft, and only a whole one with the right hash gets a stamp
//! (`Store::offer`). Until then the present desktop stays as it is, also after a power cut or
//! when somebody pulls the drive out. Nothing on the drive ever runs.
//!
//! `drive` mounts the drive for this process alone. The owner's key is at the end of
//! `lumo-first`, the first program of the TV, on the partition below the running release.
use crate::home;
use crate::place;
use crate::store::{INTERFACE, Stamp, Store};
use crate::trouble::Trouble;
use lumo_line::desktop::{HOME, Outcome};
use lumo_start::{SYSTEM, clean, cover};
use ring::digest::{Context, SHA256};
use std::fmt::Write as _;
use std::io::{ErrorKind, Read, Result, Write};
use std::path::Path;

mod drive;
pub(crate) mod package;

/// One piece in memory.
const PIECE: usize = 1 << 20;
/// After this much, wait until it is on the card. Otherwise the memory fills up with what is
/// still to be written, and the percents would be a promise only.
const SYNC: u64 = 16 << 20;

/// Only once, in a process with a single thread. `tell` hears each new percent.
pub fn run(store: &Store, tell: &mut dyn FnMut(u8)) -> std::result::Result<Outcome, Trouble> {
    let base = store.mount_point()?;
    let free = home::free(store.folder())?;
    place::separate()?;
    let system = Path::new(SYSTEM);
    cover::lift(system)?;
    let key = lumo_first::package::key_of(&system.join(clean::FIRST))?;
    let parts = drive::parts()?;
    if parts.is_empty() {
        return Ok(Outcome::NoDrive);
    }
    place::small(&base)?;
    match drive::lend(&base, &parts, package::FILE, |file| {
        Ok(copy(store, file, &key, free, tell))
    }) {
        Ok(done) => done,
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Outcome::NoFile),
        Err(error) => {
            eprintln!("the drive: {error}");
            Ok(Outcome::DriveFailed)
        }
    }
}

fn copy(
    store: &Store,
    mut file: impl Read,
    key: &[u8; clean::KEY],
    free: u64,
    tell: &mut dyn FnMut(u8),
) -> std::result::Result<Outcome, Trouble> {
    let stamp = match package::head(&mut file, key) {
        Ok(Some(stamp)) => stamp,
        Ok(None) => return Ok(Outcome::NotOwners),
        Err(_) => return Ok(Outcome::DriveFailed),
    };
    if stamp.interface != INTERFACE {
        return Ok(Outcome::OtherVersion);
    }
    // The right size and name don't prove that every byte is still right. Whoever installs
    // the same one again perhaps does so because it doesn't open.
    if let Some(present) = store.has(&stamp)?
        && hash(present, stamp.bytes, |_| Ok(()), tell).is_ok_and(|hash| hash == stamp.sha256)
    {
        return Ok(Outcome::SameVersion);
    }
    store.tidy()?;
    // An update needs room for both images. Without a Home there has to be room for one too,
    // or the new desktop couldn't open.
    let has_home = store.folder().join(HOME).symlink_metadata().is_ok();
    let needed = home::RESERVE + if has_home { 0 } else { home::SIZE };
    // The drafts that `tidy` has just deleted would only make this larger.
    if free < stamp.bytes.saturating_add(needed) {
        return Ok(Outcome::NoSpace);
    }
    let done = fill(store, file, &stamp, tell);
    if !matches!(done, Ok(Outcome::Installed)) {
        let _ = store.tidy();
    }
    done
}

fn fill(
    store: &Store,
    file: impl Read,
    stamp: &Stamp,
    tell: &mut dyn FnMut(u8),
) -> std::result::Result<Outcome, Trouble> {
    let mut draft = store.draft(stamp.bytes)?;
    let mut waiting = 0;
    let mut storage = None;
    let keep = |piece: &[u8]| {
        waiting += piece.len() as u64;
        let done = draft.write_all(piece).and_then(|()| match waiting {
            SYNC.. => {
                waiting = 0;
                draft.sync_data()
            }
            _ => Ok(()),
        });
        done.map_err(|error| {
            let kind = error.kind();
            storage = Some(error);
            kind.into()
        })
    };
    let hash = hash(file, stamp.bytes, keep, tell);
    if let Some(error) = storage {
        return Err(error.into());
    }
    match hash {
        Ok(hash) if hash == stamp.sha256 => {}
        // The drive has another image than the one that was signed, or only a part of it.
        Ok(_) => return Ok(Outcome::NotOwners),
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(Outcome::NotOwners),
        Err(_) => return Ok(Outcome::DriveFailed),
    }
    store.offer(&draft, stamp)?;
    Ok(Outcome::Installed)
}

/// The SHA-256 of exactly `bytes` bytes, which also go to `keep`.
pub(crate) fn hash(
    mut file: impl Read,
    bytes: u64,
    mut keep: impl FnMut(&[u8]) -> Result<()>,
    tell: &mut dyn FnMut(u8),
) -> Result<String> {
    let mut sum = Context::new(&SHA256);
    let mut buffer = vec![0; PIECE];
    let (mut done, mut told) = (0, None);
    while done < bytes {
        let size = (bytes - done).min(PIECE as u64) as usize;
        let piece = &mut buffer[..size];
        file.read_exact(piece)?;
        sum.update(piece);
        keep(piece)?;
        done += size as u64;
        let percent = (done * 100 / bytes) as u8;
        if told.replace(percent) != Some(percent) {
            tell(percent);
        }
    }
    let mut text = String::new();
    for byte in sum.finish().as_ref() {
        let _ = write!(text, "{byte:02x}");
    }
    Ok(text)
}

#[cfg(test)]
mod tests;
