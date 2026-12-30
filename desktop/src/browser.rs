// SPDX-License-Identifier: GPL-2.0-or-later
//! The desktop's browser: one web engine for each live tab, inside the session's memory and
//! freezer groups. The engine comes from the mounted image and the browser's folders from
//! the desktop's disk, see `Parts`. No program, path, address or setting ever comes from a
//! page or from the browser's window.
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
//! Every tab has its own mounts and its own network, in which nothing is up. There is no way
//! to the Internet or the home yet, `network` has the parts for it.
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

use std::io::{Error, ErrorKind, Result};
use std::path::Path;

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
    /// One folder with `assets/index.html` for each name in `PAGES`. One that is missing
    /// cannot be opened.
    pub pages: &'a Path,
    /// `browser` on the desktop's disk, with `profile`, `cookies` and `Downloads`.
    pub keep: &'a Path,
}

/// The offline pages, in the order in which the browser's window numbers them.
const PAGES: [&str; 5] = ["plain", "medium", "heavy", "pressure", "desk"];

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
}
