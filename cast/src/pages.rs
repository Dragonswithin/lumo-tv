// SPDX-License-Identifier: GPL-2.0-or-later
//! What the pages of a cast have stored, from one start of the receiver to the next.
//!
//! A page can keep things in the browser's local storage: its settings, how fast the line was, or a
//! sign-in. The receiver writes them below its home folder, which is only in memory. This copies
//! them into one file in Lumo's folder for this program, and gives them to the next receiver before
//! that starts. Everything else ends with the receiver: databases, caches and cookies. So does the
//! account in YouTube, because its page for Cast never stores that.
//!
//! Whoever has the file can be signed in with it. So only root can read it, no message has anything
//! of it, and nothing copies it to another computer. The base deletes `FOLDER` when the owner does
//! not want it, takes back Google's terms or takes the extra away, also if this program does not
//! run, see `secrets` in `base/src/parts.rs`. A TV made as new has nothing of it either.
//!
//! The storage is a LevelDB. That adds to its files or makes new ones, but it never changes what it
//! has written. So a copy is whole if all files are the same before and after it. `follow` waits for
//! such a calm moment, and between two copies for the sake of the flash memory. The receiver itself
//! can take a minute before it writes what a page has stored, and does so at once only when the page
//! or the receiver ends. So the copy that counts is the one of `finish`, after the receiver has ended
//! in peace.
//!
//! A new copy takes the place of the last one in a single step, once all of it is on the flash
//! memory. So there is always a whole one, whatever ends this program or the TV. Without a copy, or
//! with a damaged one, the pages begin with nothing, and the receiver starts all the same. If the copy
//! cannot be read at this start, they also begin with nothing, but then it stays for the next one.
//!
//! The receiver talks to the whole network, so its folder is not to be trusted. This follows no
//! link in there, takes only ordinary files, and keeps nothing at all if they are too large.
use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Write, copy};
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, chown};
use std::path::{Component, Path};
use std::time::{Duration, Instant, SystemTime};

/// In the folder for this program. The base knows this name, too.
const FOLDER: &str = "pages";
/// It begins with a line that names all files with their lengths, as JSON. Then their contents
/// follow one after the other.
const FILE: &str = "stored";
const NEW: &str = "new";
/// The receiver's folder for the local storage of all pages, in its home folder.
const STORAGE: &str = "Local Storage";
/// LevelDB makes these again: its lock, and a log for people.
const NOT_KEPT: [&str; 3] = ["LOCK", "LOG", "LOG.old"];
/// The browser lets each page store 10 MB, and YouTube needs less than 100 KB. So this has room for
/// one page that takes all of it, for the others, and for what LevelDB has not cleaned up yet.
const LARGEST: u64 = 16 << 20;
/// What stays free on the flash memory next to a copy, for the TV's own settings and everything else
/// that has to be written. `web/src/store.rs` leaves as much.
const RESERVE: u64 = 32 << 20;
/// Files and folders. All files are open during a copy, and a process can have 1024.
const MOST: usize = 400;
const LONGEST_LIST: u64 = 256 << 10;
/// How often this looks for changes. Nobody writes if nothing has changed from one look to the next.
const LOOK: Duration = Duration::from_secs(5);
/// The shortest time between two copies, and how many bytes each second of a longer one stands for.
/// During a video YouTube stores the speed of the line about every 40 s, which is not worth a copy each
/// time. And a page that never stops writing costs less than 400 MB a day, so that the flash memory
/// of the TV lasts for decades.
const PAUSE: Duration = Duration::from_secs(300);
const PACE: u64 = 4096;

/// What changes with a file: its length, the time, and its number in the file system.
type Mark = (u64, SystemTime, u64);
/// The files by their place below the home folder.
type Marks = BTreeMap<String, Mark>;
type Files = BTreeMap<String, (Mark, File)>;

#[derive(Default)]
pub struct Pages {
    /// The way to `FOLDER`, which the receiver's space covers. Without it nothing stays.
    folder: Option<File>,
    /// What was there at the last look, and what is in the last copy.
    seen: Marks,
    copied: Marks,
    next_look: Option<Instant>,
    next_copy: Option<Instant>,
    /// The log has each of these only once: that the storage is too large, and the last error.
    is_too_large: bool,
    error: String,
}

