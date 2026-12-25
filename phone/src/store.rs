// SPDX-License-Identifier: GPL-2.0-or-later
//! The folder with what the program remembers: its certificate and the paired phones.
//!
//! Only this program's user can read it. A new file replaces the old one as a whole, so
//! losing power leaves one of the two.
use std::env::set_current_dir;
use std::fs::{DirBuilder, File, OpenOptions, read_dir, rename};
use std::io::{ErrorKind, Result, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, lchown};
use std::path::{Path, PathBuf};

const FOLDER_MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;

pub struct Folder(PathBuf);

impl Folder {
    /// Take this folder, and make it if it is missing.
    pub fn open(path: &Path) -> Result<Self> {
        let mut folder = DirBuilder::new();
        folder.recursive(true).mode(FOLDER_MODE).create(path)?;
        Ok(Self(path.into()))
    }

    /// Give the folder and its files to this user, if it is somebody else's. Only root may
    /// do that.
    pub fn give_to(&self, user: u32) -> Result<()> {
        if self.0.metadata()?.uid() == user {
            return Ok(());
        }
        for file in read_dir(&self.0)? {
            lchown(file?.path(), Some(user), None)?;
        }
        // From now on the user could put a link to a file of somebody else in here. That
        // is why this comes last, and why it all happens only once.
        lchown(&self.0, Some(user), None)
    }

    /// Make this the working folder of the program. Then it can use the folder even if the
    /// ones around it are closed for its user.
    pub fn enter(self) -> Result<Self> {
        set_current_dir(&self.0)?;
        Ok(Self(".".into()))
    }

    /// The text of a file, or `None` if there is none.
    pub fn read(&self, name: &str) -> Result<Option<String>> {
        match std::fs::read(self.0.join(name)) {
            // Letters that are damaged make no difference to other damage.
            Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn write(&self, name: &str, text: &str) -> Result<()> {
        let new = self.0.join(name).with_extension("new");
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        let mut file = options.mode(FILE_MODE).open(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        rename(&new, self.0.join(name))?;
        File::open(&self.0)?.sync_all()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A folder that goes away with its test.
    pub struct Scratch(PathBuf);

    impl Scratch {
        pub fn new(name: &str) -> Self {
            let name = format!("lumo-phone-{name}-{}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }

        pub fn path(&self) -> &Path {
            &self.0
        }

        pub fn folder(&self) -> Folder {
            Folder::open(&self.0).unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_file_is_replaced_as_a_whole() {
        let scratch = Scratch::new("store");
        let folder = scratch.folder();
        assert_eq!(folder.read("a.json").unwrap(), None);
        for text in ["one", "", "two"] {
            folder.write("a.json", text).unwrap();
            assert_eq!(folder.read("a.json").unwrap().as_deref(), Some(text));
        }
        let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(scratch.path()), FOLDER_MODE);
        assert_eq!(mode(&scratch.path().join("a.json")), FILE_MODE);
        let count = std::fs::read_dir(scratch.path()).unwrap().count();
        assert_eq!(count, 1);
    }
}
