// SPDX-License-Identifier: GPL-2.0-or-later
//! Which image counts while an update has two of them in the `Store`.
//!
//! `offer` puts the new image beside the old one and makes it the one that opens. The old
//! stamp stays as `before`. The first visit decides: `approve` once the new one has shown a
//! picture, and `back` if it didn't start. Each change is one rename that is on the card
//! before the next step, so a power cut at any moment leaves a desktop that opens, or none if
//! there was none. `tidy` deletes only images that no stamp names.
use super::{STAMP, Stamp, Store};
use crate::trouble::Trouble;
use lumo_line::desktop::{HEALTH, HOME_FILES};
use std::fs::{self, DirBuilder, File};
use std::io::{Error, ErrorKind, Result, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

const BEFORE: &str = "before";
const STAMP_DRAFT: &str = "installed.new";
const IMAGE_DRAFT: &str = "image.new";
const IMAGE: &str = ".squashfs";

/// It is no error if there is none.
fn delete(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

impl Store {
    /// For the installer: the folder is made if there is none.
    pub fn make(folder: &Path) -> std::result::Result<Self, Trouble> {
        for path in [folder.parent().ok_or(Trouble::WrongStamp)?, folder] {
            match DirBuilder::new().mode(0o700).create(path) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e.into()),
                _ => {}
            }
        }
        Self::open(folder)
    }

    /// Whether this image is installed, as far as its size and name say.
    pub fn has(&self, stamp: &Stamp) -> std::result::Result<Option<File>, Trouble> {
        match self.stamp(STAMP) {
            Ok(Some(now)) if now == *stamp => Ok(self.image_of(stamp).ok()),
            Err(Trouble::Other(e)) => Err(e.into()),
            _ => Ok(None),
        }
    }

    /// An empty file with room for the new image.
    pub fn draft(&self, bytes: u64) -> std::result::Result<File, Trouble> {
        let path = self.folder.join(IMAGE_DRAFT);
        delete(&path)?;
        let file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let length = i64::try_from(bytes).map_err(|_| Trouble::NoSpace)?;
        // SAFETY: a new regular file that only this process has.
        if unsafe { libc::fallocate64(file.as_raw_fd(), 0, 0, length) } != 0 {
            return Err(Error::last_os_error().into());
        }
        Ok(file)
    }

    /// The draft is whole and is what `stamp` says. From the next opening on it counts.
    pub fn offer(&self, draft: &File, stamp: &Stamp) -> std::result::Result<(), Trouble> {
        draft.sync_all()?;
        fs::rename(
            self.folder.join(IMAGE_DRAFT),
            self.folder.join(stamp.image()),
        )?;
        self.sync()?;
        // After two updates without a visit in between, the way back is still the one that
        // somebody has seen. An image that can't open is no way back.
        if self.readable(BEFORE)?.is_none()
            && let Some(now) = self.readable(STAMP)?
            && now != *stamp
            && self.image_of(&now).is_ok()
        {
            self.write(BEFORE, &now)?;
        }
        self.write(STAMP, stamp)?;
        Ok(self.tidy()?)
    }

    /// The present image has shown a picture.
    pub fn approve(&self) -> Result<()> {
        delete(&self.folder.join(BEFORE))?;
        self.sync()?;
        self.tidy()
    }

    /// The present image didn't start. Whether there was another one to go back to.
    pub fn back(&self) -> Result<bool> {
        let (before, now) = (self.readable(BEFORE)?, self.readable(STAMP)?);
        let opens = before.as_ref().is_some_and(|b| self.image_of(b).is_ok());
        if !opens || before == now {
            // The second is an update that a power cut has ended just before it counted.
            self.approve()?;
            return Ok(false);
        }
        fs::rename(self.folder.join(BEFORE), self.folder.join(STAMP))?;
        self.sync()?;
        self.tidy()?;
        Ok(true)
    }

    /// Delete the desktop. Home stays.
    pub fn remove(&self) -> Result<()> {
        // First what makes it an installed one, and the way back so that nothing brings it back.
        for name in [BEFORE, STAMP, HEALTH] {
            delete(&self.folder.join(name))?;
            self.sync()?;
        }
        self.tidy()?;
        match fs::remove_dir(self.folder.join("mnt")) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        self.sync()
    }

    /// Delete Home and what else is about the person's use of it. The next opening makes an empty one.
    pub fn delete_files(&self) -> Result<()> {
        for name in HOME_FILES {
            delete(&self.folder.join(name))?;
        }
        self.sync()
    }

    /// Delete drafts and every image that no stamp names. After an error nothing goes that
    /// could still be needed.
    pub fn tidy(&self) -> Result<()> {
        let kept = [self.readable(BEFORE)?, self.readable(STAMP)?];
        let kept: Vec<String> = kept.iter().flatten().map(Stamp::image).collect();
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let is_draft = [IMAGE_DRAFT, STAMP_DRAFT].contains(&name.as_str());
            if is_draft || name.ends_with(IMAGE) && !kept.contains(&name) {
                delete(&entry.path())?;
            }
        }
        self.sync()
    }

    /// None also for a file that is no stamp. An error is one of the storage.
    fn readable(&self, name: &str) -> Result<Option<Stamp>> {
        match self.stamp(name) {
            Ok(found) => Ok(found),
            Err(Trouble::Other(e)) => Err(e),
            Err(_) => Ok(None),
        }
    }

    fn write(&self, name: &str, stamp: &Stamp) -> Result<()> {
        let draft = self.folder.join(STAMP_DRAFT);
        delete(&draft)?;
        let mut file = File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&draft)?;
        file.write_all(stamp.text().as_bytes())?;
        file.sync_all()?;
        fs::rename(draft, self.folder.join(name))?;
        self.sync()
    }

    /// Bring the names in the folder onto the card.
    fn sync(&self) -> Result<()> {
        File::open(&self.folder)?.sync_all()
    }
}

