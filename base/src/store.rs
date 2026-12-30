// SPDX-License-Identifier: GPL-2.0-or-later
//! The file in which Lumo's settings outlive standby and a power cut.
//!
//! It is one small file on the TV's data partition. The locked system does not mount that
//! partition, so `mount` does. If it fails, everything still works, but the TV forgets its
//! settings when it switches off. What the lines mean is up to `settings`. Only root can
//! read the file, because `lock` keeps the sum of a PIN there. The partition also
//! has the folders of Lumo's other programs, and `protect` keeps strangers away from their
//! names.
//!
//! A thread of its own writes the file once the settings have been calm for a moment. So
//! a held volume key costs one write and never has to wait for the storage. The new
//! file replaces the old one only when it is complete. The same thread leaves the word of
//! `restart`. Only the number of wrong PINs is written at once. Otherwise, whoever guesses one
//! could take it back by pulling the plug.
use crate::note;
use crate::restart::{self, Cause};
use crate::settings::Settings;
use std::ffi::CString;
use std::fs::{self, File, Permissions};
use std::io::{Error, ErrorKind, Result, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

const PARTITION: &str = "/dev/block/platform/sigma-sdhci.0/by-name/data";
const PLACE: &str = "/data";
/// The folder for everything that belongs to Lumo.
pub const FOLDER: &str = lumo_line::reset::BASE;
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
    /// Leave word about a restart, or take it back.
    Restart(Option<Cause>),
    /// Write at once what still waits, then answer whether the file has the newest text.
    Finish(Sender<bool>),
}

/// The way to the thread that writes the file.
pub struct Store {
    folder: PathBuf,
    /// The newest text.
    text: String,
    /// The word that `restart` has from here.
    expected: Option<Cause>,
    writer: Sender<Job>,
}

impl Store {
    /// A failed reset must neither open the old file nor save anything
    /// alongside it. Only the folder is kept for an explicit retry.
    pub fn during_reset(folder: &Path) -> Self {
        let (writer, _) = channel();
        Self {
            folder: folder.into(),
            text: String::new(),
            expected: None,
            writer,
        }
    }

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
            expected: None,
            writer,
        })
    }

    /// A clean install or a completed reset, before the phone service
    /// creates its identity. Existence suffices. In particular, never
    /// open another program's certificate, device list or permissions.
    pub fn unconfigured(&self, phones: &Path) -> bool {
        let missing = |path: PathBuf| {
            path.symlink_metadata()
                .is_err_and(|error| error.kind() == ErrorKind::NotFound)
        };
        self.text.is_empty()
            && lumo_line::reset::directory(&self.folder).is_ok()
            && missing(self.folder.join(FILE))
            && lumo_line::reset::directory(phones).is_ok()
            && ["certificate.json", "phones.json", "assistants"]
                .iter()
                .all(|file| missing(phones.join(file)))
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
            let wrong_pins = |text: &str| Settings::read(text).wrong_pins();
            let is_urgent = wrong_pins(&text) != wrong_pins(&self.text);
            self.text.clone_from(&text);
            let _ = self.writer.send(Job::Write(text));
            if is_urgent {
                // Nobody waits for the answer.
                let (done, _) = channel();
                let _ = self.writer.send(Job::Finish(done));
            }
        }
    }

    /// Say why a restart may come now, or that none does any more. The same again costs nothing.
    /// `finish` waits for this as well.
    pub fn expect_restart(&mut self, cause: Option<Cause>) {
        if cause != self.expected {
            self.expected = cause;
            let _ = self.writer.send(Job::Restart(cause));
        }
    }

    /// Wait until everything is written, but not longer than `PATIENCE`.
    pub fn finish(&self) {
        let (done, wait) = channel();
        if self.writer.send(Job::Finish(done)).is_ok() && wait.recv_timeout(PATIENCE).is_err() {
            note!("store: the last settings may be lost");
        }
    }

    /// Keep this text, and wait until the file has it. Without that, the answer is `false`.
    #[cfg(feature = "bluetooth-setup")]
    pub fn keep_now(&mut self, text: String) -> bool {
        let (done, wait) = channel();
        self.text.clone_from(&text);
        // Also the same text again, because an earlier try can have failed.
        self.writer.send(Job::Write(text)).is_ok()
            && self.writer.send(Job::Finish(done)).is_ok()
            && wait.recv_timeout(PATIENCE).unwrap_or(false)
    }
}

