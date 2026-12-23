// SPDX-License-Identifier: GPL-2.0-or-later
//! The TV's system properties: short values with a name, which its programs set for each
//! other.
//!
//! They are the only place where the TV's interface program says that it runs (main.rs).
//! It sends no message that comes with every kind of start.
//!
//! The TV's first program, `init`, keeps all properties in one area of memory. Other
//! programs inherit an open file with this area. A manager does not, because the web
//! server closes it before. The file has lost its name by then, but `init` still has it
//! open, so `Properties::find` opens it again there, for reading only.
//!
//! `init` is part of the TV's signed boot image, so this layout stays as it is. Numbers
//! are little-endian.
//!
//! - The area begins with the number of properties (4 bytes), a counter (4) and `MARK`.
//! - From byte 32 on, there is a word for each property. The lower three bytes say where
//!   it is in the area.
//! - A property has 32 bytes for its name, a counter (4) and 92 bytes for its value.
//!   Both texts end with a zero.
//!
//! `init` counts a new property only once it is complete.
use std::fs::{File, read_dir, read_link};
use std::io::{self, ErrorKind};
use std::os::unix::fs::FileExt;
use std::path::Path;

/// The open files of `init`.
const INIT: &str = "/proc/1/fd";
/// What the kernel calls the file that `init` has removed.
const AREA: &str = "/dev/__properties__ (deleted)";
const SIZE: usize = 32 * 1024;
/// The letters of the format and of its version.
const MARK: &[u8] = b"PROPvOCE";
const LIST: usize = 32;
const NAME: usize = 32;
const VALUE: usize = 92;

pub struct Properties(File);

impl Properties {
    /// The area of this TV.
    pub fn find() -> io::Result<Self> {
        for entry in read_dir(INIT)? {
            let path = entry?.path();
            if read_link(&path).is_ok_and(|name| name == Path::new(AREA)) {
                return Self::new(File::open(path)?);
            }
        }
        Err(ErrorKind::NotFound.into())
    }

    /// An area in an open file. Another format than the one above is an error.
    pub fn new(file: File) -> io::Result<Self> {
        let found = Self(file);
        match found.area()? {
            area if area[8..].starts_with(MARK) => Ok(found),
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }

    fn area(&self) -> io::Result<Vec<u8>> {
        let mut area = vec![0; SIZE];
        self.0.read_exact_at(&mut area, 0)?;
        Ok(area)
    }

    /// Whether a property has this value now. One that nobody has set has none.
    pub fn is(&self, name: &str, value: &str) -> bool {
        let Ok(area) = self.area() else {
            return false;
        };
        let word = |at: usize| {
            let bytes = area.get(at..at + 4)?;
            Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
        };
        let text = |at: usize, size| area.get(at..at + size)?.split(|byte| *byte == 0).next();
        let count = word(0).unwrap_or_default();
        let mut places = (0..count).map_while(|index| word(LIST + 4 * index));
        places.any(|place| {
            let place = place & 0xff_ffff;
            text(place, NAME) == Some(name.as_bytes())
                && text(place + NAME + 4, VALUE) == Some(value.as_bytes())
        })
    }
}
