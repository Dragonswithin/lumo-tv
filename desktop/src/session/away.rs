// SPDX-License-Identifier: GPL-2.0-or-later
//! Moves a paused desktop out of the memory and back, without any loss. `visit` does this when
//! the memory gets short, instead of closing it.
//!
//! The kernel does the work. `Away::leave` turns on swap files in the folder of the desktop and
//! lowers the memory limit of the frozen groups step by step, so that the kernel writes their
//! pages there. What only came from a file, such as the image, it just drops. Then `leave` puts
//! the limits back. `Away::back` runs after the thaw: the desktop reads what it needs at once,
//! and one thread for each file brings the rest back and turns the file off.
//!
//! Nothing else on the TV may get there, because waiting for the storage would make the menu
//! stutter. While the desktop is away, only full files stay on, so the kernel has no place for
//! a page of anybody else. In the seconds of a move `vm.swappiness` 0 keeps it from taking one,
//! as long as it finds any file pages to drop. A file that is being turned off takes nothing.
//!
//! The files are only good as long as the TV has power. They hold pieces of the person's work,
//! so they go when the desktop closes. `clear` also deletes those that a crash or a power cut
//! has left, before anything else happens in the folder.
use super::{MIB, Session};
use lumo_line::desktop::AWAY;
use std::collections::BTreeSet;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, PipeReader, Result, Write, pipe};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Small, because the last one or two files are never full and come back at once.
const FILE: u64 = 16 * MIB;
/// This kernel takes 29 at most.
const MOST: usize = 28;
/// What has to stay free on the storage.
const RESERVE: u64 = 64 * MIB;
/// How much one step moves, so that somebody who opens the desktop never waits for long.
const STEP: u64 = 8 * MIB;
const LEAST: u64 = MIB;
/// More than this left in the memory was not worth it, and the desktop closes as it did before.
const ENOUGH: u64 = 64 * MIB;
/// How long the last return may still take before a new move.
const PATIENCE: Duration = Duration::from_secs(20);
const PAGE: u64 = 4096;

/// What `leave` has reached.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Moved {
    /// It is away. These bytes are on the storage.
    Out(u64),
    /// Somebody wants something first. A part of it can be away.
    Interrupted,
}

pub struct Away {
    folder: PathBuf,
    /// Files that are whole, and those of them that the kernel uses.
    made: BTreeSet<usize>,
    on: BTreeSet<usize>,
    returning: Option<Returning>,
}

struct Returning {
    threads: Vec<JoinHandle<()>>,
    /// It ends with the last thread.
    over: PipeReader,
    gives_up: Arc<AtomicBool>,
}

