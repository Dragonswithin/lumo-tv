// SPDX-License-Identifier: GPL-2.0-or-later
//! How the visits with the installed image went: a few numbers in the file `HEALTH` of the
//! `Store`, for `mcp`. It has no dates and no names, and never more than `MOST` bytes.
//!
//! `main` writes it once for each visit, as the last thing. Base shows the end of the visit only
//! when this program has exited, so a person does wait for this. It has to stay one small write
//! that doesn't wait for the card. A power cut can therefore cost the numbers, and a failure
//! changes nothing for anybody.
//!
//! A visit that the TV refused, for example without memory, doesn't count. One during which
//! Base died counts like any other if there was a picture. If this program itself died, the
//! visit is missing, and so is an update that didn't start, because the image from before keeps
//! its numbers. Another image starts at zero, and so does a file that can't be read. Removing
//! the desktop, deleting its files and a reset of the TV delete it.
use crate::store::{Stamp, Store};
use crate::trouble::Trouble;
use lumo_line::desktop::HEALTH;
use std::fs::File;
use std::io::{Read, Result, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The last starts are enough to see that they get slower.
const STARTS: usize = 5;
const MOST: usize = 256;

#[derive(Debug, Default, Eq, PartialEq)]
pub struct Health {
    pub visits: u32,
    /// It ran and ended without being asked to.
    pub crashes: u32,
    /// No picture came in time.
    pub failures: u32,
    /// Milliseconds until the first picture, the newest last.
    pub starts: Vec<u32>,
}

impl Health {
    /// What is known about the image of this stamp.
    pub fn read(folder: &Path, stamp: &Stamp) -> Self {
        let mut text = String::new();
        let file = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(folder.join(HEALTH));
        let done = file.and_then(|file| file.take(MOST as u64).read_to_string(&mut text));
        let known = done.ok().and_then(|_| Self::parse(&text, &stamp.sha256));
        known.unwrap_or_default()
    }

    fn parse(text: &str, image: &str) -> Option<Self> {
        // A file without its end is only a part of one.
        let mut lines = text.strip_suffix('\n')?.split('\n');
        let mut field = |name: &str| lines.next()?.strip_prefix(name)?.strip_prefix(' ');
        if field("image")? != image {
            return None;
        }
        Some(Self {
            visits: field("visits")?.parse().ok()?,
            crashes: field("crashes")?.parse().ok()?,
            failures: field("failures")?.parse().ok()?,
            starts: field("starts")?
                .split_whitespace()
                .map(|start| start.parse().ok())
                .collect::<Option<_>>()?,
        })
    }

    fn text(&self, image: &str) -> String {
        let starts: Vec<_> = self.starts.iter().map(u32::to_string).collect();
        format!(
            "image {image}\nvisits {}\ncrashes {}\nfailures {}\nstarts {}\n",
            self.visits,
            self.crashes,
            self.failures,
            starts.join(" ")
        )
    }
}

/// One visit that is over and still has to be written down.
pub struct Note {
    folder: PathBuf,
    stamp: Stamp,
    start: Option<Duration>,
    crashed: bool,
    failed: bool,
}

impl Note {
    /// `start` is the time until the first picture, if there was one. None for a visit that
    /// doesn't count.
    pub fn of(
        store: &Store,
        start: Option<Duration>,
        done: &std::result::Result<(), Trouble>,
    ) -> Option<Self> {
        let failed = matches!(done, Err(Trouble::DidNotStart));
        if start.is_none() && !failed {
            return None;
        }
        Some(Self {
            folder: store.folder().to_owned(),
            stamp: Store::look(store.folder()).ok()?.0,
            start,
            crashed: matches!(done, Err(Trouble::Crashed)),
            failed,
        })
    }

    /// Base waits for it, as the header says. Nothing slower belongs in here.
    pub fn write(self) -> Result<()> {
        let mut health = Health::read(&self.folder, &self.stamp);
        health.visits = health.visits.saturating_add(1);
        health.crashes = health.crashes.saturating_add(self.crashed.into());
        health.failures = health.failures.saturating_add(self.failed.into());
        let start = self.start.map(|time| time.as_millis());
        let start = start.map(|ms| ms.try_into().unwrap_or(u32::MAX));
        health.starts.extend(start);
        let old = health.starts.len().saturating_sub(STARTS);
        health.starts.drain(..old);
        File::options()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.folder.join(HEALTH))?
            .write_all(health.text(&self.stamp.sha256).as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::INTERFACE;
    use crate::store::tests::Folder;
    use lumo_line::desktop::STAMP;
    use std::fs;

    fn install(folder: &Folder, image: &str) -> Stamp {
        let stamp = Stamp {
            interface: INTERFACE,
            bytes: 1,
            sha256: image.repeat(64),
        };
        fs::write(folder.0.join(STAMP), stamp.text()).unwrap();
        stamp
    }

    fn visit(store: &Store, start: Option<u64>, done: std::result::Result<(), Trouble>) {
        let start = start.map(Duration::from_millis);
        if let Some(note) = Note::of(store, start, &done) {
            note.write().unwrap();
        }
    }

    #[test]
    fn each_visit_counts_once_and_for_its_own_image() {
        let folder = Folder::new("health");
        let stamp = install(&folder, "a");
        let store = Store::open(&folder.0).unwrap();
        let read = |stamp| Health::read(&folder.0, stamp);
        visit(&store, None, Err(Trouble::NoMemory));
        visit(&store, None, Ok(()));
        assert!(!folder.0.join(HEALTH).exists(), "these had no picture");
        for ms in 1..=6 {
            visit(&store, Some(ms), Ok(()));
        }
        visit(&store, Some(1000), Err(Trouble::Crashed));
        visit(&store, None, Err(Trouble::DidNotStart));
        let seen = Health {
            visits: 8,
            crashes: 1,
            failures: 1,
            starts: vec![3, 4, 5, 6, 1000],
        };
        assert_eq!(read(&stamp), seen);

        let other = install(&folder, "b");
        assert_eq!(read(&other), Health::default(), "an update starts at zero");
        visit(&store, Some(1000), Ok(()));
        assert_eq!((read(&other).visits, read(&other).starts), (1, vec![1000]));
    }

    #[test]
    fn the_largest_numbers_fit_and_a_part_of_the_file_is_nothing() {
        let folder = Folder::new("health-size");
        let stamp = install(&folder, "a");
        let store = Store::open(&folder.0).unwrap();
        let most = Health {
            visits: u32::MAX,
            crashes: u32::MAX,
            failures: u32::MAX,
            starts: vec![u32::MAX; STARTS],
        };
        let text = most.text(&stamp.sha256);
        assert!(text.len() <= MOST, "{}", text.len());
        for end in 0..text.len() {
            fs::write(folder.0.join(HEALTH), &text[..end]).unwrap();
            assert_eq!(Health::read(&folder.0, &stamp), Health::default());
        }
        fs::write(folder.0.join(HEALTH), &text).unwrap();
        assert_eq!(Health::read(&folder.0, &stamp), most);
        visit(&store, Some(u64::MAX), Err(Trouble::Crashed));
        assert_eq!(Health::read(&folder.0, &stamp), most);
    }

    #[test]
    fn it_goes_with_the_desktop_and_with_its_files() {
        for delete in [Store::remove, Store::delete_files] {
            let folder = Folder::new("health-gone");
            install(&folder, "a");
            let store = Store::open(&folder.0).unwrap();
            visit(&store, Some(1), Ok(()));
            assert!(folder.0.join(HEALTH).exists());
            delete(&store).unwrap();
            assert!(!folder.0.join(HEALTH).exists());
        }
    }

    #[test]
    fn a_file_that_nobody_can_write_is_only_an_error() {
        let folder = Folder::new("health-full");
        install(&folder, "a");
        let store = Store::open(&folder.0).unwrap();
        fs::create_dir(folder.0.join(HEALTH)).unwrap();
        let note = Note::of(&store, Some(Duration::from_secs(1)), &Ok(())).unwrap();
        assert!(note.write().is_err());
    }
}
