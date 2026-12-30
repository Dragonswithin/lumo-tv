// SPDX-License-Identifier: GPL-2.0-or-later
//! Only the optional Hub writes this file. An install is a verified copy of
//! one app, independent of the catalog. Pins and removal change atomically.
use crate::package::{MAX_APPS, MAX_BYTES, Package};
use lumo_line::hub::PINS;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const LIBRARY: &str = "library.json";
const STAGE: &str = "library.new";
// Both lists and their small amount of metadata must fit this even at capacity.
const LIMIT: usize = MAX_BYTES * MAX_APPS + 4096;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Installed {
    pub app: Package,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Library {
    /// Ordered card IDs. Remaining installed cards follow in the default order.
    pub pins: Option<Vec<String>>,
    pub apps: Vec<Installed>,
    pub assistant: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub offers: BTreeMap<String, Package>,
    pub rejected: usize,
}

/// Refuse links, directories and special files before reading any app data.
fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    if !path.symlink_metadata()?.is_file() {
        return Err(ErrorKind::InvalidData.into());
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut data = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(ErrorKind::FileTooLarge.into());
    }
    Ok(data)
}

impl Catalog {
    /// A small, explicitly supplied local shelf. An absent shelf is normal.
    /// Never scan a drive, run a downloaded program or look for a network.
    pub fn load(folder: &Path) -> Self {
        let mut catalog = Self::default();
        if !folder.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return catalog;
        }
        let Ok(entries) = fs::read_dir(folder) else {
            return catalog;
        };
        let mut paths = Vec::new();
        for entry in entries.take(MAX_APPS * 2 + 1) {
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "lumo") {
                paths.push(path);
            }
        }
        paths.sort();
        for path in paths {
            let app = read(&path, MAX_BYTES)
                .ok()
                .and_then(|data| serde_json::from_slice::<Package>(&data).ok());
            if let Some(app) = app.filter(Package::valid)
                && path.file_stem().is_some_and(|stem| stem == app.id.as_str())
                && catalog.offers.len() < MAX_APPS
            {
                catalog.offers.insert(app.id.clone(), app);
            } else {
                catalog.rejected += 1;
            }
        }
        catalog
    }
}

impl Library {
    pub fn app(&self, id: &str) -> Option<&Installed> {
        self.apps.iter().find(|item| item.app.id == id)
    }

    pub fn available(&self, id: &str) -> bool {
        match id.strip_prefix("app.") {
            Some(app) => self.app(app).is_some_and(|item| item.enabled),
            None => lumo_line::hub::card(id),
        }
    }

    pub(crate) fn valid(&self) -> bool {
        let pins = self.pins.as_deref().unwrap_or_default();
        let unique: BTreeSet<_> = pins.iter().collect();
        let ids: BTreeSet<_> = self.apps.iter().map(|item| &item.app.id).collect();
        self.apps.len() <= MAX_APPS
            && ids.len() == self.apps.len()
            && self.apps.iter().all(|item| item.app.valid())
            && pins.len() <= PINS
            && unique.len() == pins.len()
            && pins.iter().all(|pin| self.available(pin))
    }

    pub fn load(folder: &Path) -> Result<Self> {
        // Only the uncommitted stage owned by this instance is disposable.
        match fs::remove_file(folder.join(STAGE)) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let data = match read(&folder.join(LIBRARY), LIMIT) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            other => other?,
        };
        let mut library = serde_json::from_slice::<Self>(&data)?;
        // Older favorites could include individual sockets and tools. Keep
        // the order of surviving apps and the first shortcut to Inputs.
        if let Some(pins) = &mut library.pins {
            let mut inputs = pins.iter().any(|id| id == "inputs");
            pins.retain_mut(|id| match id.as_str() {
                "signal" | "guide" | "assistant" => false,
                "hdmi1" | "hdmi2" | "hdmi3" | "hdmi4" | "hdmi5" => {
                    *id = "inputs".into();
                    !std::mem::replace(&mut inputs, true)
                }
                _ => true,
            });
        }
        if !library.valid() {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(library)
    }

    pub fn save(&self, folder: &Path) -> Result<()> {
        if !self.valid() {
            return Err(ErrorKind::InvalidData.into());
        }
        // Removing the last app with otherwise untouched preferences
        // leaves no data behind. A chosen pin order is still a preference.
        if self == &Self::default() {
            match fs::remove_file(folder.join(LIBRARY)) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        } else {
            self.replace(folder)?;
        }
        // The rename or removal is authoritative even if durability
        // across a subsequent power cut cannot be confirmed.
        if File::open(folder).and_then(|dir| dir.sync_all()).is_err() {
            eprintln!("Hub could not confirm the library across a power cut.");
        }
        Ok(())
    }

    fn replace(&self, folder: &Path) -> Result<()> {
        let data = serde_json::to_vec(self)?;
        if data.len() > LIMIT {
            return Err(ErrorKind::FileTooLarge.into());
        }
        let stage = folder.join(STAGE);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&stage)?;
        let mut commit = || -> Result<()> {
            file.write_all(&data)?;
            file.sync_all()?;
            if read(&stage, LIMIT)? != data {
                return Err(Error::other("Hub library did not verify"));
            }
            fs::rename(&stage, folder.join(LIBRARY))
        };
        if let Err(e) = commit() {
            let _ = fs::remove_file(stage);
            return Err(e);
        }
        Ok(())
    }
}