impl Away {
    pub fn new(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
            made: BTreeSet::new(),
            on: BTreeSet::new(),
            returning: None,
        }
    }

    /// Only for a frozen session. `is_wanted` says whether somebody waits for an answer. After
    /// an error a part can be away, and `back` brings it.
    pub fn leave(&mut self, session: &Session, is_wanted: &dyn Fn() -> bool) -> Result<Moved> {
        if !self.wait(PATIENCE, is_wanted) {
            return match is_wanted() {
                true => Ok(Moved::Interrupted),
                false => Err(Error::from_raw_os_error(libc::ETIMEDOUT)),
            };
        }
        // No other swap is on this TV, so nothing needs the old values again. The desktop has a
        // value of its own, see `Group::new`. The second one makes the kernel read 128 KiB at once
        // when the desktop comes back.
        fs::write("/proc/sys/vm/swappiness", "0")?;
        fs::write("/proc/sys/vm/page-cluster", "5")?;
        let groups = session.groups()?;
        let desktop = groups.last().ok_or(ErrorKind::NotFound)?;
        let mut room: u64 = self.used()?.iter().map(|file| file.size - file.used).sum();
        let needed = anonymous(&fs::read_to_string(desktop.join("memory.stat"))?)?;
        while room < needed + FILE && self.on.len() < MOST {
            if !self.add(is_wanted)? {
                return Ok(Moved::Interrupted);
            }
            room += FILE - PAGE;
        }
        for group in &groups {
            if !squeeze(group, is_wanted)? {
                return Ok(Moved::Interrupted);
            }
        }
        let used = self.used()?;
        let full = |file: &&Swap| file.used >= file.size;
        let rest: Vec<_> = used.iter().filter(|file| !full(file)).collect();
        // They hold little, and one after the other would take longer.
        let paths = rest.iter().map(|file| self.path(file.number));
        let threads: Vec<_> = paths
            .map(|path| thread::spawn(move || turn_off(&path)))
            .collect();
        for thread in threads {
            thread.join().map_err(|_| ErrorKind::Other)??;
        }
        rest.iter()
            .for_each(|file| _ = self.on.remove(&file.number));
        if number(&desktop.join("memory.usage_in_bytes"))? > ENOUGH {
            return Err(Error::from_raw_os_error(libc::ENOMEM));
        }
        Ok(Moved::Out(
            used.iter().filter(full).map(|file| file.used).sum(),
        ))
    }

    /// Whether anything of the desktop can be on the storage.
    pub fn is_away(&self) -> bool {
        !self.on.is_empty()
    }

    /// The same, and nothing brings it back at the moment.
    pub fn rests(&self) -> bool {
        self.is_away() && self.returning.is_none()
    }

    /// Everything into the memory again. It works for a frozen and for a running desktop and
    /// doesn't wait. `over` becomes readable at the end.
    pub fn back(&mut self) -> Result<()> {
        if self.returning.is_some() || self.on.is_empty() {
            return Ok(());
        }
        let (over, last) = pipe()?;
        let gives_up = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::new();
        for &number in &self.on {
            let (path, last, gives_up) = (self.path(number), last.try_clone()?, gives_up.clone());
            threads.push(thread::spawn(move || {
                give_way();
                // It fails without enough memory. Until it works, the pages stay where they are,
                // and the desktop still finds them.
                while turn_off(&path).is_err() && !gives_up.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(500));
                }
                drop(last);
            }));
        }
        self.returning = Some(Returning {
            threads,
            over,
            gives_up,
        });
        Ok(())
    }

    /// Readable when everything is back. -1 if nothing is on its way.
    pub fn over(&self) -> RawFd {
        let returning = self.returning.as_ref();
        returning.map_or(-1, |returning| returning.over.as_raw_fd())
    }

    /// Call it when `over` is readable.
    pub fn finish(&mut self) {
        if let Some(returning) = self.returning.take() {
            for thread in returning.threads {
                let _ = thread.join();
            }
            self.on.clear();
        }
    }

    /// Until everything is back. False if somebody wants something first or it takes too long.
    pub fn wait(&mut self, patience: Duration, is_wanted: &dyn Fn() -> bool) -> bool {
        let late = Instant::now() + patience;
        let is_done = |thread: &JoinHandle<()>| thread.is_finished();
        while let Some(returning) = &self.returning {
            if returning.threads.iter().all(is_done) {
                self.finish();
            } else if is_wanted() || Instant::now() >= late {
                return false;
            } else {
                thread::sleep(Duration::from_millis(20));
            }
        }
        true
    }

    fn path(&self, number: usize) -> PathBuf {
        self.folder.join(format!("{AWAY}{number}"))
    }

    /// One more file. False if somebody wants something first.
    fn add(&mut self, is_wanted: &dyn Fn() -> bool) -> Result<bool> {
        let number = (0..).find(|number| !self.on.contains(number)).unwrap();
        let path = self.path(number);
        if !self.made.contains(&number) {
            if crate::home::free(&self.folder)? < FILE + RESERVE {
                return Err(Error::from_raw_os_error(libc::ENOSPC));
            }
            let done = make(&path, is_wanted);
            if !matches!(done, Ok(true)) {
                let _ = fs::remove_file(&path);
                return done;
            }
            self.made.insert(number);
        }
        turn_on(&path)?;
        self.on.insert(number);
        Ok(true)
    }

    /// How full our files are.
    fn used(&self) -> Result<Vec<Swap>> {
        Ok(swaps(&fs::read_to_string("/proc/swaps")?, &self.folder))
    }
}

