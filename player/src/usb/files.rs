// SPDX-License-Identifier: GPL-2.0-or-later
//! A row never contains a path. Pin the open volume, then walk one
//! previously listed component at a time. This also confines ext volumes
//! that contain symbolic links, devices, FIFOs or other special files.
mod captions;
use super::{CHANGED, CHOOSE, UNREAD};
use crate::audio::Music;
use crate::library::{Home, Item, Kind, MOST_ITEMS, Result};
use crate::words;
use lumo_line::player::usb::{EXFAT, EXT, FAT, NTFS};
use std::collections::HashMap;
use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs::{File, Metadata};
use std::hash::{BuildHasher, RandomState};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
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

fn problem(e: std::io::Error) -> &'static str {
    if e.kind() == std::io::ErrorKind::PermissionDenied {
        DENIED
    } else {
        CHANGED
    }
}

fn open(path: &Path) -> Result<File> {
    File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(problem)
}

/// Only one name returned by the directory stream, or "." to get
/// a fresh offset on the same open root. Never a path from a row.
fn inside(folder: RawFd, name: &CStr, flags: libc::c_int) -> Result<File> {
    let flags = flags | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK;
    // SAFETY: the directory stays open, the name is terminated, there
    // is no creation flag and a successful call gives us a new file.
    let fd = unsafe { libc::openat(folder, name.as_ptr(), flags) };
    if fd < 0 {
        return Err(problem(std::io::Error::last_os_error()));
    }
    // SAFETY: openat just gave this caller the descriptor.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// Do not resolve directory handles through /proc. On the TV a
/// program running under its own user can have restricted proc access.
struct Listing(*mut libc::DIR);

impl Listing {
    fn new(folder: File) -> Result<Self> {
        // SAFETY: the descriptor is open and belongs to us. On success
        // closedir takes responsibility for closing it.
        let dir = unsafe { libc::fdopendir(folder.as_raw_fd()) };
        if dir.is_null() {
            return Err(problem(std::io::Error::last_os_error()));
        }
        let _ = folder.into_raw_fd();
        Ok(Self(dir))
    }

    fn next(&mut self) -> Result<Option<OsString>> {
        // SAFETY: this is a private stream. Copy the name before the next
        // call can reuse its storage. A null pointer with no error is EOF.
        unsafe {
            *libc::__errno_location() = 0;
            let next = libc::readdir(self.0);
            if next.is_null() {
                return if *libc::__errno_location() == 0 {
                    Ok(None)
                } else {
                    Err(CHANGED)
                };
            }
            let name = CStr::from_ptr((*next).d_name.as_ptr());
            Ok(Some(OsStr::from_bytes(name.to_bytes()).to_owned()))
        }
    }

    fn info(&self, name: &OsStr) -> Result<Metadata> {
        let name = CString::new(name.as_bytes()).map_err(|_| CHANGED)?;
        // SAFETY: self owns the open stream throughout this call.
        let fd = unsafe { libc::dirfd(self.0) };
        // O_PATH does not open a FIFO or device. With O_NOFOLLOW we
        // see a symlink itself and leave it out of the catalog.
        inside(fd, &name, libc::O_PATH)?.metadata().map_err(problem)
    }
}

impl Drop for Listing {
    fn drop(&mut self) {
        // SAFETY: one closedir for the successful fdopendir above.
        unsafe { libc::closedir(self.0) };
    }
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
        "mp4" | "m4v" | "mov" | "mkv" | "webm" => Some(Kind::Video),
        ext if Music::kind(ext).is_some() => Some(Kind::Song),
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

/// Keep Track 2 before Track 10, including in the play queue. A run
/// of digits sorts by the number of significant digits, then by the
/// digits themselves. Even a whole file name of digits needs no parse.
fn order(name: &str) -> Vec<u8> {
    let folded = name.to_lowercase();
    let mut key = Vec::with_capacity(folded.len() + 3);
    let same = |a: &u8, b: &u8| a.is_ascii_digit() == b.is_ascii_digit();
    for part in folded.as_bytes().chunk_by(same) {
        if part[0].is_ascii_digit() {
            let zeros = part.iter().take_while(|&&b| b == b'0').count();
            let digits = &part[zeros..];
            // Labels have at most 128 characters. Retain the ordinary
            // order of digits relative to spaces, letters and punctuation.
            key.extend([b'0', digits.len() as u8]);
            key.extend(digits);
            key.push(zeros as u8);
        } else {
            key.extend(part);
        }
    }
    key
}

impl Entry {
    pub fn music(&self) -> Result<Music> {
        Path::new(&self.name)
            .extension()
            .and_then(OsStr::to_str)
            .and_then(|s| Music::kind(&s.to_ascii_lowercase()))
            .ok_or(CHANGED)
    }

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
            Parent::Root(root) => inside(root.as_raw_fd(), c".", libc::O_DIRECTORY)?,
            Parent::Folder(parent) => {
                let folder = parent.file()?;
                let name = CString::new(self.name.as_bytes()).map_err(|_| CHANGED)?;
                let flags = if self.kind == Kind::Folder {
                    libc::O_DIRECTORY
                } else {
                    libc::O_RDONLY
                };
                inside(folder.as_raw_fd(), &name, flags)?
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
    pub(super) captions: Arc<captions::Captions>,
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
            let Ok(file) = open(&path) else {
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
        let mut files = Listing::new(folder)?;
        let mut captions = captions::Pending::default();
        let mut seen = 0;
        while let Some(name) = files.next()? {
            if !visible(&name) {
                continue;
            }
            seen += 1;
            if seen > MOST_ITEMS * 4 {
                return Err(TOO_MANY);
            }
            let info = files.info(&name)?;
            let stamp = Stamp::of(&info);
            if stamp.volume != parent.stamp.volume {
                continue;
            }
            let kind = if info.is_dir() {
                Kind::Folder
            } else if info.is_file()
                && let Some(kind) = kind(&name)
                && parent.filter.is_none_or(|want| want == kind)
            {
                kind
            } else {
                if info.is_file() && matches!(parent.filter, None | Some(Kind::Video)) {
                    captions.consider(name, stamp);
                }
                continue;
            };
            if items.len() == MOST_ITEMS {
                return Err(TOO_MANY);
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
        items.sort_by_cached_key(|item| (item.kind != Kind::Folder, order(&item.name)));
        self.captions = Arc::new(captions.finish(&entries));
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
