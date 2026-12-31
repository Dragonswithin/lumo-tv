// SPDX-License-Identifier: GPL-2.0-or-later
//! The browser's `ChromiumPlatform`: the object through which it asks the TV for the screen and the
//! sound, hears that it has them, and reads the keys of the page, see `keys`.
//!
//! The browser does not wait for an answer to a question. It gives a file descriptor with
//! `notifier`, this writes a byte to it for each notification, and the browser then fetches the
//! notification with `take`. An app starts only after the resources have been granted.
//!
//! The browser is the only program that runs for a service, so this grants at once. What the TV
//! shows and who has the sound is the base's business, outside.
//!
//! The order of the table is how the browser calls it. A call that nobody has seen yet does nothing.
use crate::cxx::{Object, Table, Text, This, end};
use crate::{keep, keys, say};
use std::collections::VecDeque;
use std::ffi::{c_int, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

/// The browser's numbers for its notifications, as it names them in its log.
const GRANT_FOCUS: i32 = 0;
const GRANT_RESOURCE: i32 = 2;
const FOREGROUND_MODE: i32 = 9;

static WAITING: Mutex<VecDeque<i32>> = Mutex::new(VecDeque::new());
static NOTIFIER: AtomicI32 = AtomicI32::new(-1);

fn post(number: i32) {
    WAITING.lock().unwrap().push_back(number);
    wake();
}

fn wake() {
    let byte = [1u8];
    // SAFETY: the descriptor is the browser's own, which it has given for this.
    unsafe { libc::write(NOTIFIER.load(Relaxed), byte.as_ptr().cast::<c_void>(), 1) };
}

type Yes = unsafe extern "C" fn(This) -> bool;
type Unused = unsafe extern "C" fn(This) -> usize;

#[repr(C)]
struct Platform {
    end: unsafe extern "C" fn(This) -> This,
    free: unsafe extern "C" fn(This),
    start: Yes,
    stop: Unused,
    confirm_start: Yes,
    confirm_name: Yes,
    key_file: unsafe extern "C" fn(This) -> c_int,
    close_key_file: Unused,
    read_key: unsafe extern "C" fn(This, c_int, *mut c_int, *mut c_int) -> bool,
    ask_focus: Yes,
    give_focus: Yes,
    ask_resources: Yes,
    give_resources: Yes,
    switch_source: Yes,
    notifier: unsafe extern "C" fn(This, i32),
    take: unsafe extern "C" fn(This, *mut i32, *mut bool) -> bool,
    enable_ui: Unused,
    confirm_close: Unused,
    language: extern "C" fn(This) -> Text,
    time_zone: extern "C" fn(This) -> Text,
    instance_name: extern "C" fn(This) -> Text,
    spare: [Unused; 12],
}

unsafe extern "C" fn nothing(_: This) -> usize {
    0
}
unsafe extern "C" fn yes(_: This) -> bool {
    true
}
/// A page has closed itself, as with `window.close()`. There is nothing else to go back to, so the
/// browser ends, in the way that writes what a service keeps in it.
unsafe extern "C" fn close(_: This) -> usize {
    // SAFETY: the signal goes to this process, which has a handler for it.
    unsafe { libc::raise(libc::SIGTERM) };
    0
}
/// The browser asks for the screen and the sound of an app that wants to start.
unsafe extern "C" fn grant_resources(_: This) -> bool {
    post(GRANT_RESOURCE);
    true
}
/// Without the second one, the app stays in the background and its page gets no keys.
unsafe extern "C" fn grant_focus(_: This) -> bool {
    post(GRANT_FOCUS);
    post(FOREGROUND_MODE);
    true
}
unsafe extern "C" fn notifier(_: This, file: i32) {
    NOTIFIER.store(file, Relaxed);
}
unsafe extern "C" fn take(_: This, number: *mut i32, has_more: *mut bool) -> bool {
    let (next, left) = {
        let mut waiting = WAITING.lock().unwrap();
        let Some(next) = waiting.pop_front() else {
            return false;
        };
        (next, !waiting.is_empty())
    };
    // The browser can empty the pipe for one call, so it is woken again for the next one.
    if left {
        wake();
    }
    // SAFETY: the browser gives a place for each answer.
    unsafe { (*number, *has_more) = (next, false) };
    true
}
/// The language of the browser's own pages and of `navigator.language`.
extern "C" fn language(_: This) -> Text {
    "en-US".into()
}
/// Empty, and the browser then keeps the time zone of the system.
extern "C" fn empty(_: This) -> Text {
    "".into()
}

static PLATFORM: Table<Platform> = Table {
    offset: 0,
    kind: 0,
    calls: Platform {
        end,
        free: keep,
        start: yes,
        stop: nothing,
        confirm_start: yes,
        confirm_name: grant_resources,
        key_file: keys::open,
        close_key_file: nothing,
        read_key: keys::read,
        ask_focus: grant_focus,
        give_focus: yes,
        ask_resources: grant_resources,
        give_resources: yes,
        switch_source: grant_focus,
        notifier,
        take,
        enable_ui: nothing,
        confirm_close: close,
        language,
        time_zone: empty,
        instance_name: empty,
        spare: [nothing; 12],
    },
};
static THE_PLATFORM: Object<Platform, ()> = Object {
    calls: &PLATFORM.calls,
    data: (),
};

#[unsafe(export_name = "_ZN10chromecast21ChromiumPlatformShlib6CreateEv")]
extern "C" fn create() -> *const c_void {
    say("the browser has its platform");
    (&raw const THE_PLATFORM).cast()
}
