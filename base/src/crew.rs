// SPDX-License-Identifier: GPL-2.0-or-later
//! Work on many pixels that all processors do together.
//!
//! The TV has four processors. One of them alone takes too long to write a large picture
//! into the screen memory, because it waits for every write. `share` hands out the parts of
//! such work: the calling thread and the helpers each take the next one until none is left.
//! So a helper that comes late costs no time, and without any the caller does everything.
//!
//! The helpers start with the first work and then sleep until there is more. To wake them
//! takes a fifth of the time that new threads take, but still about a tenth of a
//! millisecond. So they are only woken for a large part of the screen.
use crate::{HEIGHT, WIDTH};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{LazyLock, Mutex, PoisonError, TryLockError};
use std::thread::Builder;

/// One for each processor of the TV, without the one of the caller.
const HELPERS: usize = 3;

/// Less than this many pixels, like a step in the menu, is done in time without help.
const LARGE: usize = WIDTH * HEIGHT / 10;

static CREW: LazyLock<Mutex<Crew>> = LazyLock::new(|| Mutex::new(Crew::start()));

/// Call `each` with every one of the parts, which have so many pixels together. If there
/// are many, several threads do that, in any order. Returns when all parts are done.
pub fn share<T>(pixels: usize, parts: impl Iterator<Item = T> + Send, each: impl Fn(T) + Sync) {
    if pixels < LARGE {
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
