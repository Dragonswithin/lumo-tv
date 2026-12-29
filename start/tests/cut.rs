// SPDX-License-Identifier: GPL-2.0-or-later
//! An update of a TV that has nothing but Lumo ends too early, in the world of `support`.
//!
//! One test ends the program after each single call with which it changes a file, a folder, a link or
//! a mount. The others leave less room than a release needs, and less of its archive. After each of
//! these, the TV has to start a whole release, and the next try has to work without something left over.
//!
//! This proves the order of the steps. What the kernel has not yet written when the power goes, and
//! what a card does then, is not in it. `releases` syncs before each link for that.
use lumo_start::releases;
use std::ffi::CString;
use std::fs;
use std::io::{Error, Result};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use support::Tv;

mod support;

/// The calls that change something, on the computer that tests this. A TV has some under other names.
const CHANGES: [libc::c_long; 13] = [
    libc::SYS_openat,
    libc::SYS_write,
    libc::SYS_mkdir,
    libc::SYS_mkdirat,
    libc::SYS_rename,
    libc::SYS_symlink,
    libc::SYS_symlinkat,
    libc::SYS_unlink,
    libc::SYS_unlinkat,
    libc::SYS_rmdir,
    libc::SYS_chmod,
    libc::SYS_fchmod,
    libc::SYS_mount,
];

fn ptrace(what: libc::c_uint, child: libc::pid_t, data: usize) {
    // SAFETY: None of the requests here writes to this process.
    let done = unsafe { libc::ptrace(what, child, 0_usize, data) };
    assert_ne!(done, -1, "{}", Error::last_os_error());
}

/// The number of the call that this process is in.
fn call(child: libc::pid_t) -> libc::c_long {
    let text = fs::read_to_string(format!("/proc/{child}/syscall")).unwrap();
    text.split(' ').next().unwrap().parse().unwrap_or(-1)
}

/// Do something in a process of its own and end that after so many changes. The answer is whether it
/// was done before.
fn cut_after(changes: usize, act: impl FnOnce() -> Result<()>) -> bool {
    // SAFETY: Only this thread goes on in the child, which ends without a return from here. The C
    // library keeps its memory usable there.
    let child = unsafe { libc::fork() };
    if child == 0 {
        // SAFETY: These calls have no conditions.
        unsafe {
            libc::ptrace(libc::PTRACE_TRACEME, 0, 0_usize, 0_usize);
            libc::raise(libc::SIGSTOP);
            let code = i32::from(act().is_err());
            libc::_exit(code);
        }
    }
    assert!(child > 0);
    let mut status = 0;
    let mut wait = || {
        // SAFETY: The status is a number of this function.
        assert_eq!(unsafe { libc::waitpid(child, &mut status, 0) }, child);
        status
    };
    assert!(libc::WIFSTOPPED(wait()));
    let options = libc::PTRACE_O_EXITKILL | libc::PTRACE_O_TRACESYSGOOD;
    ptrace(libc::PTRACE_SETOPTIONS, child, options as usize);
    let (mut seen, mut is_inside) = (0, false);
    loop {
        ptrace(libc::PTRACE_SYSCALL, child, 0);
        let status = wait();
        if libc::WIFEXITED(status) {
            assert_eq!(libc::WEXITSTATUS(status), 0, "it failed without a cut");
            return true;
        }
        assert!(libc::WIFSTOPPED(status));
        if libc::WSTOPSIG(status) != libc::SIGTRAP | 0x80 {
            continue;
        }
        // One stop before each call and one after it.
        is_inside = !is_inside;
        if is_inside || !CHANGES.contains(&call(child)) {
            continue;
        }
        seen += 1;
        if seen > changes {
            // SAFETY: This is the child from above, which still waits.
            unsafe { libc::kill(child, libc::SIGKILL) };
            assert!(libc::WIFSIGNALED(wait()));
            return false;
        }
    }
}

/// What the start of the TV does with a partition that was open for writing.
fn close(system: &Path) {
    let mut mount = Command::new("mount");
    mount.args(["--options-source", "disable", "-o", "remount,ro"]);
    assert!(mount.arg(system).status().unwrap().success());
}

/// The room on the partition in pages: what is used, and all of it.
fn pages(system: &Path) -> [u64; 2] {
    let path = CString::new(system.as_os_str().as_bytes()).unwrap();
    // SAFETY: Zero is a value of each of its numbers, and the path ends with a zero.
    let mut about: libc::statvfs = unsafe { std::mem::zeroed() };
    assert_eq!(unsafe { libc::statvfs(path.as_ptr(), &mut about) }, 0);
    [about.f_blocks - about.f_bfree, about.f_blocks]
}

