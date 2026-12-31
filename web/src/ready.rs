// SPDX-License-Identifier: GPL-2.0-or-later
//! `lumo-web ready`: does before the first app opens what every start would wait for.
//!
//! Base runs it when Hub opens on a TV with web apps. It makes the complete check that `open` needs
//! once after each start of the TV, see `seen`, and then asks the kernel to read the files of the
//! engine ahead that a start uses. No process stays. What was read is only in the file cache, which
//! gives way as soon as something else needs the memory.
//!
//! It takes no lock on the installed files, so an installation never finds them busy because of it.
//! It opens nothing, runs nothing of the engine and decides nothing: `open` still looks at every
//! file, and an error here only means that opening takes longer.
use crate::package::{App, require};
use crate::seen::Seen;
use crate::store::Store;
use lumo_line::web::{self, APPS, ENGINE};
use std::fs::OpenOptions;
use std::io::{Error, Result};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// A start reads 1 of 32 MB of the first and 3 of 14 MB of the second (mincore after a start with an
/// empty file cache, December 30, 2026). The menus' renderer in `gpu/` is not part of it at all.
const HARDLY_USED: [&str; 2] = ["/libicudata.", "/libgallium-"];

impl Store<'_> {
    pub fn get_ready(&self) -> Result<()> {
        step_back()?;
        require(self.state()? == "enabled", "web engine unavailable")?;
        let engine = self.root.join(ENGINE);
        let seen = self.marks.map(Seen::new);
        self.release.check_once(&engine, seen.as_ref())?;
        for app in web::apps(self.root)?.iter().filter(|app| app.enabled) {
            // Opening a damaged app says so. The others can still get ready.
            let _ = App::check_once(&self.root.join(APPS).join(&app.id), &app.id, seen.as_ref());
        }
        for (name, ..) in &self.release.files {
            if is_for_a_start(name) {
                read_ahead(&engine.join(name))?;
            }
        }
        Ok(())
    }
}

fn is_for_a_start(name: &str) -> bool {
    !name.starts_with("gpu/") && !HARDLY_USED.iter().any(|part| name.contains(part))
}

/// Last in line for the processor. The kernel's cfq scheduler derives the place in the line for the
/// storage from this too. Not its idle class, which could make an app that waits for the check wait
/// for ever.
fn step_back() -> Result<()> {
    // SAFETY: only integers, for this process alone. Its later threads inherit the value.
    match unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 19) } {
        0 => Ok(()),
        _ => Err(Error::last_os_error()),
    }
}

/// Files that are in memory already cost nothing here.
fn read_ahead(path: &Path) -> Result<()> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    // SAFETY: the file is open, and this only gives the kernel a hint about it.
    match unsafe { libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_WILLNEED) } {
        0 => Ok(()),
        error => Err(Error::from_raw_os_error(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Trial;
    use std::fs;

    #[test]
    fn it_checks_like_open_and_leaves_an_installation_free() {
        let trial = Trial::new();
        let store = trial.store();
        assert!(store.get_ready().is_err(), "nothing is installed");
        store.install(trial.body.as_slice()).unwrap();
        // An installation holds this lock. Neither side waits for the other or fails.
        let lock = store.lock().unwrap();
        store.get_ready().unwrap();
        drop(lock);
        fs::write(
            trial.dir.join(ENGINE).join("foreground/view"),
            b"foreground/VIEW",
        )
        .unwrap();
        assert!(store.get_ready().is_err(), "a changed file");
    }

    #[test]
    fn large_files_that_a_start_hardly_uses_stay_out_of_memory() {
        let library = "foreground/usr/lib/arm-linux-gnueabihf/";
        for name in ["libWPEWebKit-2.0.so.1", "libicuuc.so.78", "libc.so.6"] {
            assert!(is_for_a_start(&format!("{library}{name}")), "{name}");
        }
        assert!(is_for_a_start("launch"));
        assert!(!is_for_a_start(&format!("{library}libicudata.so.78")));
        assert!(!is_for_a_start(&format!("{library}libgallium-26.3.3.so")));
        assert!(!is_for_a_start("gpu/libMali.so"));
    }
}