impl Drop for Away {
    /// After the end of the session, so nothing of it has to come back any more.
    fn drop(&mut self) {
        if let Some(returning) = &self.returning {
            returning.gives_up.store(true, Ordering::Release);
        }
        self.finish();
        if let Err(error) = clear(&self.folder) {
            eprintln!("the desktop's part on the storage: {error}");
        }
    }
}

/// Turn off and delete all files of `Away` in this folder. Only for the owner of its lock.
pub fn clear(folder: &Path) -> Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_str().is_some_and(|name| name.starts_with(AWAY)) {
            // Most of them are off already. The kernel doesn't delete one that is on.
            let _ = turn_off(&entry.path());
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

impl Session {
    /// The memory groups of the desktop, each before the one around it.
    fn groups(&self) -> Result<Vec<PathBuf>> {
        fn below(path: PathBuf, all: &mut Vec<PathBuf>) -> Result<()> {
            for entry in fs::read_dir(&path)? {
                let entry = entry?;
                if entry.file_type()?.is_dir() {
                    below(entry.path(), all)?;
                }
            }
            all.push(path);
            Ok(())
        }
        let mut all = Vec::new();
        let desktop = format!("/proc/self/fd/{}", self.budget.as_raw_fd());
        below(desktop.into(), &mut all)?;
        Ok(all)
    }
}

/// Lower the limit as far as the kernel can follow, and put it back. False if somebody wants
/// something first.
fn squeeze(group: &Path, is_wanted: &dyn Fn() -> bool) -> Result<bool> {
    let limit = group.join("memory.limit_in_bytes");
    let before = fs::read_to_string(&limit)?;
    let lower = || -> Result<bool> {
        loop {
            if is_wanted() {
                return Ok(false);
            }
            let used = number(&group.join("memory.usage_in_bytes"))?;
            let aim = used.saturating_sub(STEP).max(LEAST);
            match fs::write(&limit, aim.to_string()) {
                // The rest can't go.
                Err(error) if error.raw_os_error() == Some(libc::EBUSY) => return Ok(true),
                Err(error) => return Err(error),
                Ok(()) if aim == LEAST => return Ok(true),
                Ok(()) => {}
            }
        }
    };
    let done = lower();
    fs::write(&limit, before.trim())?;
    done
}

fn number(path: &Path) -> Result<u64> {
    let text = fs::read_to_string(path)?;
    text.trim()
        .parse()
        .map_err(|_| ErrorKind::InvalidData.into())
}

/// What has to be written, in bytes. The kernel counts shared memory with it.
fn anonymous(stat: &str) -> Result<u64> {
    let field = |name: &str| {
        let line = stat.lines().find_map(|line| line.strip_prefix(name))?;
        line.trim().parse::<u64>().ok()
    };
    let both = field("total_active_anon ").zip(field("total_inactive_anon "));
    both.map(|(one, other)| one + other)
        .ok_or_else(|| ErrorKind::InvalidData.into())
}

#[derive(Debug, Eq, PartialEq)]
struct Swap {
    number: usize,
    size: u64,
    used: u64,
}

/// The files of `Away` in `/proc/swaps`, which counts in KiB.
fn swaps(text: &str, folder: &Path) -> Vec<Swap> {
    let file = |line: &str| {
        let mut words = line.split_ascii_whitespace();
        let path = Path::new(words.next()?);
        let name = path.file_name()?.to_str()?.strip_prefix(AWAY)?;
        let mut kib = || words.next()?.parse::<u64>().ok();
        let is_ours = path.parent() == Some(folder);
        kib(); // The kind.
        let (size, used) = (kib()? << 10, kib()? << 10);
        is_ours.then_some(Swap {
            number: name.parse().ok()?,
            size,
            used,
        })
    };
    text.lines().filter_map(file).collect()
}

/// The first page of a swap file, as `mkswap` writes it.
fn head() -> [u8; PAGE as usize] {
    let mut page = [0; PAGE as usize];
    page[1024..1028].copy_from_slice(&1u32.to_ne_bytes());
    page[1028..1032].copy_from_slice(&((FILE / PAGE - 1) as u32).to_ne_bytes());
    page[PAGE as usize - 10..].copy_from_slice(b"SWAPSPACE2");
    page
}

/// The kernel wants a file without holes, so all of it is written. False if somebody wants
/// something first.
fn make(path: &Path, is_wanted: &dyn Fn() -> bool) -> Result<bool> {
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    let zeros = vec![0; MIB as usize];
    for _ in 0..FILE / MIB {
        if is_wanted() {
            return Ok(false);
        }
        file.write_all(&zeros)?;
        // Short memory is the reason for all this, so nothing of it piles up there.
        file.sync_data()?;
        // SAFETY: only advice about an open file.
        unsafe { libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    }
    file.write_all_at(&head(), 0)?;
    file.sync_all()?;
    Ok(true)
}

fn turn_on(path: &Path) -> Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: a live C string.
    super::check(unsafe { libc::swapon(path.as_ptr(), 0) })
}

/// Brings its pages back and takes as long as that. It is no error if the file is off already.
fn turn_off(path: &Path) -> Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: a live C string.
    match super::check(unsafe { libc::swapoff(path.as_ptr()) }) {
        Err(error) if error.raw_os_error() == Some(libc::EINVAL) => Ok(()),
        done => done,
    }
}