fn limit(system: &Path, pages: u64) {
    let size = format!("remount,ro,size={}", pages * 4096);
    let mut mount = Command::new("mount");
    mount.args(["--options-source", "disable", "-o", &size]);
    assert!(mount.arg(system).status().unwrap().success());
}

/// A TV with the first release, that one's folder and the archive of another one.
fn updated(tv: &Tv) -> (PathBuf, Vec<u8>) {
    let one = tv.archive("1", "A");
    releases::replace(&tv.system, &one).unwrap();
    let name = format!("lumo/r-{}", releases::version_in(&one).unwrap());
    (tv.system.join(name), tv.archive("2", "A"))
}

#[test]
fn an_update_can_end_after_every_step() {
    let Some(tv) = support::inside("an_update_can_end_after_every_step") else {
        return;
    };
    let (running, two) = updated(&tv);
    let mut steps = 0;
    let mut seen = [0; 2];
    while !tv
        .below(|system| {
            let done = cut_after(steps, || releases::offer(system, &two, &running).map(drop));
            close(system);
            Ok(done)
        })
        .unwrap()
    {
        // The new one starts at most once, and only as a whole.
        let first = tv.start().unwrap();
        assert!(
            ["1", "2"].contains(&first.as_str()),
            "{first} after {steps}"
        );
        seen[usize::from(first == "2")] += 1;
        assert_eq!(tv.start().unwrap(), "1", "after {steps}");
        steps += 1;
    }
    // A release has more than thirty files and folders. The link comes after all of them.
    assert!(
        steps > 60 && seen[0] > 60 && seen[1] > 0,
        "{steps}: {seen:?}"
    );
    // All the tries together have left nothing.
    assert_eq!(
        tv.folder().split(' ').count(),
        "current next r-1 r-2 ".split(' ').count()
    );
    assert_eq!(tv.start().unwrap(), "2");
}

#[test]
fn a_decision_can_end_after_every_step() {
    let Some(tv) = support::inside("a_decision_can_end_after_every_step") else {
        return;
    };
    let (_, two) = updated(&tv);
    let one = tv.archive("1", "A");
    let name = format!("lumo/r-{}", releases::version_in(&two).unwrap());
    let new = tv.system.join(name);
    let mut steps = 0;
    loop {
        // Back to a TV that tries the second release.
        let running = tv
            .below(|system| {
                let running = releases::replace(system, &one)?;
                releases::offer(system, &two, &running).map(|_| running)
            })
            .unwrap();
        assert_eq!(tv.start().unwrap(), "2");
        let done = tv
            .below(|system| {
                let done = cut_after(steps, || releases::settle(system, &new));
                close(system);
                Ok(done)
            })
            .unwrap();
        // Whichever it is, it stays.
        let first = tv.start().unwrap();
        assert!(
            ["1", "2"].contains(&first.as_str()),
            "{first} after {steps}"
        );
        assert_eq!(tv.start().unwrap(), first, "after {steps}");
        if done {
            assert_eq!(first, "2");
            break;
        }
        // Whoever decides again gets what they want.
        tv.below(|system| releases::settle(system, &new)).unwrap();
        assert_eq!(tv.start().unwrap(), "2", "after {steps}");
        assert!(!running.exists(), "after {steps}");
        steps += 1;
    }
    assert!(steps > 10, "{steps}");
}

#[test]
fn an_update_without_enough_room_or_archive_changes_nothing() {
    let Some(tv) = support::inside("an_update_without_enough_room_or_archive_changes_nothing")
    else {
        return;
    };
    let (running, two) = updated(&tv);
    let before = tv.folder();
    tv.below(|system| {
        let [used, all] = pages(system);
        let mut free = 0;
        limit(system, used);
        while releases::offer(system, &two, &running).is_err() {
            assert_eq!(tv.folder(), before, "with {free} free pages");
            assert_eq!(pages(system)[0], used, "with {free} free pages");
            free += 1;
            limit(system, used + free);
        }
        assert!(free > 10 && pages(system)[1] < all, "{free}");
        releases::settle(system, &running)?;
        assert_eq!(tv.folder(), before);
        // A drive that somebody has pulled out, or a file that was not copied to its end. The
        // archive ends with blocks of zeros, and without the last of these it is still whole.
        for part in (0..two.len()).step_by(512) {
            let end = two[part..].iter().all(|byte| *byte == 0);
            let offered = releases::offer(system, &two[..part], &running);
            assert!(offered.is_err() || end, "{part} of {}", two.len());
            if offered.is_ok() {
                releases::settle(system, &running)?;
            }
            assert_eq!(tv.folder(), before, "{part} of {}", two.len());
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(tv.start().unwrap(), "1");
}
