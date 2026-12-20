// SPDX-License-Identifier: GPL-2.0-or-later
//! Window-local, two-slot package store. All offsets belong exclusively
//! to virtual-apps. Never use a physical disk, flash or a firmware slot.
use super::Origin;
use crate::{
    Result,
    uio::{Device, Region},
};
use ring::{digest, signature};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    sync::atomic::{Ordering, fence},
};

const BLOCK: usize = 65536;
const SELECT: usize = BLOCK;
const QUALITY: usize = SELECT + 4;
const STAGING: usize = SELECT + 8;
const SOUND: usize = SELECT + 12;
const WATCH: usize = 4 * BLOCK;
const SAVED: usize = WATCH + 4;
const DATA: [usize; 2] = [WATCH + 16, WATCH + 1040];
const PAGE: usize = 6 * BLOCK;
const CATALOG: usize = 7 * BLOCK;
const RUNTIME: usize = 1 << 20;
const SIZE: usize = 4 << 20;
const INVALID: &str = "Package could not be verified.";
const OFFLINE: &str = "Catalog unavailable. Installed apps still work.";
const UNAVAILABLE: &str = "Browser unavailable.";
const SLOT: [usize; 3] = [2 * BLOCK, 3 * BLOCK, 5 * BLOCK];
const WATCH_SLOT: usize = 2;
const WATCH_MARKER: u32 = u32::from_le_bytes(*b"WL01");
const VERSION: [u32; 2] = [u32::from_le_bytes(*b"JV01"), u32::from_le_bytes(*b"JV02")];

#[cfg(target_arch = "arm")]
const EXPECTED: &[u8; 32] = include_bytes!(env!("M60_BROWSER_HASH"));
#[cfg(not(target_arch = "arm"))]
const EXPECTED: &[u8; 32] = &[0; 32];

pub struct Store {
    ram: Region,
    key: [u8; 32],
    ready: bool,
}

pub struct Stage {
    index: usize,
    bytes: Vec<u8>,
    copied: usize,
}

impl Stage {
    pub fn percent(&self) -> u8 {
        (self.copied * 100 / self.bytes.len()) as u8
    }
}

fn valid_document(body: &[u8], origin: Origin, version: u8) -> Result<Value> {
    let mut data: Value = serde_json::from_slice(body).map_err(|_| INVALID)?;
    if origin != Origin::Page {
        let scripts = if version == 1 {
            json!(["main.js"])
        } else {
            json!(["main.js", "search.js"])
        };
        let (id, permissions) = match (origin, version) {
            (Origin::Jellyfin, 1 | 2) => (
                "org.lumo.jellyfin",
                json!(["jellyfin.library", "media.playback"]),
            ),
            (Origin::Watchlist, 1) => ("org.lumo.watchlist", json!(["storage.local"])),
            _ => return Err(INVALID),
        };
        let expected = json!({
            "id":id, "name":origin.name(), "publisher":"Lumo lab",
            "version":version, "api":1, "entry":"index.html", "scripts":scripts,
            "permissions":permissions
        });
        if data["manifest"] != expected {
            return Err(INVALID);
        }
        data.as_object_mut().ok_or(INVALID)?.remove("manifest");
    }
    if data.as_object().map(|o| o.len()) != Some(3)
        || ["html", "css", "script"].iter().any(|key| {
            !data[*key]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 32768)
        })
    {
        return Err(INVALID);
    }
    data["type"] = json!("open");
    data["library"] = json!(origin == Origin::Jellyfin);
    data["version"] = json!(version);
    Ok(data)
}

impl Store {
    pub fn open() -> Option<Self> {
        let ram = Device::open("virtual-apps").ok()?.map(0, SIZE).ok()?;
        if ram.word(0) != u32::from_le_bytes(*b"LWA2") {
            return None;
        }
        let key = std::array::from_fn(|i| ram.byte(8 + i));
        Some(Self {
            ram,
            key,
            ready: false,
        })
    }

    fn read(&self, offset: usize, len: usize) -> Vec<u8> {
        (offset..offset + len).map(|i| self.ram.byte(i)).collect()
    }

    fn record(&self, offset: usize) -> Result<Vec<u8>> {
        let n = self.ram.word(offset) as usize;
        if !(1..=48064).contains(&n) {
            return Err(INVALID);
        }
        Ok(self.read(offset + 4, n))
    }

