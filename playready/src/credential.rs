// SPDX-License-Identifier: GPL-2.0-or-later
//! The function through which the PlayReady library reads and writes this TV's certificates.
//!
//! The library asks for one by its number, `NAMES`, in the form that the Netflix program's own
//! function has: a buffer, its length in and out, and whether to read. The answer is 0, or -1 if
//! there is no such thing. A file is taken as it is, its `.enc` form first: the sealed part of the
//! chip opens it, and nothing here can. What the library writes goes to a folder of this process,
//! which is read before the TV's own. The log gets the name of a file and whether it was there, never
//! what is in it.
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The files by their numbers, which start at 1.
pub const NAMES: [&str; 12] = [
    "devcert.dat",
    "devcerttemplate.dat",
    "bdevcert.dat",
    "bgroupcert.dat",
    "ndrcert.dat",
    "ndrcerttemplate.dat",
    "priv.dat",
    "zprivsig.dat",
    "zprivencr.dat",
    "zgpriv.dat",
    "ndrpriv.dat",
    "ndrgpriv.dat",
];
/// A certificate chain has a few thousand bytes.
const LARGEST: usize = 64 << 10;

/// Where the library's writes go, and where this TV's own files are, only to read.
pub struct Folders {
    pub own: PathBuf,
    pub tv: PathBuf,
}

static FOLDERS: OnceLock<Folders> = OnceLock::new();

/// Set once, before the library gets the function.
pub fn set(folders: Folders) {
    let _ = FOLDERS.set(folders);
}

impl Folders {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let encrypted = format!("{name}.enc");
        [&self.own, &self.tv]
            .into_iter()
            .flat_map(|folder| [folder.join(&encrypted), folder.join(name)])
            .find_map(|path| {
                let mut all = Vec::new();
                let file = File::open(path).ok()?;
                file.take(LARGEST as u64 + 1).read_to_end(&mut all).ok()?;
                (all.len() <= LARGEST).then_some(all)
            })
    }

    fn write(&self, name: &str, bytes: &[u8]) -> Option<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true).mode(0o600);
        // The name that the Netflix program's function writes.
        let path = self.own.join(format!("{name}.enc"));
        options.open(path).ok()?.write_all(bytes).ok()
    }

    /// # Safety
    /// `length` is a place for a number, and `buffer` has as many bytes as it says or is null.
    unsafe fn answer(
        &self,
        number: u32,
        buffer: *mut u8,
        length: *mut u32,
        reading: u32,
    ) -> Option<()> {
        let name = NAMES.get((number as usize).checked_sub(1)?)?;
        if length.is_null() {
            return None;
        }
        // SAFETY: as above.
        let room = unsafe { length.read() } as usize;
        if reading == 0 {
            if buffer.is_null() || room > LARGEST {
                return None;
            }
            // SAFETY: as above.
            let bytes = unsafe { std::slice::from_raw_parts(buffer, room) };
            let written = self.write(name, bytes);
            crate::sealed::say(format_args!("{name} written: {}", written.is_some()));
            return written;
        }
        let found = self.read(name);
        crate::sealed::say(format_args!("{name} read: {}", found.is_some()));
        let bytes = found?;
        // Without a buffer this is the question for the length.
        if !buffer.is_null() {
            if bytes.len() > room {
                return None;
            }
            // SAFETY: there is room for `room` bytes.
            unsafe { buffer.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
        }
        // SAFETY: as above.
        unsafe { length.write(bytes.len() as u32) };
        Some(())
    }
}

/// What the library gets.
///
/// # Safety
/// The library's own contract, see `Folders::answer`.
pub unsafe extern "C" fn get_or_set(
    number: u32,
    buffer: *mut u8,
    length: *mut u32,
    reading: u32,
) -> i32 {
    let done = FOLDERS.get().and_then(|folders| {
        // SAFETY: the library's words are what this function takes.
        unsafe { folders.answer(number, buffer, length, reading) }
    });
    if done.is_some() { 0 } else { -1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders(name: &str) -> Folders {
        let root = std::env::temp_dir().join(format!("lumo-cred-{name}-{}", std::process::id()));
        let (own, tv) = (root.join("own"), root.join("tv"));
        fs::create_dir_all(&own).unwrap();
        fs::create_dir_all(&tv).unwrap();
        Folders { own, tv }
    }

    fn ask(folders: &Folders, number: u32, room: Option<usize>) -> (bool, Vec<u8>, u32) {
        let mut buffer = vec![0; room.unwrap_or(0)];
        let mut length = buffer.len() as u32;
        let place = room.map_or(std::ptr::null_mut(), |_| buffer.as_mut_ptr());
        // SAFETY: the length is that of the buffer.
        let done = unsafe { folders.answer(number, place, &mut length, 1) };
        (done.is_some(), buffer, length)
    }

    #[test]
    fn the_encrypted_file_is_read_as_it_is() {
        let folders = folders("read");
        fs::write(folders.tv.join("priv.dat"), b"plain").unwrap();
        fs::write(folders.tv.join("priv.dat.enc"), b"wrapped").unwrap();
        // Number 7 is priv.dat. Without a buffer the library learns the length.
        assert_eq!(ask(&folders, 7, None), (true, vec![], 7));
        assert_eq!(ask(&folders, 7, Some(7)), (true, b"wrapped".to_vec(), 7));
        assert!(!ask(&folders, 7, Some(6)).0);
        for number in [0, 1, 13] {
            assert!(!ask(&folders, number, Some(64)).0, "{number}");
        }
    }

    #[test]
    fn what_the_library_writes_stays_in_its_own_folder() {
        let folders = folders("write");
        fs::write(folders.tv.join("devcert.dat.enc"), b"old").unwrap();
        let mut bytes = *b"new";
        let mut length = 3;
        // SAFETY: the length is that of the buffer.
        let done = unsafe { folders.answer(1, bytes.as_mut_ptr(), &mut length, 0) };
        assert_eq!(done, Some(()));
        assert_eq!(ask(&folders, 1, Some(8)).2, 3);
        assert_eq!(
            fs::read(folders.tv.join("devcert.dat.enc")).unwrap(),
            b"old"
        );
        assert_eq!(
            fs::read(folders.own.join("devcert.dat.enc")).unwrap(),
            b"new"
        );
    }
}
