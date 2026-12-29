// SPDX-License-Identifier: GPL-2.0-or-later
//! Gives each thread of the receiver its place at the processors: those that hand a film on go first
//! and those that draw the page last, see `lumo_line::cast::priority`. The thread that reads from the
//! network has its own rule in `pieces`.
//!
//! A new thread of the receiver tells the kernel its name before it begins to work, with `prctl`. The
//! receiver names this library before the C library, so that call comes here first, in each of its
//! processes. Every other use of `prctl` only goes on to the kernel.
use crate::{pieces, say};
use lumo_line::cast::priority;
use std::ffi::{c_char, c_int, c_ulong};
use std::slice;

/// The kernel reads so many letters of a name at most.
const LETTERS: usize = 15;

#[unsafe(no_mangle)]
unsafe extern "C" fn prctl(what: c_int, a: c_ulong, b: c_ulong, c: c_ulong, d: c_ulong) -> c_int {
    // SAFETY: the caller answers for its own question to the kernel.
    let answer = unsafe { libc::syscall(libc::SYS_prctl, what, a, b, c, d) } as c_int;
    if what == libc::PR_SET_NAME && answer == 0 {
        let name = a as *const c_char;
        // SAFETY: the kernel has just read the same letters.
        let name = unsafe { slice::from_raw_parts(name.cast(), libc::strnlen(name, LETTERS)) };
        place(name);
        pieces::named(name);
    }
    answer
}

fn place(name: &[u8]) {
    if let Err(error) = priority::find_place(name) {
        let name = String::from_utf8_lossy(name);
        say(&format!("the thread {name} keeps its place: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    /// The "nice" that a thread has after it gave itself this name, and the name that the kernel has.
    fn named(name: &'static std::ffi::CStr) -> (c_int, String) {
        let thread = thread::spawn(move || {
            // SAFETY: the name ends with a 0, and the second call only asks for a number.
            let (answer, nice) = unsafe {
                let answer = prctl(libc::PR_SET_NAME, name.as_ptr() as c_ulong, 0, 0, 0);
                (answer, libc::getpriority(libc::PRIO_PROCESS, 0))
            };
            assert_eq!(answer, 0);
            let kept = std::fs::read_to_string("/proc/thread-self/comm").unwrap();
            (nice, kept)
        });
        thread.join().unwrap()
    }

    #[test]
    fn a_thread_gets_its_name_and_its_place() {
        // The place that such a thread gets back is 0, also when a service of this PC lets the tests
        // go first.
        // SAFETY: only a question.
        let usual = unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) }.max(0);
        assert_eq!(named(c"CacheThread"), (usual, "CacheThread\n".into()));
        // Tests that run far behind other work already have a later place than the one for drawing.
        let drawing = named(c"Compositor").0;
        assert!(drawing > usual || usual >= 9, "{drawing} after {usual}");
        let (nice, kept) = named(c"Chrome_ChildIOThread");
        assert_eq!(kept, "Chrome_ChildIOT\n");
        // Without the word of root, or a system that allows it anyway, it stays where it was.
        assert!(nice < 0 || nice == usual, "{nice}");
    }
}
