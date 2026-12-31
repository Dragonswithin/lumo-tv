// SPDX-License-Identifier: GPL-2.0-or-later
//! How `decryptor` holds the older browser back, so that not more packets wait than it should.
//!
//! That browser (Chrome 72, `streaming/media`) decrypts ahead as fast as the network delivers. A
//! decryptor can answer a packet with `PENDING`; the browser then brings no further one until the
//! delegate's `can_go_on` (`OnPushBufferForDecryptComplete` in
//! chromecast/public/media/media_pipeline_backend.h, and `BackendDecryptor` in the pipeline).
//!
//! The decoder's push makes the room, and the browser must not be called back from inside it. So the
//! call goes through the task runner that came with the decryptor. That runner keeps a task also after
//! its decryptor is gone, so a task carries only a number: a freed decryptor is not in the list any
//! more, and nothing is called. All of this is on the browser's media thread.
//!
//! The receiver (Chrome 84) brings one packet at a time and is never held back.
use super::waiting::ENOUGH;
use super::{Runner, SUCCESS, Task};
use crate::cxx::{Object, Table, This, end, free, make};
use crate::say;
use std::cell::RefCell;

/// A decryptor that waits for room.
struct Held {
    owner: u32,
    delegate: This,
    runner: *const Runner,
    /// The task that lets it go on is on its way.
    is_posted: bool,
}

thread_local! {
    static HELD: RefCell<Vec<Held>> = const { RefCell::new(Vec::new()) };
}

static TASK: Table<Task> = Table {
    offset: 0,
    kind: 0,
    calls: Task {
        end,
        free: free::<Task, u32>,
        run,
    },
};

/// The decryptor `owner` has answered `PENDING` and waits.
pub(super) fn hold(owner: u32, delegate: This, runner: *const Runner) {
    HELD.with_borrow_mut(|held| {
        held.push(Held {
            owner,
            delegate,
            runner,
            is_posted: false,
        });
    });
}

/// Whether this decryptor waits.
pub(super) fn is_held(owner: u32) -> bool {
    HELD.with_borrow(|held| held.iter().any(|one| one.owner == owner))
}

/// So many packets wait now. With fewer than `ENOUGH`, whoever waits can go on.
pub(super) fn room(waiting: usize) {
    if waiting >= ENOUGH {
        return;
    }
    let due: Vec<(u32, *const Runner)> = HELD.with_borrow_mut(|held| {
        let due = held.iter_mut().filter(|one| !one.is_posted);
        due.map(|one| {
            one.is_posted = true;
            (one.owner, one.runner)
        })
        .collect()
    });
    for (owner, runner) in due {
        let task = make(&TASK.calls, owner);
        // SAFETY: the decryptor is in the list, so it is alive and its runner is too. PostTask takes
        // the task. A delay other than none keeps it from running inside of this call.
        let posted = unsafe {
            let calls = &**runner.cast::<*const Runner>();
            (calls.post)(runner.cast_mut().cast(), task, 1)
        };
        if !posted {
            say("the browser does not take the task that lets its sound go on");
        }
    }
}

/// The decryptor `owner` is gone, and nobody may call it any more.
pub(super) fn forget(owner: u32) {
    HELD.with_borrow_mut(|held| held.retain(|one| one.owner != owner));
}

unsafe extern "C" fn run(this: This) {
    // SAFETY: the task runner calls this on the object of `room`.
    let owner = unsafe { (*this.cast::<Object<Task, u32>>()).data };
    let delegate = HELD.with_borrow_mut(|held| {
        let at = held.iter().position(|one| one.owner == owner)?;
        Some(held.swap_remove(at).delegate)
    });
    if let Some(delegate) = delegate {
        // SAFETY: the decryptor is alive, so its delegate is, and nothing here is borrowed.
        unsafe {
            let calls = &**delegate.cast::<*const super::decryptor::Delegate>();
            (calls.can_go_on)(delegate, SUCCESS);
        }
    }
}
