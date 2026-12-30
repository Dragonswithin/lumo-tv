// SPDX-License-Identifier: GPL-2.0-or-later
//! The desktop's browser: one web engine for each live tab, inside the session's memory and
//! freezer groups. The engine and the start page come from the mounted image and the
//! browser's folders from the desktop's disk, see `parts`. No program, path, address or
//! setting ever comes from a page or from the browser's window.
//!
//! | File | What |
//! | --- | --- |
//! | `broker` | What `visit` uses. It connects the browser's window with the tabs |
//! | `toolbar` | The messages between that window and the broker |
//! | `tabs` | The rules: which tab runs, which one sleeps, what the window hears |
//! | `engine` | One running engine, from its start until nothing of it is left |
//! | `slot`, `budget` | Its memory: the control group, and how large it may be |
//! | `child` | What its first process does as root before the engine's launcher runs |
//!
//! Every tab has its own mounts and its own network. In the one of a test page nothing is up.
//! A tab that begins with the start page has the loopback there and nothing else, with one
//! port on it. Behind that port is a relay of `network::Keeper`, but only while the person
//! allows it. It is the tab's only way out.
mod broker;
mod budget;
mod child;
mod engine;
mod slot;
mod tabs;
mod toolbar;

pub use broker::Broker;
pub(crate) use child::downloads;
pub use child::supervise;

use crate::network::Keeper;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// First argument of a tab's child, see `child::supervise`.
const MODE: &str = "--desktop-browser-tab";

// web/runtime/ipc.h at cbc13e6 with LUMO_DESKTOP, for launch and relay.
pub const UI_UID: u32 = 26189;
pub const NET_UID: u32 = UI_UID + 2;

/// Where a tab finds its parts, as this process sees them. The tab's own mounts put them
/// where the engine's launcher looks.
#[derive(Clone, Copy)]
pub struct Parts<'a> {
    /// `usr/lib/lumo-web` in the mounted image.
    pub engine: &'a Path,
    /// `usr/share/lumo-browser` there: one folder with `assets/index.html` for each name in
    /// `PAGES`. One that is missing cannot be opened.
    pub pages: &'a Path,
    /// `browser` on the desktop's disk, with `profile`, `cookies` and `Downloads`.
    pub keep: &'a Path,
    /// The way out of the tabs, and what the person allows.
    pub network: &'a Keeper,
}

/// The same, for whoever keeps them as long as the desktop runs. The permission lasts as long
/// as this does, also when the browser's window closes.
pub struct Paths {
    engine: PathBuf,
    pages: PathBuf,
    keep: PathBuf,
    network: Keeper,
}

impl Paths {
    pub fn borrow(&self) -> Parts<'_> {
        Parts {
            engine: &self.engine,
            pages: &self.pages,
            keep: &self.keep,
            network: &self.network,
        }
    }
}

/// The parts of an image that is mounted at `root`, with the desktop's disk at `disk`. None
/// if the image has no browser's window, no engine or no start page, or if the TV can't
/// start a thread. Such a desktop runs without a browser.
pub fn parts(root: &Path, disk: &Path) -> Option<Paths> {
    let engine = root.join("usr/lib/lumo-web");
    let pages = root.join("usr/share/lumo-browser");
    let needed = [
        root.join("usr/local/bin/browser-ui"),
        engine.join("launch"),
        pages.join(START).join("assets/index.html"),
    ];
    let is_there = |path: &PathBuf| path.symlink_metadata().is_ok_and(|m| m.is_file());
    if !needed.iter().all(is_there) {
        return None;
    }
    let network = Keeper::start()
        .inspect_err(|e| eprintln!("desktop: no browser: {e}"))
        .ok()?;
    Some(Paths {
        engine,
        pages,
        keep: disk.join("browser"),
        network,
    })
}

/// What a new tab shows. It is the only page whose tab has a way out.
const START: &str = "start";
/// Where the page view (`desktop-view.c` in the emulator's repository) finds the relay, on
/// the loopback of its own tab.
const PORT: u16 = 1080;
/// Beside this byte a tab's child hands over the listener on that port.
const WAY_OUT: u8 = b'L';

/// The offline pages, in the order in which the browser's window numbers them. An image for
/// a TV has only the last one. The others are for tests in a guest.
const PAGES: [&str; 6] = ["plain", "medium", "heavy", "pressure", "desk", START];

fn page(name: &str) -> Result<&'static str> {
    let known = PAGES.iter().find(|page| **page == name);
    known.copied().ok_or_else(|| ErrorKind::InvalidInput.into())
}

fn check(n: i32) -> Result<()> {
    if n < 0 {
        Err(Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_offline_pages_have_a_name() {
        for name in PAGES {
            assert_eq!(page(name).unwrap(), name);
        }
        // `secure` had its own test server and a working loopback.
        for name in [
            "",
            "secure",
            "../desk",
            "desk/assets",
            "https://example.invalid",
        ] {
            assert!(page(name).is_err(), "{name}");
        }
    }

    #[test]
    fn an_image_has_a_browser_only_with_all_its_parts() {
        let base = std::env::temp_dir().join(format!("lumo-parts-{}", std::process::id()));
        let (root, disk) = (base.join("image"), base.join("disk"));
        let needed = [
            "usr/local/bin/browser-ui",
            "usr/lib/lumo-web/launch",
            "usr/share/lumo-browser/start/assets/index.html",
        ]
        .map(|name| root.join(name));
        for path in &needed {
            assert!(parts(&root, &disk).is_none(), "without {path:?}");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let found = parts(&root, &disk).unwrap();
        let found = found.borrow();
        assert_eq!(found.engine, root.join("usr/lib/lumo-web"));
        assert_eq!(found.pages, root.join("usr/share/lumo-browser"));
        assert_eq!(found.keep, disk.join("browser"));
        for path in &needed {
            std::fs::remove_file(path).unwrap();
            assert!(parts(&root, &disk).is_none(), "without {path:?}");
            std::fs::write(path, "").unwrap();
        }
        std::fs::remove_dir_all(base).unwrap();
    }
}
