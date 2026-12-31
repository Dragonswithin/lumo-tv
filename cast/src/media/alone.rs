// SPDX-License-Identifier: GPL-2.0-or-later
//! One thread at a time in this library.
//!
//! `alone` is held during each call from the browser, but not while this library calls a delegate:
//! another thread may push the next buffer then. Everything in `media` belongs to one thread at a time,
//! also the counts of `Rc`, so the last reference to something has to go under it as well.
//!
//! The receiver has one thread for all these calls, so there it is nothing. Chrome 72 has three. The
//! same thread can enter twice: a task runner that has ended frees a new task on the spot.
#[cfg(not(chrome_72))]
pub(super) use crate::cxx::free;
#[cfg(chrome_72)]
use crate::cxx::{self, This};
#[cfg(chrome_72)]
use std::{
    cell::Cell,
    sync::{Mutex, MutexGuard, PoisonError},
};

pub(super) struct Alone {
    #[cfg(chrome_72)]
    first: Option<MutexGuard<'static, ()>>,
}

impl Alone {
    pub(super) fn leave(self) {}
}

#[cfg(not(chrome_72))]
pub(super) fn alone() -> Alone {
    Alone {}
}

#[cfg(chrome_72)]
thread_local! {
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

#[cfg(chrome_72)]
pub(super) fn alone() -> Alone {
    static ONE: Mutex<()> = Mutex::new(());
    let is_first = !INSIDE.replace(true);
    Alone {
        first: is_first.then(|| ONE.lock().unwrap_or_else(PoisonError::into_inner)),
    }
}

#[cfg(chrome_72)]
impl Drop for Alone {
    fn drop(&mut self) {
        // The lock itself opens after this.
        INSIDE.set(self.first.is_none());
    }
}

/// The browser frees an object of this library.
#[cfg(chrome_72)]
pub(super) unsafe extern "C" fn free<T: 'static, D>(this: This) {
    let _alone = alone();
    // SAFETY: the caller keeps the contract of that function, which is the one of this.
    unsafe { cxx::free::<T, D>(this) };
}
