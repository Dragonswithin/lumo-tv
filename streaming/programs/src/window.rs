// SPDX-License-Identifier: GPL-2.0-or-later
//! The window that a program opens itself, and the events that it reads there.
//!
//! A program opens a window over the whole screen, but never draws in it: it only wants its number and
//! a buffer with its events. The graphics chip's library opens another one for the pictures. Both get
//! the one of `directfb`, and `WINDOW_MORE` has what only the program asks of it.
//!
//! The buffer holds the keys of `keys`. FusionDale, through which the maker's programs sent each other
//! messages, is an object that can only be held and let go: nobody here sends one.
use crate::cxx::This;
use crate::directfb::{Call, Thing, fine, object, thing};
use crate::keys::{self, Event};
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// The number of the program's window. Any but 0 will do, because there is no other.
pub const NUMBER: u32 = 1;

pub const WINDOW_MORE: &[(usize, Call)] = &[
    (0x10, Call { two: get_number }),
    (
        0x2c,
        Call {
            give_first: get_buffer,
        },
    ),
    // There is one buffer and one window, so both are in their places already.
    (0x30, Call { one: fine }), // AttachEventBuffer
    (0x80, Call { one: fine }), // RaiseToTop
    (0x84, Call { one: fine }), // LowerToBottom
    (0x98, Call { one: fine }), // RequestFocus
];
static BUFFER: Thing<16> = thing(&[
    (0x10, Call { one: empty }), // Reset
    (0x14, Call { one: wait }),
    (0x18, Call { wait: wait_for }),
    (0x1c, Call { two: take }),
    (0x24, Call { one: has }),
    (0x2c, Call { one: wake }),
]);
static DALE: Thing<16> = thing(&[]);

/// Of DirectFB's answers.
const OK: i32 = 0;
const EMPTY: i32 = 0xd;
const TIME_IS_OVER: i32 = 0x12;
const INTERRUPTED: i32 = 0x18;

const LOOK: Duration = Duration::from_millis(100);

struct Waiting {
    events: VecDeque<Event>,
    /// Another thread of the program wants the one that waits to go on.
    woken: bool,
}
static WAITING: Mutex<Waiting> = Mutex::new(Waiting {
    events: VecDeque::new(),
    woken: false,
});
static CHANGED: Condvar = Condvar::new();

pub fn post(event: Event) {
    WAITING.lock().unwrap().events.push_back(event);
    CHANGED.notify_all();
}

unsafe extern "C" fn get_number(_: This, out: *mut u32) -> i32 {
    // SAFETY: here and below, the program gives a place for each answer.
    unsafe { *out = NUMBER };
    OK
}
unsafe extern "C" fn get_buffer(_: This, out: *mut This) -> i32 {
    keys::listen();
    unsafe { *out = object(&BUFFER) };
    OK
}
unsafe extern "C" fn empty(_: This) -> i32 {
    WAITING.lock().unwrap().events.clear();
    OK
}
fn wait_until(end: Option<Instant>) -> i32 {
    let mut waiting = WAITING.lock().unwrap();
    loop {
        if std::mem::take(&mut waiting.woken) {
            return INTERRUPTED;
        }
        if !waiting.events.is_empty() {
            return OK;
        }
        waiting = match end.map(|end| end.saturating_duration_since(Instant::now())) {
            Some(Duration::ZERO) => return TIME_IS_OVER,
            Some(left) => CHANGED.wait_timeout(waiting, left).unwrap().0,
            None => CHANGED.wait(waiting).unwrap(),
        };
    }
}
unsafe extern "C" fn wait(_: This) -> i32 {
    wait_until(None)
}
/// A program looks at its own state between two waits, and is told nothing when that changes. Cobalt
/// wants to look ten times a second, but gives microseconds in the place of the milliseconds. So one
/// wait ends after `LOOK` at the latest: a program that wants to wait longer waits again.
unsafe extern "C" fn wait_for(_: This, seconds: u32, milliseconds: u32) -> i32 {
    let time = Duration::from_secs(seconds.into()) + Duration::from_millis(milliseconds.into());
    wait_until(Some(Instant::now() + time.min(LOOK)))
}
unsafe extern "C" fn take(_: This, out: *mut u32) -> i32 {
    let Some(event) = WAITING.lock().unwrap().events.pop_front() else {
        return EMPTY;
    };
    unsafe { out.cast::<Event>().write_unaligned(event) };
    OK
}
unsafe extern "C" fn has(_: This) -> i32 {
    if WAITING.lock().unwrap().events.is_empty() {
        EMPTY
    } else {
        OK
    }
}
unsafe extern "C" fn wake(_: This) -> i32 {
    WAITING.lock().unwrap().woken = true;
    CHANGED.notify_all();
    OK
}

#[unsafe(no_mangle)]
extern "C" fn FusionDaleInit(_: This, _: This) -> i32 {
    OK
}
#[unsafe(no_mangle)]
unsafe extern "C" fn FusionDaleCreate(out: *mut This) -> i32 {
    unsafe { *out = object(&DALE) };
    OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_ends_with_an_event_a_wake_or_the_time() {
        let this = std::ptr::null_mut();
        let mut out = [0u32; 20];
        // SAFETY: the functions use nothing of their object, and the event has 20 words.
        unsafe {
            assert_eq!(wait_for(this, 0, 5), TIME_IS_OVER);
            assert_eq!(take(this, out.as_mut_ptr()), EMPTY);
            post(Event::default());
            assert_eq!(wait_for(this, 0, 5), OK);
            assert_eq!(has(this), OK);
            assert_eq!(take(this, out.as_mut_ptr()), OK);
            assert_eq!(has(this), EMPTY);
            wake(this);
            assert_eq!(wait(this), INTERRUPTED);
            assert_eq!(wait_for(this, 0, 5), TIME_IS_OVER, "one wake, one wait");
            let start = Instant::now();
            assert_eq!(wait_for(this, 0, 100_000), TIME_IS_OVER);
            assert!(start.elapsed() < Duration::from_secs(10), "microseconds");
        }
    }
}
