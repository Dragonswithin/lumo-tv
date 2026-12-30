// SPDX-License-Identifier: GPL-2.0-or-later
//! Removable media. No account, whole-drive index, saved path or server
//! fallback. A scan opens only the top directories that Base just mounted.
//! Each directory supplies one bounded shelf plus its trail back to the top.
mod files;
#[cfg(test)]
mod tests;
use crate::library::{Data, Home, Item, Kind, Pictures, Result, Song, Title, Wish};
use crate::{jpeg, mp4::Step, png, video};
use files::{Catalog, Entry};
use lumo_line::player::{
    art::{Art, MOST, WHOLE},
    usb::*,
};
use lumo_line::server::user_of;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

pub(crate) const CHOOSE: &str = "Choose a folder on the USB drive.";
pub(crate) const CHANGED: &str =
    "Reconnect the drive or insert another one, then choose Check Again.";
pub(crate) const UNFIT: &str = "This TV cannot play this USB video. Try a different copy.";
const UNREAD: &str =
    "Use a readable FAT, exFAT, NTFS or Linux drive. Eject it safely from the computer first.";
const ROTATED: &str = "This video needs a copy saved upright.";
// Leave room under Player's 64 MiB address limit for the decoder,
// three channels of output, the current folder and a movie index.
const PICTURE: u64 = 10 << 20;

pub(crate) fn owns(id: &str) -> bool {
    id.starts_with("u-")
}

// Base grants one read-only mount. Share its lifetime and its pinned
// roots, while every browser keeps its own folder and captions.
struct Mount {
    pipe: Mutex<UnixStream>,
    roots: Catalog,
}

fn formats(pipe: &mut UnixStream) -> Result<Vec<u8>> {
    let mut count = [0];
    pipe.read_exact(&mut count).map_err(|_| UNREAD)?;
    if count[0] as usize > lumo_line::player::usb::MOST {
        return Err(UNREAD);
    }
    let mut formats = vec![0; count[0] as usize];
    pipe.read_exact(&mut formats).map_err(|_| UNREAD)?;
    Ok(formats)
}

impl Mount {
    fn refresh(&self) -> Result<Vec<u8>> {
        let mut pipe = self.pipe.lock().map_err(|_| CHANGED)?;
        pipe.write_all(&[REFRESH]).map_err(|_| CHANGED)?;
        formats(&mut pipe)
    }

    fn attached(&self) -> bool {
        let mut still_here = [0];
        self.pipe.lock().is_ok_and(|mut s| {
            s.write_all(&[0])
                .and_then(|_| s.read_exact(&mut still_here))
                .is_ok()
                && still_here == [1]
        })
    }
}

#[derive(Clone, Default)]
pub(crate) struct Drive {
    shared: Arc<Mutex<Weak<Mount>>>,
    control: Option<Arc<Mount>>,
    home: Arc<Home>,
    files: Catalog,
}

impl Drive {
    /// Adopt only a reader of this same TV visit and mounted device.
    pub fn select(&mut self, mut cursor: Self) -> Result<Home> {
        if !Arc::ptr_eq(&self.shared, &cursor.shared) || !cursor.attached() {
            return Err(CHANGED);
        }
        let home = (*cursor.home).clone();
        *self = cursor;
        Ok(home)
    }

    pub fn reader(&self) -> Self {
        Self {
            shared: self.shared.clone(),
            ..Self::default()
        }
    }

    pub fn home(&mut self) -> Result<Home> {
        self.home_at(Path::new(FOLDER), || {
            let pipe = UnixStream::connect(DOOR)
                .map_err(|_| "The drive reader is unavailable. Try again.")?;
            if user_of(&pipe).ok() != Some(0) {
                return Err(UNREAD);
            }
            pipe.set_read_timeout(Some(Duration::from_secs(7)))
                .map_err(|_| UNREAD)?;
            pipe.set_write_timeout(Some(Duration::from_secs(1)))
                .map_err(|_| UNREAD)?;

            Ok(pipe)
        })
    }

