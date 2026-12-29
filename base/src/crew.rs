// SPDX-License-Identifier: GPL-2.0-or-later
//! Work on many pixels that all processors do together.
//!
//! The TV has four processors. One of them alone takes too long to write a large picture
//! into the screen memory, because it waits for every write. `share` hands out the parts of
//! such work: the calling thread and the helpers each take the next one until none is left.
//! A helper that comes late takes no rows from the caller, but still has to answer.
//!
//! The helpers start with the first work and then sleep until there is more. To wake them
//! takes a fifth of the time that new threads take, but still about a tenth of a
//! millisecond. So they are only woken for a large part of the screen.
//!
//! While Chromecast plays a movie, other programs want all four processors, too. A menu
//! needs them for a moment only, but at once. So every thread that draws calls `go_first`.
use crate::{HEIGHT, WIDTH};
use std::io::{Error, Result};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{LazyLock, Mutex, PoisonError, TryLockError};
use std::thread::Builder;

/// One for each processor of the TV, without the one of the caller.
const HELPERS: usize = 3;

/// Small changes to the canvas in ordinary memory are quicker without help.
const LARGE: usize = WIDTH * HEIGHT / 10;

/// The hidden frame is slower to write. Moving the selection in Settings marks about
/// 117,000 to 171,000 pixels there, with missed refreshes during a 4K movie. Start at
/// half the canvas threshold so the helpers take those rows but leave a help fade
/// of up to 80,000 pixels to the caller.
const LARGE_WRITE: usize = LARGE / 2;

/// The place of a thread that draws, where 0 is usual and -20 the very first. If it shares a
/// processor with a usual one, this gives it nine tenths of the time, and it need not wait
/// for the other one to finish its turn. On the TV, 20 of 280 steps of the menu came late over
/// a movie in 1080p at 60 without this, and 7 of 307 with it. The movie lost no picture.
const FIRST: i32 = -10;

/// Let the calling thread go before those of other programs from now on. What it starts
/// later, a thread or a program, gets the usual place.
pub fn go_first() -> Result<()> {
    let policy = libc::SCHED_OTHER | libc::SCHED_RESET_ON_FORK;
    let none: libc::c_int = 0;
    // The C library of the TV has no working function for this.
    // SAFETY: The kernel reads one number during the call. 0 is the calling thread.
    let done = unsafe { libc::syscall(libc::SYS_sched_setscheduler, 0, policy, &raw const none) };
    if done < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: This takes only numbers. In Linux, 0 is the calling thread and not its program.
    match unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, FIRST) } {
        0 => Ok(()),
        _ => Err(Error::last_os_error()),
    }
}

static CREW: LazyLock<Mutex<Crew>> = LazyLock::new(|| Mutex::new(Crew::start()));

/// Call `each` with every one of the parts, which have so many pixels together. If there
/// are many, several threads do that, in any order. Returns when all parts are done.
pub fn share<T>(pixels: usize, parts: impl Iterator<Item = T> + Send, each: impl Fn(T) + Sync) {
    share_if(pixels >= LARGE, parts, each);
}

/// Write disjoint rows to screen memory, where even a partial update can take a refresh.
pub fn write_rows<T>(
    pixels: usize,
    rows: impl Iterator<Item = T> + Send,
    write: impl Fn(T) + Sync,
) {
    share_if(pixels >= LARGE_WRITE, rows, write);
}

fn share_if<T>(many: bool, parts: impl Iterator<Item = T> + Send, each: impl Fn(T) + Sync) {
    if !many {
        return parts.for_each(each);
    }
    match CREW.try_lock() {
        Ok(crew) => crew.share(parts, each),
        Err(TryLockError::Poisoned(crew)) => crew.into_inner().share(parts, each),
        // The helpers are busy with something else.
        Err(TryLockError::WouldBlock) => parts.for_each(each),
    }
}

/// Takes parts until none is left.
type Work = &'static (dyn Fn() + Sync);

struct Crew {
    helpers: Vec<Sender<Work>>,
    /// Each helper answers after each work that it has got.
    answers: Receiver<()>,
}

struct OnDrop<F: Fn()>(F);

