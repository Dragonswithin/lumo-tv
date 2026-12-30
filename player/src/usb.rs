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
use std::sync::Arc;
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

#[derive(Default)]
pub(crate) struct Drive {
    control: Option<UnixStream>,
    files: Catalog,
}

impl Drive {
    pub fn home(&mut self) -> Result<Home> {
        self.release();
        let mut pipe =
            UnixStream::connect(DOOR).map_err(|_| "The drive reader is unavailable. Try again.")?;
        if user_of(&pipe).ok() != Some(0) {
            return Err(UNREAD);
        }
        pipe.set_read_timeout(Some(Duration::from_secs(7)))
            .map_err(|_| UNREAD)?;
        pipe.set_write_timeout(Some(Duration::from_secs(1)))
            .map_err(|_| UNREAD)?;
        let mut count = [0];
        pipe.read_exact(&mut count).map_err(|_| UNREAD)?;
        if count == [0] {
            return Ok(Home::default());
        }
        if count[0] as usize > lumo_line::player::usb::MOST {
            return Err(UNREAD);
        }
        let mut formats = vec![0; count[0] as usize];
        pipe.read_exact(&mut formats).map_err(|_| UNREAD)?;
        let home = self.files.roots(Path::new(FOLDER), &formats)?;
        self.control = Some(pipe);
        Ok(home)
    }

    pub fn release(&mut self) {
        self.files = Catalog::default();
        self.control = None;
    }

    pub fn attached(&mut self) -> bool {
        let mut still_here = [0];
        self.control.as_mut().is_some_and(|s| {
            s.write_all(&[0])
                .and_then(|_| s.read_exact(&mut still_here))
                .is_ok()
                && still_here == [1]
        })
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
        let (format, only_picture) = reader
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
        video::title(entry.item(), format, only_picture, UNFIT)
    }

    pub fn open(&mut self, wish: &Wish) -> Result<Data> {
        let (entry, file) = self.checked(&wish.id, Kind::Video)?;
        let (reader, file) = video::identify(file).map_err(|_| UNFIT)?;
        reader
            .play(file, entry.length(), wish.video_only)
            .map_err(|_| UNFIT)?
            .ok_or(ROTATED)
    }

    pub fn song(&mut self, id: &str, _from: Duration) -> Result<Song> {
        let (_, file) = self.checked(id, Kind::Song)?;
        // Each ADTS frame says how long it lasts. The ordinary reader
        // counts them from zero, including when asked for a later place.
        Ok(Song {
            stream: Box::new(file),
            from: Duration::ZERO,
        })
    }

    pub fn pictures(&self) -> Option<Arc<dyn Pictures>> {
        self.control
            .as_ref()
            .map(|_| Arc::new(self.files.clone()) as _)
    }
}

fn photo_png(bytes: &[u8], room: [u16; 2]) -> Option<png::Image> {
    // PNG needs the previous rows to reverse its filters. Bound both
    // the packed copy and all decoded rows before allocating them.
    if bytes.len() > 5 << 20 {
        return None;
    }
    let [width, height] = [16, 20].map(|at| {
        bytes
            .get(at..at + 4)?
            .try_into()
            .ok()
            .map(u32::from_be_bytes)
    });
    let [width, height] = [width? as usize, height? as usize];
    if width.checked_mul(height)? > 1920 * 1080 {
        return None;
    }
    let full = png::read(bytes, [4096, 4096])?;
    let [w, h] = jpeg::fit([width, height], room);
    if w == width && h == height {
        return Some(full);
    }
    let mut colors = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let pixel = (y * height / h * width + x * width / w) * 3;
            colors.extend_from_slice(&full.colors[pixel..pixel + 3]);
        }
    }
    Some(png::Image {
        size: [w as u16, h as u16],
        colors,
    })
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
        let mut bytes = Vec::with_capacity(entry.length() as usize);
        file.take(PICTURE + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 != entry.length() {
            return None;
        }
        let png::Image { size, colors } = if bytes.starts_with(b"\x89PNG") {
            photo_png(&bytes, room)?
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
