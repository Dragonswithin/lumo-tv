// SPDX-License-Identifier: GPL-2.0-or-later
//! Checks a damaged Home, and repairs it after a question on the TV. Base starts
//! `lumo-desktop check` and `lumo-desktop repair` for it, see `Outcome` in
//! `lumo_line::desktop` for the answers.
//!
//! The work is done by `e2fsck` from the image, as `/sbin/e2fsck` there. It gets Home as a
//! loop device. `disk::take` refuses that while the same file is on another one, so Home
//! can't be mounted meanwhile, and `Store` keeps every other desktop program out. For a
//! check the device is read-only, so the kernel refuses any change whatever `e2fsck` does.
//!
//! `e2fsck` runs as root, because Home's file is root's. It has no capabilities, no network
//! and no folder but the image. Its output can have names of files. So nobody reads it.
//!
//! A repair isn't ended early and doesn't need Base. If the power goes, the next opening
//! finds the damage again.
//!
//! `e2fsck` can also fail itself, for example without enough memory. That says nothing about
//! the files. The first time the answer is to start the TV again, and a note in the `Store`
//! remembers which start that was. Only when it fails after another start too is Home given up.
use crate::disk::{self, take};
use crate::place::{self, PATIENCE, SYSTEM};
use crate::store::Store;
use crate::trouble::Trouble;
use crate::{home, offline, policy};
use lumo_line::desktop::{HOME_NOTE, Job, Outcome};
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// A check reads the tables of 512 MB and takes seconds. This is for one that hangs.
const LONGEST_CHECK: Duration = Duration::from_secs(120);
/// `e2fsck` needs a few MB for a disk of this size.
const MEMORY: libc::rlim_t = 128 << 20;
/// Another number after each start of the kernel.
const START: &str = "/proc/sys/kernel/random/boot_id";

/// Only once, in a process with a single thread. `job` is a check or a repair.
pub fn run(store: &Store, job: Job) -> std::result::Result<Outcome, Trouble> {
    let image = store.image()?;
    let home = match home::damaged(store.folder()) {
        Err(Trouble::HomeDamaged) => return Ok(Outcome::Hopeless),
        found => found?,
    };
    offline::isolate(libc::CLONE_NEWIPC)?;
    let loops = place::alone(store, &image)?;
    let system = loops.nodes.join(SYSTEM);
    // An empty folder of the image.
    let folder = system.join("mnt");
    place::small(&folder)?;
    place::node(&folder.join("home"), disk::HOME)?;

    let failed = || Ok(failed(store.folder(), &fs::read_to_string(START)?)?);
    if job == Job::Repair {
        let held = take(&loops, disk::HOME, &home, false, PATIENCE)?;
        let code = e2fsck(&system, "-y", None)?;
        // The last one who closes the device writes it out to the file.
        drop(held);
        home.sync_all()?;
        if said(code)? == Said::Failed {
            return failed();
        }
    }
    let _held = take(&loops, disk::HOME, &home, true, PATIENCE)?;
    let said = said(e2fsck(&system, "-n", Some(LONGEST_CHECK))?)?;
    if said == Said::Failed {
        return failed();
    }
    // It works, so an earlier failure doesn't count any more.
    let _ = fs::remove_file(store.folder().join(HOME_NOTE));
    Ok(match (job, said) {
        (Job::Repair, Said::Clean) => Outcome::Sound,
        (Job::Repair, _) => Outcome::Hopeless,
        // The kernel's own note about an error stays in Home until a repair, so a check
        // without a finding still leads to one.
        _ => Outcome::Repairable,
    })
}