impl Pages {
    /// `settings` is Lumo's folder for this program.
    pub fn open(settings: &Path) -> Result<Self> {
        let folder = settings.join(FOLDER);
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder)?;
        Ok(Self {
            folder: Some(File::open(folder)?),
            ..Self::default()
        })
    }

    /// Give a new receiver what the last one has stored. Its home folder is there and has no
    /// `STORAGE` yet. After an error it gets nothing. Unless the copy is damaged, the next receiver
    /// may get all of it, so nothing takes its place until then.
    pub fn put_back(&mut self, home: &Path) -> Result<()> {
        let result = self.give(home);
        if result.as_ref().is_err_and(|error| !is_damage(error)) {
            self.folder = None;
        }
        result
    }

    fn give(&mut self, home: &Path) -> Result<()> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let copy = match File::open(way(folder, FILE)) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            copy => copy?,
        };
        unpack(copy, home).inspect_err(|_| {
            let _ = fs::remove_dir_all(home.join(STORAGE));
        })?;
        self.copied = marks(&self.look(home)?);
        Ok(())
    }

    /// Copy what has changed, once that is worth it. Call this again and again. The same error twice
    /// in a row comes only once.
    pub fn follow(&mut self, home: &Path, now: Instant) -> Result<()> {
        if self.folder.is_none() || self.next_look.is_some_and(|next| now < next) {
            return Ok(());
        }
        self.next_look = Some(now + LOOK);
        self.renew(home, now).or_else(|error| {
            let last = std::mem::replace(&mut self.error, error.to_string());
            match last == self.error {
                true => Ok(()),
                false => Err(error),
            }
        })
    }

    fn renew(&mut self, home: &Path, now: Instant) -> Result<()> {
        let files = self.look(home)?;
        let marks = marks(&files);
        let is_calm = marks == self.seen;
        self.seen = marks;
        if !is_calm || self.next_copy.is_some_and(|next| now < next) {
            return Ok(());
        }
        self.copy(home, &files, now)
    }

    /// Copy the last changes. The receiver has ended.
    pub fn finish(&mut self, home: &Path) -> Result<()> {
        if self.folder.is_none() {
            return Ok(());
        }
        let files = self.look(home)?;
        self.copy(home, &files, Instant::now())
    }

    /// Everything that is worth a copy, which is nothing if it is too large.
    fn look(&mut self, home: &Path) -> Result<Files> {
        let (mut files, mut left) = (Files::new(), MOST);
        let done = open(&File::open(home)?, STORAGE)
            .and_then(|folder| gather(&folder, STORAGE, &mut left, &mut files));
        let size: u64 = files.values().map(|((length, ..), _)| length).sum();
        let is_too_large = match done {
            Err(error) if error.kind() == ErrorKind::QuotaExceeded => true,
            // No page has stored anything yet.
            Err(error) if is_no_file(&error) => false,
            done => done.map(|()| size > LARGEST)?,
        };
        if is_too_large {
            files.clear();
            if !self.is_too_large {
                eprintln!("lumo-cast: apps have stored too much, so nothing of it stays");
            }
        }
        self.is_too_large = is_too_large;
        Ok(files)
    }

    fn copy(&mut self, home: &Path, files: &Files, now: Instant) -> Result<()> {
        let marks = marks(files);
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        if marks == self.copied {
            return Ok(());
        }
        let size: u64 = marks.values().map(|(length, ..)| length).sum();
        // This counts after an error, too.
        self.next_copy = Some(now + PAUSE.max(Duration::from_secs(size / PACE)));
        if free(folder)? < size + RESERVE {
            let text = "the TV has no more space for it";
            return Err(Error::new(ErrorKind::StorageFull, text));
        }
        let (new, place) = (way(folder, NEW), way(folder, FILE));
        let done = pack(files, &new).and_then(|()| {
            // Otherwise somebody has written meanwhile, and the next calm moment comes.
            let is_whole = self::marks(&self.look(home)?) == marks;
            if is_whole {
                fs::rename(&new, place)?;
            }
            Ok(is_whole)
        });
        // Half a copy would only take the space.
        if !matches!(done, Ok(true)) {
            let _ = fs::remove_file(new);
        }
        if !done? {
            return Ok(());
        }
        if let Some(folder) = &self.folder {
            folder.sync_all()?;
        }
        self.copied = marks;
        self.error.clear();
        Ok(())
    }
}