#[cfg(test)]
mod tests {
    use super::super::INTERFACE;
    use super::super::tests::Folder;
    use super::*;
    use std::io::Read;

    /// Every text here has another sum.
    fn stamp(text: &str) -> Stamp {
        let sum = text.bytes().fold(0, u8::wrapping_add);
        Stamp {
            interface: INTERFACE,
            bytes: text.len() as u64,
            sha256: format!("{sum:02x}").repeat(32),
        }
    }

    fn install(store: &Store, text: &str) {
        let mut draft = store.draft(text.len() as u64).unwrap();
        draft.write_all(text.as_bytes()).unwrap();
        store.offer(&draft, &stamp(text)).unwrap();
    }

    /// What opens now, and how many files there are.
    fn now(store: &Store) -> (Option<String>, usize) {
        let mut text = String::new();
        let image = store.image().ok();
        let text = image.map(|mut image| {
            image.read_to_string(&mut text).unwrap();
            text
        });
        (text, fs::read_dir(&store.folder).unwrap().count())
    }

    fn is(text: &str, files: usize) -> (Option<String>, usize) {
        (Some(text.into()), files)
    }

    #[test]
    fn an_update_keeps_the_former_image_until_a_picture_came() {
        let folder = Folder::new("update");
        let store = Store::make(&folder.0).unwrap();
        install(&store, "one");
        assert_eq!(now(&store), is("one", 2));
        assert!(!store.back().unwrap(), "there is nothing to go back to");
        assert_eq!(now(&store), is("one", 2));

        install(&store, "two");
        assert_eq!(now(&store), is("two", 4));
        store.approve().unwrap();
        assert_eq!(now(&store), is("two", 2));

        install(&store, "three");
        assert!(store.back().unwrap());
        assert_eq!(now(&store), is("two", 2));

        // Nobody has opened "three" before "four" came.
        install(&store, "three");
        install(&store, "four");
        assert_eq!(now(&store), is("four", 4));
        assert!(store.back().unwrap());
        assert_eq!(now(&store), is("two", 2));
    }

    #[test]
    fn the_same_or_a_broken_image_is_no_way_back() {
        let folder = Folder::new("same");
        let store = Store::make(&folder.0).unwrap();
        install(&store, "one");
        assert!(store.has(&stamp("one")).unwrap().is_some());
        assert!(store.has(&stamp("two")).unwrap().is_none());
        install(&store, "one");
        assert_eq!(now(&store), is("one", 2));

        fs::write(folder.0.join(stamp("one").image()), "on").unwrap();
        assert!(store.has(&stamp("one")).unwrap().is_none());
        install(&store, "two");
        assert_eq!(now(&store), is("two", 2));
        fs::write(folder.0.join(STAMP), "something else").unwrap();
        install(&store, "three");
        assert_eq!(now(&store), is("three", 2));
        assert!(!store.back().unwrap());
    }

    #[test]
    fn a_power_cut_leaves_one_that_opens() {
        let folder = Folder::new("cuts");
        let store = Store::make(&folder.0).unwrap();
        install(&store, "one");
        // In the middle of the copy.
        store.draft(5).unwrap();
        assert_eq!(now(&store), is("one", 3));
        store.tidy().unwrap();
        assert_eq!(now(&store), is("one", 2));
        // The image has its name, and no stamp has it yet.
        fs::write(folder.0.join(stamp("two").image()), "two").unwrap();
        fs::write(folder.0.join(STAMP_DRAFT), "interf").unwrap();
        store.tidy().unwrap();
        assert_eq!(now(&store), is("one", 2));
        // The way back is written, and the new stamp isn't.
        store.write(BEFORE, &stamp("one")).unwrap();
        assert!(!store.back().unwrap());
        assert_eq!(now(&store), is("one", 2));
    }

    #[test]
    fn removing_it_keeps_the_files_until_somebody_deletes_them() {
        let folder = Folder::new("remove");
        let store = Store::make(&folder.0).unwrap();
        install(&store, "one");
        install(&store, "two");
        store.mount_point().unwrap();
        for name in HOME_FILES {
            fs::write(folder.0.join(name), "letters").unwrap();
        }
        store.remove().unwrap();
        assert!(matches!(store.image(), Err(Trouble::NotInstalled)));
        // All but the numbers about this desktop, see `health`.
        assert_eq!(now(&store), (None, HOME_FILES.len() - 1));
        assert!(!store.folder.join(HEALTH).exists());
        for _ in 0..2 {
            store.delete_files().unwrap();
            store.remove().unwrap();
            assert_eq!(now(&store), (None, 0));
        }
    }

    #[test]
    fn the_folder_is_made_for_root_alone() {
        let parent = Folder::new("make");
        let path = parent.0.join("extras/desktop");
        drop(Store::make(&path).unwrap());
        for path in [&path, path.parent().unwrap()] {
            let mode =
                std::os::unix::fs::PermissionsExt::mode(&path.metadata().unwrap().permissions());
            assert_eq!(mode & 0o7777, 0o700);
        }
        fs::write(parent.0.join("file"), "").unwrap();
        assert!(Store::make(&parent.0.join("file")).is_err());
        assert!(Store::make(&parent.0.join("file/desktop")).is_err());
    }
}
