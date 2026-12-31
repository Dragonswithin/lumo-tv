// SPDX-License-Identifier: GPL-2.0-or-later
//! What the desktop on this TV does now, for `mcp`, without a word to it.
//!
//! The program that runs is the `lumo-desktop` that has the installed folder open, because that
//! is its lock, see `Store`. A visit (`open`) also keeps its two control groups open, see
//! `Session`: one says whether everything is frozen, which is a pause, and the other one counts
//! the memory. Root can read both through the program's open files. Between two looks the
//! program can end. Then there is simply less to see.
use lumo_line::desktop::Job;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The program with the lock, and its open files.
pub(super) struct Running {
    word: String,
    files: Vec<PathBuf>,
}

pub(super) fn look(proc: &Path, folder: &Path) -> Now {
    Now(find(proc, folder))
}

fn find(proc: &Path, folder: &Path) -> Option<Running> {
    let place = |path: &Path| fs::metadata(path).ok().map(|m| (m.dev(), m.ino()));
    let folder = place(folder)?;
    fs::read_dir(proc).ok()?.flatten().find_map(|process| {
        let number = process.file_name();
        if !number.to_str()?.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let words = fs::read_to_string(process.path().join("cmdline")).ok()?;
        let mut words = words.split('\0');
        if Path::new(words.next()?).file_name()? != "lumo-desktop" {
            return None;
        }
        let word = words.next()?.to_owned();
        let files = fs::read_dir(process.path().join("fd")).ok()?.flatten();
        let files: Vec<_> = files.map(|file| file.path()).collect();
        let has_lock = files.iter().any(|file| place(file) == Some(folder));
        has_lock.then_some(Running { word, files })
    })
}

pub(super) struct Now(Option<Running>);

impl Now {
    /// `changing` is the short time before the session is there and after it has ended.
    pub(super) fn state(&self) -> &'static str {
        match &self.0 {
            None => "closed",
            Some(running) if running.word != "open" => "working",
            Some(running) => match running.group("freezer.state").as_deref() {
                Some("THAWED") => "open",
                Some(_) => "paused",
                None => "changing",
            },
        }
    }

    /// The word of the menu's work that goes on instead of a visit.
    pub(super) fn job(&self) -> Option<&str> {
        let word = self.0.as_ref()?.word.as_str();
        Job::from_word(word).map(|_| word)
    }

    /// One of the numbers of the session's memory, in bytes.
    pub(super) fn memory(&self, name: &str) -> Option<u64> {
        self.0.as_ref()?.group(name)?.parse().ok()
    }
}

impl Running {
    /// A file of the session's own group. The program also has the roots above both groups open,
    /// and these are about the whole TV.
    fn group(&self, name: &str) -> Option<String> {
        let own = self
            .files
            .iter()
            .filter(|file| !file.join("lumo-desktop").exists());
        let text = own
            .filter_map(|file| fs::read_to_string(file.join(name)).ok())
            .next()?;
        Some(text.trim().to_owned())
    }
}
