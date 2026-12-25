// SPDX-License-Identifier: GPL-2.0-or-later
//! The file in which Lumo's settings outlive standby and a power cut.
//!
//! It is one small file on the TV's data partition. The locked system does not mount that
//! partition, so `mount` does. If it fails, everything still works, but the TV forgets its
//! settings when it switches off. What the lines mean is up to `settings`. The partition also
//! has the folders of Lumo's other programs, and `protect` keeps strangers away from their
//! names.
//!
//! A thread of its own writes the file once the settings have been calm for a moment. So
//! a held volume key costs one write and never has to wait for the storage. The new
//! file replaces the old one only when it is complete.
use crate::note;
use std::ffi::CString;
use std::fs::{self, File, Permissions};
use std::io::{Error, ErrorKind, Result, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

const PARTITION: &str = "/dev/block/platform/sigma-sdhci.0/by-name/data";
const PLACE: &str = "/data";
/// The folder for everything that belongs to Lumo.
pub const FOLDER: &str = "/data/lumo";
const FILE: &str = "base.conf";
/// A new file until it is complete.
const DRAFT: &str = "base.new";
/// The settings are written after they have not changed for this long.
const CALM: Duration = Duration::from_secs(2);
/// How long standby may wait for the last write.
const PATIENCE: Duration = Duration::from_secs(1);

/// Mount the data partition. This is also right if it is mounted already, which happens
/// when the program starts again.
pub fn mount() -> Result<()> {
    let (partition, place) = (CString::new(PARTITION)?, CString::new(PLACE)?);
    // SAFETY: All texts live longer than the call, and this file system needs no data.
    let done = unsafe {
        libc::mount(
            partition.as_ptr(),
            place.as_ptr(),
            c"ext4".as_ptr(),
            libc::MS_NOATIME | libc::MS_NOSUID | libc::MS_NODEV,
            std::ptr::null(),
        )
    };
    match Error::last_os_error() {
        _ if done == 0 => Ok(()),
        error if error.raw_os_error() == Some(libc::EBUSY) => Ok(()),
        error => Err(Error::new(error.kind(), format!("{PARTITION}: {error}"))),
    }
}

/// Let nobody but root make, rename or delete a folder on the data partition. The locked
/// `init` opens it to all programs at each start. Then a program without rights could put a
/// folder of its own into the place of one that root trusts. Call this once `init` is
/// through, and before such a program starts.
pub fn protect() -> Result<()> {
    fs::set_permissions(PLACE, Permissions::from_mode(0o755))
}

enum Job {
    Write(String),
    /// Write at once what still waits, then answer.
    Finish(Sender<()>),
}

/// The way to the thread that writes the file.
pub struct Store {
    folder: PathBuf,
    /// The newest text.
    text: String,
    writer: Sender<Job>,
}

impl Store {
    /// Read the file in `folder`. Without a readable one, `text` is empty.
    pub fn open(folder: &Path) -> Result<Self> {
        let text = fs::read(folder.join(FILE)).unwrap_or_else(|error| {
            if error.kind() != ErrorKind::NotFound {
                note!("store: {error}");
            }
            Vec::new()
        });
        let (writer, jobs) = channel();
        let place = folder.to_path_buf();
        std::thread::Builder::new()
            .name("store".into())
            .spawn(move || serve(&place, &jobs))?;
        Ok(Self {
            folder: folder.into(),
            text: String::from_utf8_lossy(&text).into(),
            writer,
        })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Keep this text from now on. The same one again costs nothing.
    pub fn keep(&mut self, text: String) {
        if text != self.text {
            self.text.clone_from(&text);
            let _ = self.writer.send(Job::Write(text));
        }
    }

    /// Wait until everything is written, but not longer than `PATIENCE`.
    pub fn finish(&self) {
        let (done, wait) = channel();
        if self.writer.send(Job::Finish(done)).is_ok() && wait.recv_timeout(PATIENCE).is_err() {
            note!("store: the last settings may be lost");
        }
    }
}

/// The writing thread. It ends with the `Store`.
fn serve(folder: &Path, jobs: &Receiver<Job>) {
    let mut waiting: Option<String> = None;
    let write = |text: Option<String>| {
        if let Some(Err(error)) = text.map(|text| write(folder, &text)) {
            note!("store: {error}");
        }
    };
    loop {
        let job = if waiting.is_some() {
            jobs.recv_timeout(CALM)
        } else {
            jobs.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match job {
            Ok(Job::Write(text)) => waiting = Some(text),
            Ok(Job::Finish(done)) => {
                write(waiting.take());
                let _ = done.send(());
            }
            Err(RecvTimeoutError::Timeout) => write(waiting.take()),
            Err(RecvTimeoutError::Disconnected) => return write(waiting.take()),
        }
    }
}

/// Replace the file. After a power cut there is either the old one or the new one.
fn write(folder: &Path, text: &str) -> Result<()> {
    fs::create_dir_all(folder)?;
    let draft: PathBuf = folder.join(DRAFT);
    let mut file = File::create(&draft)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    fs::rename(&draft, folder.join(FILE))?;
    File::open(folder)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder for one test, which disappears with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("lumo-store-{name}-{}", std::process::id());
            let folder = Self(std::env::temp_dir().join(name));
            fs::create_dir_all(&folder.0).unwrap();
            folder
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_text_comes_back_after_a_new_start() {
        let folder = Folder::new("again");
        let mut store = Store::open(&folder.0).unwrap();
        assert_eq!(store.text(), "");
        (0..=42).for_each(|volume| store.keep(format!("volume = {volume}\n")));
        store.finish();
        let store = Store::open(&folder.0).unwrap();
        assert_eq!(store.text(), "volume = 42\n");
        assert!(!folder.0.join(DRAFT).exists());
    }

    #[test]
    fn a_damaged_file_costs_only_its_damaged_places() {
        let folder = Folder::new("damaged");
        fs::write(folder.0.join(FILE), b"input = 3\n\xff\xfe\nvolume = 7\n").unwrap();
        let store = Store::open(&folder.0).unwrap();
        assert!(store.text().starts_with("input = 3\n"));
        assert!(store.text().ends_with("\nvolume = 7\n"));
    }

    #[test]
    fn the_same_text_is_not_written_again() {
        let folder = Folder::new("same");
        let mut store = Store::open(&folder.0).unwrap();
        store.keep("input = 1\n".into());
        store.finish();
        fs::remove_file(folder.0.join(FILE)).unwrap();
        store.keep("input = 1\n".into());
        store.finish();
        assert!(!folder.0.join(FILE).exists());
    }

    #[test]
    fn a_folder_that_cannot_be_written_stops_nothing() {
        let mut store = Store::open(Path::new("/proc/none")).unwrap();
        store.keep("input = 2\n".into());
        store.finish();
        assert_eq!(store.text(), "input = 2\n");
    }
}