/// The writing thread. It ends with the `Store`.
fn serve(folder: &Path, jobs: &Receiver<Job>) {
    let mut waiting: Option<String> = None;
    let mut is_written = true;
    let mut write = |text: Option<String>| {
        if let Some(text) = text {
            let done = write(folder, &text);
            is_written = done.is_ok();
            if let Err(error) = done {
                note!("store: {error}");
            }
        }
        is_written
    };
    loop {
        let job = if waiting.is_some() {
            jobs.recv_timeout(CALM)
        } else {
            jobs.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match job {
            Ok(Job::Write(text)) => waiting = Some(text),
            Ok(Job::Restart(cause)) => {
                if let Err(error) = restart::expect(folder, cause) {
                    note!("no word about a restart: {error}");
                }
            }
            Ok(Job::Finish(done)) => {
                let _ = done.send(write(waiting.take()));
            }
            Err(RecvTimeoutError::Timeout) => {
                write(waiting.take());
            }
            Err(RecvTimeoutError::Disconnected) => {
                write(waiting.take());
                return;
            }
        }
    }
}

/// Replace the file. After a power cut there is either the old one or the new one.
fn write(folder: &Path, text: &str) -> Result<()> {
    fs::create_dir_all(folder)?;
    let draft: PathBuf = folder.join(DRAFT);
    // Nobody else needs it, and it has the sum of a PIN. An old draft may have other rights.
    let _ = fs::remove_file(&draft);
    let new = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&draft);
    let mut file = new?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    fs::rename(&draft, folder.join(FILE))?;
    File::open(folder)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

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
        let mode = fs::metadata(folder.0.join(FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(!folder.0.join(DRAFT).exists());
    }

    #[cfg(feature = "bluetooth-setup")]
    #[test]
    fn a_text_that_has_to_be_there_is_in_the_file_or_the_answer_is_no() {
        let folder = Folder::new("now");
        let mut store = Store::open(&folder.0).unwrap();
        let saved = || fs::read_to_string(folder.0.join(FILE)).unwrap();
        assert!(store.keep_now("volume = 1\n".into()));
        assert_eq!(saved(), "volume = 1\n");
        // Nothing can be written while a folder has the name of the draft.
        fs::create_dir(folder.0.join(DRAFT)).unwrap();
        for _ in 0..2 {
            assert!(!store.keep_now("volume = 2\n".into()));
            assert_eq!(saved(), "volume = 1\n");
        }
        fs::remove_dir(folder.0.join(DRAFT)).unwrap();
        assert!(store.keep_now("volume = 2\n".into()));
        assert_eq!(saved(), "volume = 2\n");
    }

    #[test]
    fn a_wrong_pin_counts_even_if_somebody_pulls_the_plug_at_once() {
        let folder = Folder::new("wrong");
        let mut store = Store::open(&folder.0).unwrap();
        let mut settings = Settings::read("lock.wrong = 2\n");
        store.keep(settings.text());
        store.finish();
        settings.note_pin(false);
        store.keep(settings.text());
        let kept = || fs::read_to_string(folder.0.join(FILE)).unwrap();
        let end = Instant::now() + CALM / 2;
        while Instant::now() < end && kept() != settings.text() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(kept(), "lock.wrong = 3\n");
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
    fn fresh_setup_only_with_no_settings_or_phone_state() {
        use std::os::unix::fs::symlink;
        let root = Folder::new("setup");
        let store = Store::open(&root.0).unwrap();
        let phones = root.0.join("phones");
        assert!(store.unconfigured(&phones));
        fs::create_dir(&phones).unwrap();
        for name in ["certificate.json", "phones.json", "assistants"] {
            let file = phones.join(name);
            fs::write(&file, []).unwrap();
            assert!(!store.unconfigured(&phones));
            fs::remove_file(file).unwrap();
        }
        let file = root.0.join(FILE);
        fs::write(&file, []).unwrap();
        assert!(
            !store.unconfigured(&phones),
            "default values are still configured"
        );
        fs::remove_file(file).unwrap();
        assert!(store.unconfigured(&phones));
        fs::remove_dir(&phones).unwrap();
        symlink(root.0.join("missing"), &phones).unwrap();
        assert!(!store.unconfigured(&phones));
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
    fn a_restart_leaves_its_cause_with_the_last_settings() {
        let folder = Folder::new("restart");
        let mut store = Store::open(&folder.0).unwrap();
        store.expect_restart(Some(Cause::Silence));
        store.keep("volume = 5\n".into());
        store.expect_restart(Some(Cause::Ordered));
        store.finish();
        assert_eq!(Store::open(&folder.0).unwrap().text(), "volume = 5\n");
        assert_eq!(restart::recall(&folder.0), Some(Cause::Ordered));
    }

    #[test]
    fn a_folder_that_cannot_be_written_stops_nothing() {
        let mut store = Store::open(Path::new("/proc/none")).unwrap();
        store.keep("input = 2\n".into());
        store.expect_restart(Some(Cause::Ordered));
        store.finish();
        assert_eq!(store.text(), "input = 2\n");
    }

    #[test]
    fn a_pending_reset_never_reads_or_replaces_saved_settings() {
        let folder = Folder::new("pending");
        fs::create_dir_all(&folder.0).unwrap();
        fs::write(folder.0.join(FILE), "from the previous person").unwrap();
        let mut store = Store::during_reset(&folder.0);
        assert!(store.text().is_empty());
        store.keep("new settings".into());
        store.finish();
        assert_eq!(
            fs::read_to_string(folder.0.join(FILE)).unwrap(),
            "from the previous person"
        );
    }
}
