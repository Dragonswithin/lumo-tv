// SPDX-License-Identifier: GPL-2.0-or-later
//! Which threads get a processor first and last while a film from Cast plays: those that hand the film
//! on go before all others, and those that draw the receiver's page go after them.
//!
//! Every picture passes about eight threads of three programs, one after the other, and the receiver
//! only asks for the next one when this one has left it. While it loads the start of a film as fast
//! as the net can, the four processors of the TV are all in use. If each of those threads then waits
//! for its turn, a film in 4K at 60 pictures per second comes too late. So they go first. All of them
//! together need less than two processors.
//!
//! Just then the page shows the title over the film for some seconds, and to draw that takes more than
//! one processor of an M60-D1. It can wait, so its threads get what the film leaves. Without a film
//! that is everything.
//!
//! The first ones also keep away from the first processor. It gets all interrupts of the TV, 2500 per
//! second from the network alone while a film loads, and does the work for those packets right there.
//! That takes half of its time, and the kernel counts it as time of the thread that it interrupts.
//!
//! `lumo-base` puts its thread for the chips there and `lumo-cast` its player. The receiver has no
//! rights to do so. `lumo-cast` allows it this one step with `allow`, and the Cast library puts each
//! of the receiver's threads in its place with `find_place`.
use std::io::{Error, Result};

/// The "nice" of these threads, where everything else on the TV has 0 or more. When two want the same
/// processor, the kernel gives such a thread three times as much of it, and lets it in as soon as it
/// has something to do. That is enough: in the emulator a film then came as fast with four other
/// programs that never pause as without them. Those still go on, and so does Lumo's menu.
const NICE: libc::c_int = -5;

/// The "nice" of the threads that draw. Next to one of the film's threads such a thread gets a
/// twentieth of a processor, and next to a usual one an eighth. The receiver has its own threads with
/// 10 for work without haste. This number is different, so that `go_along` never takes one of those
/// for ours.
const LAST: libc::c_int = 9;

/// The receiver's threads (Chrome 84), by the letters of their names that the kernel keeps: the one
/// with our library, the one that takes the film apart, and those that carry messages between the
/// receiver's processes.
const HAND_ON: [&[u8]; 4] = [
    b"CastMediaThread",
    b"Media",
    b"Chrome_IOThread",
    b"Chrome_ChildIOT",
];

/// Those that draw the page: they paint its parts, put them together and give them to the graphics
/// chip. The page's own program also runs the film in many pages, so its thread keeps the usual place.
const DRAW: [&[u8]; 5] = [
    b"Compositor",
    b"CompositorTileW",
    b"VizCompositorTh",
    b"Chrome_InProcGp",
    b"GpuMemoryThread",
];

/// The one that gets the interrupts.
const FIRST: usize = 0;

/// Have the calling thread go first. The threads that it starts from now on do the same, until they
/// say `go_along`.
pub fn go_first() -> Result<()> {
    // SAFETY: this only gives the scheduler a number. 0 is the calling thread.
    result(unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, NICE) })?;
    // SAFETY: a set of processors is only bits, and FIRST is one of them.
    use_processors(|set| unsafe { libc::CPU_CLR(FIRST, set) })
}

/// Have the calling thread wait like the others again, if the one that started it goes first or last.
/// The receiver gives some of its new threads the usual number by itself, but not all processors.
pub fn go_along() -> Result<()> {
    // SAFETY: this only asks for the number.
    let nice = unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
    if nice < 0 || nice == LAST {
        // SAFETY: as in `go_first`.
        result(unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 0) })?;
    }
    // SAFETY: as in `go_first`.
    use_processors(|set| unsafe { libc::CPU_SET(FIRST, set) })
}

/// Have the calling thread wait for all others, on every processor.
fn go_last() -> Result<()> {
    // SAFETY: as in `go_first`. Nobody needs a right for this.
    result(unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, LAST) })?;
    // SAFETY: as in `go_first`.
    use_processors(|set| unsafe { libc::CPU_SET(FIRST, set) })
}

/// Give the calling thread, one of the receiver's with this name, its place. A new thread has the one
/// of the thread that started it, so each of them needs a word.
pub fn find_place(name: &[u8]) -> Result<()> {
    /// Without the 0 at the end.
    const KEPT: usize = 15;
    let name = &name[..name.len().min(KEPT)];
    if HAND_ON.contains(&name) {
        go_first()
    } else if DRAW.contains(&name) {
        go_last()
    } else {
        go_along()
    }
}