impl<F: Fn()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl Crew {
    fn start() -> Self {
        let (answer, answers) = channel();
        let start = |_| {
            let (helper, orders) = channel::<Work>();
            let answer = answer.clone();
            let help = move || {
                // The main thread says so if this is not possible.
                let _ = go_first();
                for work in orders {
                    // Also if the work panics.
                    let _answer = OnDrop(|| _ = answer.send(()));
                    work();
                }
            };
            let thread = Builder::new().name("draw".into()).spawn(help);
            thread.is_ok().then_some(helper)
        };
        let helpers = (0..HELPERS).filter_map(start).collect();
        Self { helpers, answers }
    }

    fn share<T>(&self, parts: impl Iterator<Item = T> + Send, each: impl Fn(T) + Sync) {
        let parts = Mutex::new(parts);
        let next = || parts.lock().unwrap_or_else(PoisonError::into_inner).next();
        let work = || {
            while let Some(part) = next() {
                each(part);
            }
        };
        let order: &(dyn Fn() + Sync) = &work;
        // SAFETY: This only makes the reference look as if it was valid forever. A helper
        // does not use it any more after its answer. `_wait` takes one answer for each order,
        // before `work` and what it borrows can go, also if this thread panics.
        let order = unsafe { std::mem::transmute::<&(dyn Fn() + Sync), Work>(order) };
        let sent = self.helpers.iter().filter(|h| h.send(order).is_ok());
        let sent = sent.count();
        let _wait = OnDrop(|| (0..sent).for_each(|_| _ = self.answers.recv()));
        work();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    #[test]
    fn every_part_is_done_exactly_once() {
        let mut numbers = vec![0; 1000];
        for round in 1..=50 {
            share(LARGE, numbers.iter_mut().enumerate(), |(i, n)| *n += i);
            assert!(numbers.iter().enumerate().all(|(i, n)| *n == i * round));
        }
    }

    #[test]
    fn all_helpers_take_part() {
        let crew = Crew::start();
        for _ in 0..50 {
            // Nobody gets on before everybody has a part.
            let (all, threads) = (Barrier::new(HELPERS + 1), Mutex::new(HashSet::new()));
            crew.share(0..=HELPERS, |_| {
                all.wait();
                threads.lock().unwrap().insert(std::thread::current().id());
            });
            assert_eq!(threads.into_inner().unwrap().len(), HELPERS + 1);
        }
    }

    /// Only a program with the rights of the TV's base may do this. `None` is without them.
    #[test]
    fn what_a_first_thread_starts_has_the_usual_place() {
        // SAFETY: This takes only numbers and answers with one.
        let place = || unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
        let usual = place();
        let places = std::thread::spawn(move || {
            let can = go_first().is_ok();
            can.then(|| (place(), std::thread::spawn(place).join().unwrap()))
        });
        let places = places.join().unwrap();
        assert!(
            places.is_none_or(|places| places == (FIRST, 0)),
            "{places:?}"
        );
        assert_eq!(place(), usual);
    }

    #[test]
    fn shared_work_can_share_its_own_parts() {
        let count = AtomicUsize::new(0);
        share(LARGE, 0..20, |_| {
            share(LARGE, 0..20, |_| _ = count.fetch_add(1, Relaxed));
        });
        assert_eq!(count.into_inner(), 400);
    }

    #[test]
    fn nobody_works_any_more_after_a_panic() {
        let crew = Crew::start();
        let (all, count) = (Barrier::new(HELPERS + 1), AtomicUsize::new(0));
        let caller = std::thread::current().id();
        let shared = catch_unwind(AssertUnwindSafe(|| {
            crew.share(0..=HELPERS, |_| {
                all.wait();
                assert_ne!(std::thread::current().id(), caller, "on purpose");
                std::thread::sleep(std::time::Duration::from_millis(20));
                count.fetch_add(1, Relaxed);
            });
        }));
        assert!(shared.is_err());
        assert_eq!(count.load(Relaxed), HELPERS);
        // The helpers are still there.
        crew.share(0..100, |_| _ = count.fetch_add(1, Relaxed));
        assert_eq!(count.into_inner(), HELPERS + 100);
    }

    #[test]
    fn a_crew_without_helpers_does_everything() {
        let (_, answers) = channel();
        let helpers = Vec::new();
        let count = AtomicUsize::new(0);
        Crew { helpers, answers }.share(0..100, |i| _ = count.fetch_add(i, Relaxed));
        assert_eq!(count.into_inner(), 4950);
    }
}
