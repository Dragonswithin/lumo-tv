// SPDX-License-Identifier: GPL-2.0-or-later
//! Ends some work after a chosen number of changes, as a crash would.
//!
//! `cut_after` does the work in a child of this process, which it follows with `ptrace`, and kills it
//! right after one of the `CHANGES`. A test that begins with 0 and goes up by one until the work was done
//! has seen every state that the work can leave behind. The caller only sees files, so what the child has
//! in its memory goes with it.
//!
//! The kernel still writes what it has already taken. So this shows the order of the steps, and not what
//! a card has when the power goes.
use std::fs;
use std::io::{Error, Result};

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
pub fn cut_after(changes: usize, act: impl FnOnce() -> Result<()>) -> bool {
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