/// This thread reads only when the desktop itself doesn't need the storage.
fn give_way() {
    const THIS_THREAD: libc::c_int = 1;
    const LAST_OF_BEST_EFFORT: libc::c_int = 2 << 13 | 7;
    // SAFETY: only the order of this thread's reads. Without it everything still works.
    unsafe { libc::syscall(libc::SYS_ioprio_set, THIS_THREAD, 0, LAST_OF_BEST_EFFORT) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::Folder;

    #[test]
    fn only_our_own_files_count() {
        let text = "Filename\t\t\t\tType\t\tSize\tUsed\tPriority\n\
            /data/lumo-extras/desktop/swap.0        file\t\t16380\t16380\t-1\n\
            /data/lumo-extras/desktop/swap.11       file\t\t16380\t7380\t-2\n\
            /data/swap.3                            file\t\t16380\t0\t-3\n\
            /dev/block/zram0                        partition\t9999\t0\t5\n";
        let file = |number, used: u64| Swap {
            number,
            size: FILE - PAGE,
            used: used << 10,
        };
        let found = swaps(text, Path::new("/data/lumo-extras/desktop"));
        assert_eq!(found, [file(0, 16380), file(11, 7380)]);
    }

    #[test]
    fn shared_memory_and_all_tabs_have_to_be_written() {
        let stat = "cache 9\nrss 5\nactive_anon 1\ntotal_inactive_anon 4096\n\
            total_active_anon 8192\ntotal_inactive_file 77\n";
        assert_eq!(anonymous(stat).unwrap(), 12288);
        assert!(anonymous("active_anon 1\n").is_err());
    }

    #[test]
    fn a_file_is_whole_or_gone_and_clearing_leaves_all_others() {
        let folder = Folder::new("away");
        let path = folder.0.join(format!("{AWAY}0"));
        assert!(make(&path, &|| false).unwrap());
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes.len() as u64, FILE);
        assert_eq!(&bytes[4086..4096], b"SWAPSPACE2");
        assert_eq!(bytes[1028..1032], 4095u32.to_ne_bytes());

        // Somebody opens the desktop while the next one is written.
        let mut away = Away::new(&folder.0);
        away.on.insert(0);
        assert!(!away.add(&|| true).unwrap());
        assert!(!folder.0.join(format!("{AWAY}1")).exists() && !away.on.contains(&1));
        fs::write(folder.0.join("home.ext4"), "work").unwrap();
        drop(away);
        let left = fs::read_dir(&folder.0).unwrap().flatten();
        assert_eq!(
            left.map(|entry| entry.file_name()).collect::<Vec<_>>(),
            ["home.ext4"]
        );
    }

    #[test]
    fn nothing_to_bring_back_is_no_wait() {
        let folder = Folder::new("back");
        let mut away = Away::new(&folder.0);
        away.back().unwrap();
        assert_eq!(away.over(), -1);
        assert!(!away.is_away() && away.wait(Duration::ZERO, &|| true));
    }
}