    fn verified<'a>(&self, record: &'a [u8]) -> Result<&'a [u8]> {
        let (sig, body) = record.split_at_checked(64).ok_or(INVALID)?;
        signature::UnparsedPublicKey::new(&signature::ED25519, self.key)
            .verify(body, sig)
            .map_err(|_| INVALID)?;
        Ok(body)
    }

    fn verify_package(&self, record: &[u8], index: usize) -> Result<Value> {
        let (origin, version) = if index == WATCH_SLOT {
            (Origin::Watchlist, 1)
        } else {
            (Origin::Jellyfin, index as u8 + 1)
        };
        valid_document(self.verified(record)?, origin, version)
    }

    fn package(&self, index: usize) -> Result<Value> {
        let bytes = self.record(SLOT[index])?;
        self.verify_package(&bytes, index)
    }

    pub fn watchlist(&self) -> bool {
        self.ram.word(WATCH) == WATCH_MARKER
    }

    fn saved(&self) -> Result<String> {
        let offset = match self.ram.word(SAVED) {
            1 => DATA[0],
            2 => DATA[1],
            _ => return Ok(String::new()),
        };
        let len = self.ram.word(offset) as usize;
        if len > 512 {
            return Err(INVALID);
        }
        String::from_utf8(self.read(offset + 4, len)).map_err(|_| INVALID)
    }

    pub fn save(&self, data: &str) -> Result<()> {
        if !self.watchlist() || data.len() > 512 {
            return Err("Local storage unavailable.");
        }
        let index = usize::from(self.ram.word(SAVED) == 1);
        let offset = DATA[index];
        for (i, b) in data.bytes().enumerate() {
            self.ram.put_byte(offset + 4 + i, b);
        }
        self.ram.put_word(offset, data.len() as u32);
        fence(Ordering::Release);
        self.ram.put_word(SAVED, index as u32 + 1);
        Ok(())
    }

    pub fn version(&self) -> u8 {
        let marker = self.ram.word(SELECT);
        VERSION
            .iter()
            .position(|&v| v == marker)
            .map_or(0, |i| i as u8 + 1)
    }

    fn commit(&self, version: u8) {
        fence(Ordering::Release);
        self.ram.put_word(
            SELECT,
            if version == 0 {
                0
            } else {
                VERSION[usize::from(version - 1)]
            },
        );
        fence(Ordering::SeqCst);
        self.ram.put_word(STAGING, 0);
    }

    pub fn recover(&self) -> Option<&'static str> {
        let version = self.version();
        let staging = self.ram.word(STAGING);
        let interrupted =
            staging != 0 && staging != self.ram.word(SELECT) && staging != self.ram.word(WATCH);
        let damaged_watch = self.watchlist() && self.package(WATCH_SLOT).is_err();
        if damaged_watch {
            self.uninstall_watchlist();
        }
        self.ram.put_word(STAGING, 0);
        if version != 0 && self.package(usize::from(version - 1)).is_err() {
            if self.restore().is_ok() {
                return Some("Restored the previous verified version.");
            }
            self.uninstall();
            return Some("No verified app found. Install again.");
        }
        if damaged_watch {
            return Some("Watchlist needs to be installed again.");
        }
        if interrupted {
            Some("Installation interrupted. Previous settings kept.")
        } else {
            None
        }
    }

    pub fn alternate_audio(&self) -> bool {
        self.version() != 0 && self.ram.word(SOUND) == 1
    }

    pub fn set_audio(&self, alternate: bool) {
        if self.version() != 0 {
            self.ram.put_word(SOUND, u32::from(alternate));
        }
    }

    pub fn prefers_720(&self) -> bool {
        self.version() != 0 && self.ram.word(QUALITY) == 720
    }

    pub fn set_quality(&self, lower: bool) {
        if self.version() != 0 {
            self.ram.put_word(QUALITY, if lower { 720 } else { 1080 });
        }
    }

    // The manager shows the download size until v2 is installed, then
    // the size of the retained v1 that can be restored without the catalog.
    pub fn offer_bytes(&self, offline: bool) -> usize {
        let offset = match self.version() {
            _ if offline => CATALOG + (WATCH_SLOT + 1) * BLOCK,
            0 => CATALOG + BLOCK,
            1 => CATALOG + 2 * BLOCK,
            _ => SLOT[0],
        };
        (self.ram.word(offset) as usize).min(48064)
    }

    fn next(&self, offline: bool) -> Result<usize> {
        if offline && !self.watchlist() {
            return Ok(WATCH_SLOT);
        }
        if !offline && self.version() < 2 {
            return Ok(self.version() as usize);
        }
        Err("Already up to date.")
    }

    fn marker(index: usize) -> u32 {
        if index == WATCH_SLOT {
            WATCH_MARKER
        } else {
            VERSION[index]
        }
    }

    pub fn begin(&self, offline: bool) -> Result<Stage> {
        let index = self.next(offline)?;
        let catalog = self.record(CATALOG).map_err(|_| OFFLINE)?;
        let index_data = self.verified(&catalog).map_err(|_| OFFLINE)?;
        if index_data.len() != 4 + 32 * SLOT.len() || !index_data.starts_with(b"LC02") {
            return Err(OFFLINE);
        }
        let bytes = self.record(CATALOG + (index + 1) * BLOCK)?;
        let at = 4 + index * 32;
        if digest::digest(&digest::SHA256, &bytes).as_ref() != &index_data[at..at + 32] {
            return Err(INVALID);
        }
        self.verify_package(&bytes, index)?;
        self.ram.put_word(STAGING, Self::marker(index));
        self.ram.put_word(SLOT[index], 0);
        Ok(Stage {
            index,
            bytes,
            copied: 0,
        })
    }

    // Pace the copy across UI ticks so Back, Home and a virtual restart
    // can interrupt it. Publish the selector last, after a full read-back.
    pub fn advance(&self, stage: &mut Stage) -> Result<bool> {
        if self.ram.word(STAGING) != Self::marker(stage.index)
            || self.next(stage.index == WATCH_SLOT)? != stage.index
        {
            return Err(INVALID);
        }
        let offset = SLOT[stage.index];
        let end = (stage.copied + stage.bytes.len().div_ceil(8)).min(stage.bytes.len());
        for i in stage.copied..end {
            self.ram.put_byte(offset + 4 + i, stage.bytes[i]);
        }
        stage.copied = end;
        if end < stage.bytes.len() {
            return Ok(false);
        }
        self.ram.put_word(offset, end as u32);
        if self.record(offset)? != stage.bytes || self.package(stage.index).is_err() {
            self.ram.put_word(offset, 0);
            return Err(INVALID);
        }
        if stage.index == 0 {
            self.ram.put_word(QUALITY, 0);
            self.ram.put_word(SOUND, 0);
        }
        if stage.index == WATCH_SLOT {
            self.ram.put_word(SAVED, 0);
            fence(Ordering::Release);
            self.ram.put_word(WATCH, WATCH_MARKER);
            fence(Ordering::SeqCst);
            self.cancel();
        } else {
            self.commit(stage.index as u8 + 1);
        }
        Ok(true)
    }

    pub fn cancel(&self) {
        self.ram.put_word(STAGING, 0);
    }

    pub fn restore(&self) -> Result<()> {
        if self.version() != 2 {
            return Err("No previous version.");
        }
        self.package(0)?;
        self.commit(1);
        Ok(())
    }

    pub fn uninstall(&self) {
        self.commit(0);
        for i in (SELECT..WATCH).step_by(4) {
            self.ram.put_word(i, 0);
        }
    }

    pub fn uninstall_watchlist(&self) {
        self.ram.put_word(WATCH, 0);
        fence(Ordering::SeqCst);
        for i in (WATCH..PAGE).step_by(4) {
            self.ram.put_word(i, 0);
        }
    }

    pub fn document(&self, origin: Origin) -> Result<Value> {
        if origin == Origin::Page {
            return valid_document(&self.record(PAGE)?, origin, 0);
        }
        if origin == Origin::Watchlist {
            if !self.watchlist() {
                return Err(INVALID);
            }
            let mut page = self.package(WATCH_SLOT)?;
            page["storage"] = json!(self.saved()?);
            return Ok(page);
        }
        let i = self.version().checked_sub(1).ok_or(INVALID)?;
        self.package(usize::from(i))
    }

    pub fn prepare_runtime(&mut self) -> Result<()> {
        if self.ready {
            return Ok(());
        }
        let n = self.ram.word(4) as usize;
        if !(1..=SIZE - RUNTIME).contains(&n) {
            return Err(UNAVAILABLE);
        }
        let bytes = self.read(RUNTIME, n);
        if digest::digest(&digest::SHA256, &bytes).as_ref() != EXPECTED {
            return Err(UNAVAILABLE);
        }
        // The kernel's private RAM root is discarded on every boot.
        fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o500)
            .open("/browser")
            .and_then(|mut f| f.write_all(&bytes))
            .map_err(|_| UNAVAILABLE)?;
        self.ready = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
