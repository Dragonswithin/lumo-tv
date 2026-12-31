// SPDX-License-Identifier: GPL-2.0-or-later
//! Writes the page of a streaming app in Lumo's own engine into a file, for somebody who cannot see
//! the TV and asks for it with `lumo_line::look`.
//!
//! The reader of the visit leaves each picture here that it hands on to the TV, and the thread that
//! passes on the keys looks a few times per second whether somebody asks. A film comes to Base
//! through the `door` and is never in these pictures. What the page leaves open for it is black.
use lumo_base::note;
use lumo_line::look::{Look, PICTURE};
use lumo_line::web::{Frame, HEIGHT, WIDTH};
use std::fs::File;
use std::io::{Result, Seek, Write};
use std::sync::{Arc, Mutex, PoisonError};

/// The last picture of the page. It shares its rows with the one that the TV shows.
#[derive(Clone, Default)]
pub(super) struct Last(Arc<Mutex<Option<Frame>>>);

impl Last {
    pub(super) fn is(&self, frame: &Frame) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(frame.clone());
    }

    fn get(&self) -> Option<Frame> {
        let last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        last.clone()
    }
}

pub(super) struct Page {
    look: Look,
    file: File,
    pub(super) last: Last,
}

impl Page {
    /// Nothing if nobody wants to look at the apps in this folder.
    pub(super) fn find(folder: &str) -> Option<Self> {
        let look = Look::find(folder)?;
        let file = look
            .file(PICTURE)
            .inspect_err(|error| note!("no view of the page: {error}"))
            .ok()?;
        let last = Last::default();
        Some(Self { look, file, last })
    }

    /// Write the picture over the one before if somebody has asked since the last time.
    pub(super) fn follow(&mut self) {
        if self.look.is_asked()
            && let Some(frame) = self.last.get()
            && let Err(error) = write(&frame, &mut self.file)
        {
            note!("no picture of the page: {error}");
        }
    }
}

/// A PPM picture. The file is empty until it is complete enough to be read from its start.
fn write(frame: &Frame, file: &mut File) -> Result<()> {
    let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    ppm.reserve(WIDTH * HEIGHT * 3);
    for y in 0..HEIGHT {
        for pixel in frame.row(0, y, WIDTH) {
            let [_, red, green, blue] = pixel.to_be_bytes();
            ppm.extend([red, green, blue]);
        }
    }
    file.set_len(0)?;
    file.rewind()?;
    file.write_all(&ppm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::web::MAGIC;
    use std::fs;
    use std::time::{Duration, SystemTime};

    #[test]
    fn the_page_is_written_once_for_each_time_that_somebody_asks() {
        let folder = std::env::temp_dir().join(format!("lumo-page-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let place = folder.to_str().unwrap();
        assert!(Page::find(place).is_none());
        let look = File::create(folder.join("look")).unwrap();
        let mut page = Page::find(place).unwrap();
        let written = || fs::read(folder.join(PICTURE)).unwrap();
        let mut second = 0;
        let mut ask = || {
            second += 1;
            let time = SystemTime::now() + Duration::from_secs(second);
            look.set_modified(time).unwrap();
        };

        // Before the first picture there is nothing to write.
        ask();
        page.follow();
        assert!(written().is_empty());

        // The first pixel is opaque, and all others are a hole for a film.
        let mut frame = vec![0; 4 + WIDTH * HEIGHT * 4];
        frame[..4].copy_from_slice(MAGIC);
        frame[4..8].copy_from_slice(&[1, 2, 3, 255]);
        page.last.is(&Frame::read(frame.as_slice()).unwrap());
        page.follow();
        assert!(written().is_empty(), "nobody has asked again");
        ask();
        page.follow();
        let head = b"P6\n1920 1080\n255\n";
        let file = written();
        assert_eq!(file.len(), head.len() + WIDTH * HEIGHT * 3);
        assert_eq!(
            &file[..head.len() + 6],
            b"P6\n1920 1080\n255\n\x03\x02\x01\0\0\0"
        );
        ask();
        page.follow();
        assert!(written() == file);
        fs::remove_dir_all(folder).unwrap();
    }
}