/// `start` is the present start of the TV.
fn failed(folder: &Path, start: &str) -> Result<Outcome> {
    let note = folder.join(HOME_NOTE);
    match fs::read_to_string(&note) {
        // A power cut can have left an empty one.
        Ok(earlier) if !earlier.is_empty() && earlier != start => return Ok(Outcome::Hopeless),
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    fs::write(&note, start)?;
    fs::File::open(&note)?.sync_all()?;
    fs::File::open(folder)?.sync_all()?;
    Ok(Outcome::Failing)
}

// The bits of its exit status, from the manual of e2fsck.
const REPAIRED: i32 = 1;
const RESTART: i32 = 2;
const DAMAGED: i32 = 4;
const FAILED: i32 = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Said {
    /// Also after it has repaired something.
    Clean,
    Damaged,
    Failed,
}

/// An error if it never ran: wrong options, no such program, or somebody has ended it.
fn said(code: i32) -> Result<Said> {
    match code {
        _ if code & !(REPAIRED | RESTART | DAMAGED | FAILED) != 0 => {
            Err(Error::other("e2fsck didn't run"))
        }
        _ if code & FAILED != 0 => Ok(Said::Failed),
        _ if code & DAMAGED != 0 => Ok(Said::Damaged),
        _ => Ok(Said::Clean),
    }
}

fn e2fsck(system: &Path, how: &str, longest: Option<Duration>) -> Result<i32> {
    let root = std::ffi::CString::new(system.as_os_str().as_bytes())?;
    let mut command = Command::new("/sbin/e2fsck");
    command
        .args(["-f", how, "/mnt/home"])
        .env_clear()
        // There is no list of mounts in the image.
        .env("EXT2FS_NO_MTAB_OK", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: only system calls between fork and exec, with a string made before.
    unsafe {
        command.pre_exec(move || confine(&root));
    }
    let mut child = command.spawn()?;
    let end = longest.map(|longest| Instant::now() + longest);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if end.is_some_and(|end| Instant::now() >= end) {
            child.kill()?;
            child.wait()?;
            return Err(ErrorKind::TimedOut.into());
        }
        sleep(Duration::from_millis(20));
    };
    status
        .code()
        .ok_or_else(|| Error::other("e2fsck was ended"))
}

fn confine(root: &std::ffi::CStr) -> Result<()> {
    let check = |n: i32| {
        if n < 0 {
            Err(Error::last_os_error())
        } else {
            Ok(())
        }
    };
    // SAFETY: system calls about this process only, with one live string.
    unsafe {
        for (what, most) in [
            (libc::RLIMIT_AS, MEMORY),
            (libc::RLIMIT_NOFILE, 32),
            (libc::RLIMIT_CORE, 0),
        ] {
            let limit = libc::rlimit {
                rlim_cur: most,
                rlim_max: most,
            };
            check(libc::setrlimit(what, &limit))?;
        }
        check(libc::chroot(root.as_ptr()))?;
        check(libc::chdir(c"/".as_ptr()))?;
        // Exec gives root only what is left in this set. The first unknown number ends it.
        for capability in 0..64 {
            if libc::prctl(libc::PR_CAPBSET_DROP, capability, 0, 0, 0) != 0 {
                let error = Error::last_os_error();
                if capability == 0 || error.raw_os_error() != Some(libc::EINVAL) {
                    return Err(error);
                }
                break;
            }
        }
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))?;
    }
    policy::protect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::Folder;

    #[test]
    fn a_program_that_never_ran_says_nothing_about_the_files() {
        for (code, meaning) in [
            (0, Said::Clean),
            (REPAIRED | RESTART, Said::Clean),
            (DAMAGED, Said::Damaged),
            (REPAIRED | DAMAGED, Said::Damaged),
            (FAILED, Said::Failed),
            (DAMAGED | FAILED, Said::Failed),
        ] {
            assert_eq!(said(code).unwrap(), meaning, "{code}");
        }
        // Wrong options, ended by a person, and no such program.
        for code in [16, 32, 126, 127, 128] {
            assert!(said(code).is_err(), "{code}");
        }
    }

    #[test]
    fn a_failure_counts_only_after_another_start_of_the_tv() {
        let folder = Folder::new("failed");
        for _ in 0..2 {
            assert_eq!(failed(&folder.0, "one").unwrap(), Outcome::Failing);
        }
        for _ in 0..2 {
            assert_eq!(failed(&folder.0, "two").unwrap(), Outcome::Hopeless);
        }
        fs::write(folder.0.join(HOME_NOTE), "").unwrap();
        assert_eq!(failed(&folder.0, "two").unwrap(), Outcome::Failing);
    }
}