/// Add all files of a folder. `name` is its place in the home folder, and `left` says how many more
/// entries there may be.
fn gather(folder: &File, name: &str, left: &mut usize, all: &mut Files) -> Result<()> {
    for entry in fs::read_dir(way(folder, ""))? {
        *left = left.checked_sub(1).ok_or(ErrorKind::QuotaExceeded)?;
        let Ok(part) = entry?.file_name().into_string() else {
            continue;
        };
        let file = match open(folder, &part) {
            Err(error) if is_no_file(&error) => continue,
            file => file?,
        };
        let (name, about) = (format!("{name}/{part}"), file.metadata()?);
        if about.is_dir() {
            gather(&file, &name, left, all)?;
        } else if about.is_file() && !NOT_KEPT.contains(&part.as_str()) {
            let mark = (about.len(), about.modified()?, about.ino());
            all.insert(name, (mark, file));
        }
    }
    Ok(())
}

fn marks(files: &Files) -> Marks {
    let mark = |(name, (mark, _)): (&String, &(Mark, File))| (name.clone(), *mark);
    files.iter().map(mark).collect()
}

/// Open a file or a folder in this one, but no link. It waits for nobody.
fn open(folder: &File, name: &str) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(way(folder, name))
}

/// Whether `open` has found nothing, a link or a socket. After any other error there may be a file
/// that a copy would lack.
fn is_no_file(error: &Error) -> bool {
    let known = [libc::ENOENT, libc::ELOOP, libc::ENXIO];
    error.raw_os_error().is_some_and(|it| known.contains(&it))
}

fn way(folder: &File, name: &str) -> String {
    format!("/proc/self/fd/{}/{name}", folder.as_raw_fd())
}

/// How many bytes there is room for in the file system of this folder.
fn free(folder: &File) -> Result<u64> {
    let mut about = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the kernel fills in the whole structure, unless it reports an error.
    let about = unsafe {
        if libc::fstatvfs(folder.as_raw_fd(), about.as_mut_ptr()) != 0 {
            return Err(Error::last_os_error());
        }
        about.assume_init()
    };
    let bytes = u128::from(about.f_bavail) * u128::from(about.f_frsize);
    Ok(bytes.try_into().unwrap_or(u64::MAX))
}

/// Write a copy to this place, down to the flash memory.
fn pack(files: &Files, place: &str) -> Result<()> {
    let mut options = OpenOptions::new();
    let mut to = options
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(place)?;
    let length = |(name, ((length, ..), _)): (_, &(Mark, _))| (name, *length);
    let list: Vec<(&String, u64)> = files.iter().map(length).collect();
    writeln!(to, "{}", serde_json::to_string(&list)?)?;
    for ((length, ..), file) in files.values() {
        if copy(&mut file.take(*length), &mut to)? != *length {
            return Err(ErrorKind::UnexpectedEof.into());
        }
    }
    to.sync_all()
}

/// The files belong to whoever has the home folder.
fn unpack(from: File, home: &Path) -> Result<()> {
    let (size, owner) = (from.metadata()?.len(), fs::metadata(home)?);
    let own = |place: &Path| chown(place, Some(owner.uid()), Some(owner.gid()));
    let (mut from, mut list) = (BufReader::new(from), Vec::new());
    from.by_ref()
        .take(LONGEST_LIST)
        .read_until(b'\n', &mut list)?;
    let damaged = || Error::new(ErrorKind::InvalidData, "the copy is damaged");
    let files: Vec<(String, u64)> = serde_json::from_slice(&list).map_err(|_| damaged())?;
    let end = files
        .iter()
        .try_fold(list.len() as u64, |end, (_, length)| {
            end.checked_add(*length)
        });
    let is_known = files.iter().all(|(name, _)| is_in_storage(name));
    if end != Some(size) || size > LARGEST + LONGEST_LIST || !is_known {
        return Err(damaged());
    }
    for (name, length) in files {
        let mut place = home.to_path_buf();
        let mut parts = Path::new(&name).components().peekable();
        while let Some(part) = parts.next() {
            place.push(part);
            if parts.peek().is_some() && !place.exists() {
                DirBuilder::new().mode(0o700).create(&place)?;
                own(&place)?;
            }
        }
        let mut options = OpenOptions::new();
        let mut to = options
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&place)?;
        copy(&mut from.by_ref().take(length), &mut to)?;
        own(&place)?;
    }
    Ok(())
}

