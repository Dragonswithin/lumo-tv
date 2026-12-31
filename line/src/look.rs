// SPDX-License-Identifier: GPL-2.0-or-later
//! The view of a streaming app's page for somebody who cannot see the TV.
//!
//! Only if a file `look` is in the folder of the streaming apps, which only root can put there. Each
//! file below begins again when an app opens:
//!
//! - `PICTURE` gets the page on the screen each time `look` is renewed, a PPM picture of 1920 x 1080
//!   without the film. For the TV's own browser `cast/src/screen/picture.rs` writes it, and for Lumo's
//!   engine `base/src/web/page.rs`.
//! - `MESSAGES` gets what the browser and its pages say, cleaned by `lumo-streaming messages`, see
//!   `streaming/src/look.rs`. For Lumo's engine `web/src/service.rs` starts that.
//!   An app that got the number of this TV has one line there and no more, see `streaming::device`.
//! - The kernel's log gets a line every ten seconds while a film plays, see `base/src/media/watch.rs`.
//!
//! The files are for root alone, because the TV's own browser can see the folder. Without `look`
//! nothing of this happens.
use crate::streaming::FOLDER;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::Result;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::SystemTime;

const ASKED: &str = "look";
pub const PICTURE: &str = "picture";
/// Also the first word for `streaming::PROGRAM` that makes it their writer.
pub const MESSAGES: &str = "messages";
/// That writer is this user, who owns nothing.
pub const WRITER: u32 = 26207;

/// Whether somebody wants to know now how an app goes.
pub fn is_wanted() -> bool {
    Path::new(FOLDER).join(ASKED).is_file()
}

pub struct Look {
    /// Held from the start, because a browser's cage can hide it later.
    folder: File,
    renewed: Option<SystemTime>,
}

impl Look {
    /// Nothing without the file `look` in this folder, which is `FOLDER` but in tests.
    pub fn find(folder: &str) -> Option<Self> {
        let folder = File::open(folder).ok()?;
        let renewed = Some(renewed(&folder)?);
        Some(Self { folder, renewed })
    }

    /// An empty file of this name beside `look`.
    pub fn file(&self, name: &str) -> Result<File> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true).mode(0o600);
        let file = options.open(at(&self.folder, name))?;
        file.set_permissions(Permissions::from_mode(0o600))?;
        Ok(file)
    }

    /// Whether `look` has been renewed since the last time.
    pub fn is_asked(&mut self) -> bool {
        let now = renewed(&self.folder);
        let is_new = now.is_some() && now != self.renewed;
        self.renewed = now;
        is_new
    }
}

fn at(folder: &File, name: &str) -> String {
    format!("/proc/self/fd/{}/{name}", folder.as_raw_fd())
}

/// When `look` in this folder was written last, or nothing if there is none.
fn renewed(folder: &File) -> Option<SystemTime> {
    let about = fs::metadata(at(folder, ASKED)).ok()?;
    about.is_file().then(|| about.modified().ok())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_the_file_opens_the_view_and_each_renewal_asks_once() {
        let folder = std::env::temp_dir().join(format!("lumo-look-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let place = folder.to_str().unwrap();
        assert!(Look::find(place).is_none());
        // A folder of that name is no wish.
        fs::create_dir(folder.join(ASKED)).unwrap();
        assert!(Look::find(place).is_none());
        fs::remove_dir(folder.join(ASKED)).unwrap();

        let asked = File::create(folder.join(ASKED)).unwrap();
        let mut look = Look::find(place).unwrap();
        assert!(!look.is_asked());
        let later = SystemTime::now() + Duration::from_secs(1);
        asked.set_modified(later).unwrap();
        assert!(look.is_asked() && !look.is_asked());
        fs::remove_file(folder.join(ASKED)).unwrap();
        assert!(!look.is_asked());

        // What somebody else could read before is for its owner alone now, and empty.
        let old = folder.join(PICTURE);
        fs::write(&old, "old").unwrap();
        fs::set_permissions(&old, Permissions::from_mode(0o644)).unwrap();
        look.file(PICTURE).unwrap();
        let about = fs::metadata(&old).unwrap();
        assert_eq!(
            (about.len(), about.permissions().mode() & 0o777),
            (0, 0o600)
        );
        fs::remove_dir_all(folder).unwrap();
    }
}
