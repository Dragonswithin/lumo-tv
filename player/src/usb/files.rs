// SPDX-License-Identifier: GPL-2.0-or-later
//! A row never contains a path. Pin the open volume, then walk one
//! previously listed component at a time. This also confines ext volumes
//! that contain symbolic links, devices, FIFOs or other special files.
use super::{CHANGED, CHOOSE, UNREAD};
use crate::library::{Home, Item, Kind, MOST_ITEMS, Result};
use crate::words;
use lumo_line::player::usb::{EXFAT, EXT, FAT, NTFS};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata};
use std::hash::{BuildHasher, RandomState};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

// Leave room in the TV's 24-place Back stack for the picker, drive,
// group, title and track selectors. Skip no folders silently on overflow.
const DEPTH: usize = 18;
const TOO_MANY: &str = "Too many files in one folder. Open a smaller folder or use a media filter.";
const DENIED: &str = "This folder or file cannot be read. Check its permissions on the computer.";

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Stamp {
    volume: u64,
    inode: u64,
    size: u64,
    time: (i64, i64),
}

impl Stamp {
    fn of(info: &Metadata) -> Self {
        Self {
            volume: info.dev(),
            inode: info.ino(),
            size: info.len(),
            time: (info.mtime(), info.mtime_nsec()),
        }
    }
}

enum Parent {
    Root(Arc<File>),
    Folder(Arc<Entry>),
}

pub(super) struct Entry {
    id: String,
    name: OsString,
    kind: Kind,
    stamp: Stamp,
    parent: Parent,
    filter: Option<Kind>,
    depth: usize,
}

fn directory(fd: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", fd.as_raw_fd()))
}

fn open(path: &Path, folder: bool) -> Result<File> {
    let extra = if folder { libc::O_DIRECTORY } else { 0 };
    File::options()
        .read(true)
        .custom_flags(extra | libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                DENIED
            } else {
                CHANGED
            }
        })
}

fn visible(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains('/')
        && ![
            "$recycle.bin",
            "system volume information",
            "lost+found",
            "recycler",
        ]
        .iter()
        .any(|skip| name.eq_ignore_ascii_case(skip))
}

fn kind(name: &OsStr) -> Option<Kind> {
    let extension = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "jpg" | "jpeg" | "png" => Some(Kind::Photo),
        "mp4" | "m4v" | "mkv" | "webm" => Some(Kind::Video),
        "aac" | "adts" => Some(Kind::Song),
        _ => None,
    }
}