/// Change the processors on which the calling thread may run. A computer with only one keeps it.
fn use_processors(change: impl FnOnce(&mut libc::cpu_set_t)) -> Result<()> {
    // SAFETY: a set of processors is only bits. The kernel fills one and reads one, of that size.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        let size = size_of_val(&set);
        result(libc::sched_getaffinity(0, size, &raw mut set))?;
        let before = set;
        change(&mut set);
        if libc::CPU_COUNT(&set) == 0 || libc::CPU_EQUAL(&set, &before) {
            return Ok(());
        }
        result(libc::sched_setaffinity(0, size, &raw const set))
    }
}

/// Let this program, and all that it starts, use `go_first` without any rights. Only root can say so.
pub fn allow() -> Result<()> {
    // The kernel counts this limit down from 20, so that it is never negative.
    let most = (20 - NICE) as libc::rlim_t;
    let limit = libc::rlimit {
        rlim_cur: most,
        rlim_max: most,
    };
    // SAFETY: the kernel reads one complete rlimit.
    result(unsafe { libc::setrlimit(libc::RLIMIT_NICE, &raw const limit) })
}

fn result(answer: libc::c_int) -> Result<()> {
    match answer {
        0 => Ok(()),
        _ => Err(Error::last_os_error()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_leaves_the_first_processor_and_comes_back() {
        let processors = || {
            // SAFETY: as in `use_processors`.
            unsafe {
                let mut set: libc::cpu_set_t = std::mem::zeroed();
                result(libc::sched_getaffinity(0, size_of_val(&set), &raw mut set)).unwrap();
                (libc::CPU_COUNT(&set), libc::CPU_ISSET(FIRST, &set))
            }
        };
        // SAFETY: a set of processors is only bits.
        use_processors(|set| unsafe { libc::CPU_SET(FIRST, set) }).unwrap();
        let (all, _) = processors();
        // SAFETY: as above.
        use_processors(|set| unsafe { libc::CPU_CLR(FIRST, set) }).unwrap();
        assert_eq!(
            processors(),
            if all > 1 { (all - 1, false) } else { (1, true) }
        );
        // Also with the usual number, which this thread has all the time.
        go_along().unwrap();
        assert_eq!(processors(), (all, true));
    }

    /// The "nice" of a new thread with these names, one after the other.
    fn places(names: &'static [&'static str]) -> Vec<libc::c_int> {
        let follow = |name: &&str| {
            // Only root and those that `allow` was for can go up again.
            let _ = find_place(name.as_bytes());
            // SAFETY: only a question.
            unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) }
        };
        let thread = std::thread::spawn(move || names.iter().map(follow).collect());
        thread.join().unwrap()
    }

    #[test]
    fn what_draws_the_page_goes_last_and_nothing_else_does() {
        for name in [
            "Compositor",
            "CompositorTileWorker1",
            "VizCompositorThread",
            "Chrome_InProcGpuThread",
            "GpuMemoryThread",
        ] {
            assert_eq!(places(Vec::leak(vec![name])), [LAST], "{name}");
        }
        for name in ["", "CrRendererMain", "MediaLog", "ThreadPoolForeg"] {
            assert_ne!(places(Vec::leak(vec![name])), [LAST], "{name}");
        }
    }

    #[test]
    fn the_threads_of_a_film_are_known_by_the_start_of_their_names() {
        // Without the right to do so they stay where they are, and say it.
        let first = places(&["Media"])[0];
        for name in ["CastMediaThread", "Chrome_IOThread", "Chrome_ChildIOThread"] {
            assert_eq!(places(Vec::leak(vec![name])), [first], "{name}");
            assert!(HAND_ON.contains(&&name.as_bytes()[..15]), "{name}");
        }
    }

    #[test]
    fn a_thread_of_the_receiver_for_work_without_haste_keeps_its_place() {
        let nice = std::thread::spawn(|| {
            // SAFETY: only numbers.
            unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) };
            find_place(b"ThreadPoolBackgroundWorker").unwrap();
            // SAFETY: as above.
            unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) }
        });
        assert_eq!(nice.join().unwrap(), 10);
    }
}