/// Whether `unpack` could read the copy and found nonsense in it. A name that is there twice, as two
/// files or as a file and a folder, is only found while the files are made.
fn is_damage(error: &Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::InvalidData | ErrorKind::AlreadyExists | ErrorKind::NotADirectory
    )
}

fn is_in_storage(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    parts.next() == Some(Component::Normal(STORAGE.as_ref()))
        && parts.all(|part| matches!(part, Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;

    /// Lumo's folder and the home folders of receivers, which disappear with the test.
    struct Lab {
        root: PathBuf,
        now: Instant,
    }

    impl Lab {
        fn new(name: &str) -> Self {
            let name = format!("lumo-pages-{name}-{}", std::process::id());
            let root = std::env::temp_dir().join(name);
            let now = Instant::now();
            Self { root, now }
        }

        fn home(&self, name: &str) -> PathBuf {
            let home = self.root.join(name);
            fs::create_dir_all(&home).unwrap();
            home
        }

        fn copy(&self) -> PathBuf {
            self.root.join(FOLDER).join(FILE)
        }

        /// Some seconds go by, with a look every 200 ms like the main loop has it.
        fn wait(&mut self, pages: &mut Pages, home: &Path, seconds: u32) {
            for _ in 0..seconds * 5 {
                self.now += Duration::from_millis(200);
                pages.follow(home, self.now).unwrap();
            }
        }

        /// A new receiver, which finds this.
        fn next(&self, name: &str) -> (Pages, PathBuf) {
            let (mut pages, home) = (Pages::open(&self.root).unwrap(), self.home(name));
            pages.put_back(&home).unwrap();
            (pages, home)
        }
    }

    impl Drop for Lab {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    const LOG: &str = "Local Storage/leveldb/000003.log";
    const TABLE: &str = "Local Storage/leveldb/000005.ldb";

    fn write(home: &Path, name: &str, text: &str) {
        let place = home.join(name);
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        let mut file = OpenOptions::new();
        let mut file = file.append(true).create(true).open(place).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn read(home: &Path, name: &str) -> Option<String> {
        fs::read_to_string(home.join(name)).ok()
    }

    #[test]
    fn a_supervisor_error_still_finishes_only_the_storage_the_owner_chose() {
        for remember in [false, true] {
            let lab = Lab::new(if remember { "last" } else { "forget" });
            let home = lab.home("one");
            let mut pages = if remember {
                Pages::open(&lab.root).unwrap()
            } else {
                Pages::default()
            };
            pages.put_back(&home).unwrap();
            write(&home, LOG, "last edit");
            write(&home, "Cookies", "private");
            let mut first = std::process::Command::new("true").spawn().unwrap();
            let error = Err(std::io::Error::other("failed to refresh the list"));
            crate::finish_receiver(&mut first, &mut pages, &home, &error).unwrap();
            assert!(first.try_wait().unwrap().is_some());
            let (_, next) = lab.next("two");
            assert_eq!(read(&next, LOG).as_deref(), remember.then_some("last edit"));
            assert_eq!(read(&next, "Cookies"), None);
        }
    }

    #[test]
    fn a_new_receiver_finds_what_pages_have_stored_and_nothing_else() {
        let lab = Lab::new("next");
        let (mut pages, home) = lab.next("one");
        assert!(!home.join(STORAGE).exists());
        write(&home, LOG, "signed\0in\n[1]");
        write(&home, TABLE, "");
        for other in [
            "Local Storage/leveldb/LOCK",
            "Local Storage/leveldb/LOG",
            ".eureka.conf",
            "Cookies",
            "IndexedDB/https_example.com_0.indexeddb.leveldb/000005.ldb",
        ] {
            write(&home, other, "other");
        }
        pages.finish(&home).unwrap();
        let (_, next) = lab.next("two");
        assert_eq!(read(&next, LOG).unwrap(), "signed\0in\n[1]");
        assert_eq!(read(&next, TABLE).unwrap(), "");
        let names = |folder: &str| {
            let entries = fs::read_dir(next.join(folder)).unwrap();
            let mut names: Vec<_> = entries.map(|entry| entry.unwrap().file_name()).collect();
            names.sort();
            names
        };
        assert_eq!(names(""), ["Local Storage"]);
        assert_eq!(names("Local Storage/leveldb"), ["000003.log", "000005.ldb"]);
        // The way to the copy leaves nothing beside it.
        assert_eq!(fs::read_dir(lab.root.join(FOLDER)).unwrap().count(), 1);
        // Nobody else can read it, neither on the flash memory nor in the home folder.
        let rights = |place: PathBuf| fs::metadata(place).unwrap().permissions().mode() & 0o777;
        assert_eq!(rights(lab.copy()), 0o600);
        assert_eq!(rights(lab.root.join(FOLDER)), 0o700);
        assert_eq!(rights(next.join(LOG)), 0o600);
        assert_eq!(rights(next.join("Local Storage/leveldb")), 0o700);
    }

    #[test]
    fn a_copy_waits_for_a_calm_moment_and_for_the_flash_memory() {
        let mut lab = Lab::new("calm");
        let (mut pages, home) = lab.next("one");
        let copy = lab.copy();
        for _ in 0..4 {
            write(&home, LOG, "1");
            lab.wait(&mut pages, &home, 5);
            assert!(!copy.exists());
        }
        lab.wait(&mut pages, &home, 5);
        assert!(copy.exists());
        // The same again is no change.
        fs::remove_file(&copy).unwrap();
        lab.wait(&mut pages, &home, 600);
        assert!(!copy.exists());
        write(&home, LOG, "2");
        lab.wait(&mut pages, &home, 10);
        assert!(copy.exists());
        fs::remove_file(&copy).unwrap();
        write(&home, LOG, "3");
        lab.wait(&mut pages, &home, 280);
        assert!(!copy.exists());
        lab.wait(&mut pages, &home, 20);
        assert!(copy.exists());
        // The last one of a receiver that ends waits for nothing.
        write(&home, LOG, "4");
        pages.finish(&home).unwrap();
        let (_, next) = lab.next("two");
        assert_eq!(read(&next, LOG).unwrap(), "1111234");
    }

    #[test]
    fn a_large_storage_has_longer_pauses_and_one_that_is_too_large_does_not_stay() {
        let mut lab = Lab::new("large");
        let (mut pages, home) = lab.next("one");
        write(&home, LOG, "in");
        write(&home, TABLE, &"x".repeat(2 << 20));
        lab.wait(&mut pages, &home, 10);
        let copy = lab.copy();
        fs::remove_file(&copy).unwrap();
        write(&home, LOG, "!");
        lab.wait(&mut pages, &home, 500);
        assert!(!copy.exists());
        lab.wait(&mut pages, &home, 20);
        assert!(copy.exists());
        // One page can store 10 MB.
        write(&home, TABLE, &"x".repeat(8 << 20));
        pages.finish(&home).unwrap();
        let (mut pages, home) = lab.next("two");
        assert_eq!(read(&home, TABLE).unwrap().len(), 10 << 20);
        write(&home, TABLE, &"x".repeat(LARGEST as usize - (10 << 20)));
        pages.finish(&home).unwrap();
        let nothing = || !lab.next("empty").1.join(STORAGE).exists();
        assert!(nothing());
        fs::remove_file(home.join(TABLE)).unwrap();
        pages.finish(&home).unwrap();
        assert_eq!(read(&lab.next("three").1, LOG).unwrap(), "in!");
        // Neither may many small files hold up the TV.
        for number in 0..=MOST {
            write(&home, &format!("Local Storage/{number}"), "");
        }
        pages.finish(&home).unwrap();
        assert!(nothing());
    }

    #[test]
    fn a_receiver_cannot_show_this_program_other_files() {
        let lab = Lab::new("links");
        let (mut pages, home) = lab.next("one");
        write(&lab.root, "secret/file", "secret");
        write(&home, LOG, "in");
        symlink(
            lab.root.join("secret/file"),
            home.join("Local Storage/leveldb/000009.log"),
        )
        .unwrap();
        symlink(lab.root.join("secret"), home.join("Local Storage/more")).unwrap();
        // Nobody writes into this one, so an ordinary `open` would wait for ever.
        let pipe =
            std::ffi::CString::new(home.join("Local Storage/pipe").to_str().unwrap()).unwrap();
        // SAFETY: the name ends with a 0.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        pages.finish(&home).unwrap();
        let copy = fs::read(lab.copy()).unwrap();
        assert_eq!(copy, format!("[[\"{LOG}\",2]]\nin").as_bytes());
        fs::remove_dir_all(home.join(STORAGE)).unwrap();
        symlink(lab.root.join("secret"), home.join(STORAGE)).unwrap();
        pages.finish(&home).unwrap();
        assert_eq!(fs::read(lab.copy()).unwrap(), b"[]\n");
    }

    #[test]
    fn a_damaged_copy_gives_nothing_back_and_the_next_one_replaces_it() {
        let lab = Lab::new("damaged");
        let (mut pages, home) = lab.next("one");
        write(&home, LOG, "in");
        pages.finish(&home).unwrap();
        let whole = fs::read(lab.copy()).unwrap();
        let size = LARGEST + LONGEST_LIST;
        let mut too_large = format!("[[\"Local Storage/a\",{size}]]\n").into_bytes();
        too_large.resize(too_large.len() + size as usize, 0);
        let wrong = [
            &whole[..whole.len() - 1],
            b"",
            b"\n",
            b"[[\"/etc/passwd\",0]]\n",
            b"[[\"Local Storage/../../other\",0]]\n",
            b"[[\"other\",0]]\n",
            b"[[\"Local Storage/a\",18446744073709551615],[\"Local Storage/b\",1]]\n",
            b"[[\"Local Storage/a\",0],[\"Local Storage/a\",0]]\n",
            &too_large,
        ];
        for (number, text) in wrong.iter().enumerate() {
            fs::write(lab.copy(), text).unwrap();
            let mut pages = Pages::open(&lab.root).unwrap();
            let home = lab.home(&number.to_string());
            assert!(pages.put_back(&home).is_err(), "{number}");
            assert_eq!(fs::read_dir(&home).unwrap().count(), 0);
            write(&home, LOG, "again");
            pages.finish(&home).unwrap();
            let (_, next) = lab.next(&format!("{number}-next"));
            assert_eq!(read(&next, LOG).unwrap(), "again");
        }
    }

    #[test]
    fn a_copy_that_cannot_be_read_now_is_not_replaced() {
        let lab = Lab::new("unread");
        let (mut pages, home) = lab.next("one");
        write(&home, LOG, "in");
        pages.finish(&home).unwrap();
        let allow = |mode| {
            fs::set_permissions(lab.copy(), PermissionsExt::from_mode(mode)).unwrap();
        };
        allow(0);
        let (mut pages, home) = (Pages::open(&lab.root).unwrap(), lab.home("two"));
        assert!(pages.put_back(&home).is_err());
        allow(0o600);
        write(&home, LOG, "out");
        pages.finish(&home).unwrap();
        assert_eq!(read(&lab.next("three").1, LOG).unwrap(), "in");
    }

    #[test]
    fn an_error_leaves_the_last_copy_alone_and_comes_only_once() {
        let mut lab = Lab::new("error");
        let (mut pages, home) = lab.next("one");
        write(&home, LOG, "in");
        pages.finish(&home).unwrap();
        // Nobody can write there now, whoever runs this test.
        let new = lab.root.join(FOLDER).join(NEW);
        fs::create_dir(&new).unwrap();
        write(&home, LOG, "!");
        let mut errors = 0;
        for _ in 0..200 {
            lab.now += LOOK;
            errors += usize::from(pages.follow(&home, lab.now).is_err());
        }
        assert_eq!(errors, 1);
        assert_eq!(read(&lab.next("two").1, LOG).unwrap(), "in");
        fs::remove_dir(&new).unwrap();
        lab.now += PAUSE;
        lab.wait(&mut pages, &home, 10);
        assert_eq!(read(&lab.next("three").1, LOG).unwrap(), "in!");
    }

    #[test]
    fn without_the_owners_yes_nothing_stays() {
        let mut lab = Lab::new("none");
        let (mut pages, home) = (Pages::default(), lab.home("one"));
        pages.put_back(&home).unwrap();
        write(&home, LOG, "in");
        lab.wait(&mut pages, &home, 100);
        pages.finish(&home).unwrap();
        assert!(!lab.root.join(FOLDER).exists());
    }
}