fn label(name: &OsStr) -> String {
    let plain: String = name
        .to_string_lossy()
        .chars()
        .map(|c| match c {
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let plain = plain.trim();
    if plain.is_empty() {
        "Untitled".into()
    } else {
        words::cut(plain, 128)
    }
}

impl Entry {
    pub fn length(&self) -> u64 {
        self.stamp.size
    }

    pub fn item(&self) -> Item {
        let mut item = Item::new(self.id.clone(), self.kind, label(&self.name));
        if self.kind == Kind::Photo {
            item.art = Some(format!("{}-small", self.id));
        }
        item
    }

    fn file(&self) -> Result<File> {
        let file = match &self.parent {
            Parent::Root(root) => root.try_clone().map_err(|_| CHANGED)?,
            Parent::Folder(parent) => {
                let folder = parent.file()?;
                open(
                    &directory(&folder).join(&self.name),
                    self.kind == Kind::Folder,
                )?
            }
        };
        let info = file.metadata().map_err(|_| CHANGED)?;
        if self.stamp != Stamp::of(&info)
            || !(info.is_dir() && self.kind == Kind::Folder
                || info.is_file() && self.kind != Kind::Folder)
        {
            return Err(CHANGED);
        }
        Ok(file)
    }
}

type Entries = HashMap<String, Arc<Entry>>;

#[derive(Clone, Default)]
pub(super) struct Catalog {
    // Stable while paging or returning from a title, new on every scan.
    ids: RandomState,
    roots: Arc<Entries>,
    shelf: Arc<Entries>,
}

impl Catalog {
    pub fn roots(&mut self, folder: &Path, formats: &[u8]) -> Result<Home> {
        let mut home = Home::default();
        let mut entries = Entries::new();
        for (which, code) in formats.iter().enumerate() {
            let format = match *code {
                FAT => "FAT",
                EXFAT => "exFAT",
                NTFS => "NTFS",
                EXT => "Linux",
                _ => return Err(UNREAD),
            };
            let path = folder.join(which.to_string());
            let Ok(file) = open(&path, true) else {
                continue;
            };
            let stamp = Stamp::of(&file.metadata().map_err(|_| CHANGED)?);
            let root = Arc::new(file);
            let note = if formats.len() == 1 {
                format.into()
            } else {
                format!("Drive {}  ·  {format}", which + 1)
            };
            let choices = [
                ("All Files", None),
                ("Videos", Some(Kind::Video)),
                ("Photos", Some(Kind::Photo)),
                ("Music", Some(Kind::Song)),
            ];
            for (name, filter) in choices {
                let id = format!("u-{:016x}", self.ids.hash_one((which, name)));
                let entry = Arc::new(Entry {
                    id: id.clone(),
                    name: name.into(),
                    kind: Kind::Folder,
                    parent: Parent::Root(root.clone()),
                    stamp,
                    filter,
                    depth: 0,
                });
                let mut item = entry.item();
                item.note = Some(note.clone());
                home.folders.push(item);
                entries.insert(id, entry);
            }
        }
        if entries.is_empty() {
            return Err(DENIED);
        }
        self.roots = Arc::new(entries);
        Ok(home)
    }

    pub fn list(&mut self, id: &str) -> Result<Vec<Item>> {
        let parent = self
            .roots
            .get(id)
            .or_else(|| self.shelf.get(id))
            .ok_or(CHOOSE)?;
        if parent.kind != Kind::Folder {
            return Err(CHOOSE);
        }
        if parent.depth > DEPTH {
            return Err("This folder is too deep. Move it closer to the top of the drive.");
        }
        let folder = parent.file()?;
        let mut entries = Entries::new();
        // Retain only this directory and its ancestors for Back, even
        // after browsing many unrelated folders on a large disk.
        let mut ancestor = parent;
        while let Parent::Folder(previous) = &ancestor.parent {
            entries.insert(ancestor.id.clone(), ancestor.clone());
            ancestor = previous;
        }
        let mut items = Vec::new();
        let files = fs::read_dir(directory(&folder)).map_err(|_| CHANGED)?;
        for (at, child) in files.enumerate() {
            if at >= MOST_ITEMS * 4 {
                return Err(TOO_MANY);
            }
            let child = child.map_err(|_| CHANGED)?;
            let name = child.file_name();
            if !visible(&name) {
                continue;
            }
            let ty = child.file_type().map_err(|_| CHANGED)?;
            let kind = if ty.is_dir() {
                Kind::Folder
            } else if ty.is_file()
                && let Some(kind) = kind(&name)
                && parent.filter.is_none_or(|want| want == kind)
            {
                kind
            } else {
                continue;
            };
            if items.len() == MOST_ITEMS {
                return Err(TOO_MANY);
            }
            let info = child.metadata().map_err(|_| CHANGED)?;
            let stamp = Stamp::of(&info);
            if stamp.volume != parent.stamp.volume {
                continue;
            }
            let id = format!("u-{:016x}", self.ids.hash_one((&parent.id, &name, stamp)));
            let entry = Arc::new(Entry {
                id: id.clone(),
                name,
                kind,
                stamp,
                parent: Parent::Folder(parent.clone()),
                filter: parent.filter,
                depth: parent.depth + 1,
            });
            items.push(entry.item());
            if entries.insert(id, entry).is_some() {
                return Err(CHANGED);
            }
        }
        items.sort_by_cached_key(|item| (item.kind != Kind::Folder, item.name.to_lowercase()));
        self.shelf = Arc::new(entries);
        Ok(items)
    }

    pub fn open(&self, id: &str, kind: Kind) -> Result<(Arc<Entry>, File)> {
        let entry = self
            .shelf
            .get(id)
            .filter(|item| item.kind == kind)
            .ok_or(CHOOSE)?;
        Ok((entry.clone(), entry.file()?))
    }
}