    fn home_at(
        &mut self,
        path: &Path,
        connect: impl FnOnce() -> Result<UnixStream>,
    ) -> Result<Home> {
        // Keep the lease alive across a fresh Home read. Older cursors
        // keep their own folders and the IDs of all existing slots.
        let mut shared = self.shared.lock().map_err(|_| CHANGED)?;
        let old = shared.upgrade();
        self.files = Catalog::default();
        self.home = Arc::default();
        self.control = None;
        let (mount, formats) = if let Some(mount) = old
            && let Ok(formats) = mount.refresh()
        {
            self.files = mount.roots.clone();
            (mount, formats)
        } else {
            let mut pipe = connect()?;
            let formats = formats(&mut pipe)?;
            let mount = Arc::new(Mount {
                pipe: Mutex::new(pipe),
                roots: self.files.clone(),
            });
            *shared = Arc::downgrade(&mount);
            (mount, formats)
        };
        if formats.is_empty() {
            return Ok(Home::default());
        }
        let home = self.files.roots(path, &formats)?;
        self.home = Arc::new(home.clone());
        self.control = Some(mount);
        Ok(home)
    }

    pub fn release(&mut self) {
        self.home = Arc::default();
        self.files = Catalog::default();
        self.control = None;
    }

    pub fn attached(&mut self) -> bool {
        self.control.as_ref().is_some_and(|m| m.attached())
    }

    pub fn list(&mut self, id: &str) -> Result<Vec<Item>> {
        self.files.list(id)
    }

    fn checked(&mut self, id: &str, kind: Kind) -> Result<(Arc<Entry>, File)> {
        if !self.attached() {
            return Err(CHANGED);
        }
        self.files.open(id, kind)
    }

    pub fn title(&mut self, id: &str) -> Result<Title> {
        let (entry, file) = self.checked(id, Kind::Video)?;
        let (reader, file) = video::identify(file).map_err(|_| UNFIT)?;
        let mut step = Step::Container;
        let (format, only_picture, duration) = reader
            .preview(file, entry.length(), &mut step)
            .map_err(|_| match step {
                Step::AvcHeight => {
                    "This H.264 video is too tall. Use a copy no taller than 1088 pixels."
                }
                Step::AvcWidth => {
                    "This H.264 video is too wide. Use a copy no wider than 1920 pixels."
                }
                Step::Rate => "This TV needs a copy with a lower frame rate.",
                _ => UNFIT,
            })?
            .ok_or(ROTATED)?;
        let mut title = video::title(entry.item(), format, only_picture, UNFIT)?;
        title.item.length = duration;
        title.tracks = self.files.captions.tracks(&entry);
        Ok(title)
    }

    pub fn subtitles(&mut self, id: &str, number: u32) -> Result<String> {
        let (entry, _video) = self.checked(id, Kind::Video)?;
        self.files.captions.read(&entry, number)
    }

    pub fn open(&mut self, wish: &Wish) -> Result<Data> {
        let (entry, file) = self.checked(&wish.id, Kind::Video)?;
        let (reader, file) = video::identify(file).map_err(|_| UNFIT)?;
        reader
            .play(file, entry.length(), wish.video_only)
            .map_err(|_| UNFIT)?
            .ok_or(ROTATED)
    }

    pub fn song(&mut self, id: &str, from: Duration) -> Result<Song> {
        let (entry, file) = self.checked(id, Kind::Song)?;
        entry
            .music()?
            .open(file, entry.length(), from)
            .map_err(|_| "This TV cannot play this USB track. Try another song.")
    }

    pub fn pictures(&self) -> Option<Arc<dyn Pictures>> {
        self.control
            .as_ref()
            .map(|_| Arc::new(self.files.clone()) as _)
    }
}

impl Pictures for Catalog {
    fn picture(&self, name: &str) -> Option<Art> {
        let (id, room) = match name.strip_suffix("-small") {
            Some(id) => (id, MOST),
            None => (name, WHOLE),
        };
        let (entry, file) = self.open(id, Kind::Photo).ok()?;
        if entry.length() > PICTURE {
            return None;
        }
        let _space = jpeg::PHOTO.lock().ok()?;
        let mut bytes = Vec::with_capacity(entry.length() as usize);
        file.take(PICTURE + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 != entry.length() {
            return None;
        }
        let png::Image { size, colors } = if bytes.starts_with(b"\x89PNG") {
            png::fitted(&bytes, room)?
        } else {
            jpeg::read(&bytes, room)?
        };
        Some(Art {
            name: name.into(),
            size,
            colors,
        })
    }
}
