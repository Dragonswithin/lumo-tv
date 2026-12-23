// SPDX-License-Identifier: GPL-2.0-or-later
//! The optional parts that are installed, and which of them the owner has turned off.
//!
//! Each part has a folder in /data/lumo/extras with its program and `extra.json`
//! (home/src/extra.rs). There it can be added and removed while the TV runs, and a
//! factory reset takes it away with everything else that is not part of the system.
//! A part that is turned off has a file next to its folder, `NAME.off`, with the ID of
//! its client. The choice therefore survives a restart, and also an update that replaces
//! the folder, even if it stops halfway: that client gets no answer as long as the file
//! exists. If the owner has made no choice and the folder is damaged when the TV starts,
//! nobody can tell whose part it is, and its client counts as a phone.
//!
//! Without the folder there are no optional parts, and nothing else changes. launcher.rs
//! shows them on the page for extras, and service.rs asks them for their clients.
use crate::file::{Folder, replace};
use lumo_home::extra::Extra;
use lumo_home::extra::page::{Change, MOST, Row};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

struct Part {
    name: String,
    extra: Extra,
    /// Whom it serves, as far as its folder or the owner's choice has ever said so.
    client: Option<String>,
}

impl Part {
    fn client(&mut self) -> Option<&str> {
        if let Some(about) = self.extra.about() {
            self.client = Some(about.serves);
        }
        self.client.as_deref()
    }
}

pub struct Extras {
    /// Keeps the path in `root` valid.
    _folder: Rc<Folder>,
    root: PathBuf,
    parts: Vec<Part>,
    /// The names behind the rows of the last report, in its order.
    shown: Vec<String>,
}

/// The end of the name of a file that says that the part is off.
const OFF: &str = ".off";

/// A folder name that can also be the first half of a file name.
fn plain(name: &str) -> bool {
    let letter = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    name.len() <= 32 && name.bytes().all(letter)
}

impl Extras {
    pub fn new(folder: Rc<Folder>) -> Self {
        let mut extras = Self {
            root: folder.path().join("extras"),
            _folder: folder,
            parts: Vec::new(),
            shown: Vec::new(),
        };
        extras.refresh();
        extras
    }

    fn mark(&self, name: &str) -> PathBuf {
        self.root.join(format!("{name}{OFF}"))
    }

    /// Notice parts that have been added or deleted. A known one goes on running.
    fn refresh(&mut self) {
        let entries = fs::read_dir(&self.root).into_iter().flatten().flatten();
        let names = entries.filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let name = match entry.file_type().ok()?.is_dir() {
                true => name,
                false => name.strip_suffix(OFF)?.to_owned(),
            };
            plain(&name).then_some(name)
        });
        // One that is off has two entries here. Without its folder it stays in the list,
        // because its client still has to be turned away.
        let names: BTreeSet<_> = names.collect();
        self.parts.retain(|part| names.contains(&part.name));
        for name in names {
            if self.parts.iter().all(|part| part.name != name) {
                let mark = self.mark(&name);
                // If nobody can tell whether the owner wants it, it stays off.
                let on = matches!(fs::symlink_metadata(&mark),
                    Err(error) if error.kind() == ErrorKind::NotFound);
                let extra = Extra::new(self.root.join(&name), on);
                let client = fs::read_to_string(&mark).ok();
                let client = client.filter(|client| !client.is_empty());
                self.parts.push(Part {
                    name,
                    extra,
                    client,
                });
            }
        }
        self.parts.sort_by(|a, b| a.name.cmp(&b.name));
    }

    /// The part that this client belongs to, also while it is off or being replaced.
    pub fn of(&mut self, client: &str) -> Option<&mut Extra> {
        self.refresh();
        let mut parts = self.parts.iter_mut();
        let part = parts.find_map(|part| (part.client() == Some(client)).then_some(part))?;
        Some(&mut part.extra)
    }

    /// The rows for the page, as the TV has it now. More than `MOST` do not fit there.
    pub fn report(&mut self, now: Instant) -> Vec<Row> {
        self.refresh();
        let rows = self.parts.iter();
        let rows = rows.filter_map(|part| Some((part.name.clone(), part.extra.row(now)?)));
        let (names, rows) = rows.take(MOST).unzip();
        self.shown = names;
        rows
    }

    /// Carry out the owner's choice for one row of the last report. The next report shows
    /// what came of it. A part that is removed has a client, whose permission ends first.
    /// `forget` does that.
    pub fn change(
        &mut self,
        row: u8,
        change: Change,
        forget: impl FnOnce(&str) -> io::Result<()>,
    ) -> io::Result<()> {
        let name = self.shown.get(usize::from(row));
        let part = |part: &Part| Some(&part.name) == name;
        let at = self.parts.iter().position(part);
        let at = at.ok_or(ErrorKind::NotFound)?;
        let mark = self.mark(&self.parts[at].name);
        let part = &mut self.parts[at];
        if change == Change::On {
            gone(fs::remove_file(&mark))?;
            part.extra.turn(true);
            return sync(&self.root);
        }
        // Also before a removal, so the part stays off if that fails halfway.
        let client = part.client().unwrap_or_default().to_owned();
        replace(&mark, client.as_bytes(), None)?;
        part.extra.turn(false);
        if change == Change::Remove {
            if !client.is_empty() {
                forget(&client)?;
            }
            // Without its permission nobody has to be turned away any more. If only this
            // file is left after a power cut, the client can pair again.
            replace(&mark, b"", None)?;
            fs::remove_dir_all(self.root.join(&part.name))?;
            self.parts.remove(at);
            gone(fs::remove_file(&mark))?;
            sync(&self.root)?;
        }
        Ok(())
    }
}

fn sync(folder: &Path) -> io::Result<()> {
    File::open(folder)?.sync_all()
}

/// A file that is missing already is as good as deleted.
fn gone(deleted: io::Result<()>) -> io::Result<()> {
    match deleted {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}
