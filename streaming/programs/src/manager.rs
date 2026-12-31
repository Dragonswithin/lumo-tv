// SPDX-License-Identifier: GPL-2.0-or-later
//! The app manager as a program sees it, `libam.so`: whether it is in front, and whether it has the
//! screen and the sound.
//!
//! The program asks with the functions here, none of which waits. The answer comes later, as a call
//! of a function that the program itself exports (`On_AM_...`). Those calls are made one after the
//! other by a thread of this file, because a program that is called while it asks would wait for
//! itself.
//!
//! A program has the screen from its start to its end, so this grants at once. What the TV shows and
//! who has the sound is the base's business, outside. A program that wants to go to the background is
//! told to end instead: the TV has not enough memory to keep one there, and what a person watched is
//! kept by the service.
use crate::{DONE, say};
use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

/// The numbers of the states, as far as Lumo uses them.
const IN_FRONT: i32 = 1;
const ENDED: i32 = 4;

enum Notice {
    State(i32),
    /// The parts of the TV by their bits, and whether the program has them.
    Parts(i32, bool),
}

/// Ask for the program's end. The launcher does so through `keys`.
pub fn end() {
    tell(Notice::State(ENDED));
}

fn tell(notice: Notice) {
    static TELLER: OnceLock<Sender<Notice>> = OnceLock::new();
    let teller = TELLER.get_or_init(|| {
        let (teller, notices) = channel();
        std::thread::spawn(move || notices.iter().for_each(deliver));
        teller
    });
    // The other side never ends.
    let _ = teller.send(notice);
}

/// A function of the program itself.
fn of_program(name: &CStr) -> Option<*mut c_void> {
    // SAFETY: the name ends with a 0.
    let place = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    (!place.is_null()).then_some(place)
}

fn deliver(notice: Notice) {
    match notice {
        Notice::State(state) => {
            say(&format!("state {state}"));
            if let Some(place) = of_program(c"On_AM_RequestState") {
                // SAFETY: the program exports this function for its app manager, with one number.
                unsafe {
                    std::mem::transmute::<*mut c_void, extern "C" fn(i32)>(place)(state);
                }
            }
        }
        Notice::Parts(parts, has) => {
            say(&format!("parts {parts:#x}: {has}"));
            // The program reads the third word, which is 1 if it has them.
            let status = [0, parts, i32::from(has), 0, 0, 0, 0, 0];
            if let Some(place) = of_program(c"On_AM_ResChange") {
                // SAFETY: as above, with the address of the words, which it only reads.
                unsafe {
                    std::mem::transmute::<*mut c_void, extern "C" fn(*const i32)>(place)(
                        status.as_ptr(),
                    );
                }
            }
        }
    }
}

/// The program has a window by now. There is only one, so its number does not matter.
#[unsafe(no_mangle)]
extern "C" fn AmApp_Init(_window: i32) -> i32 {
    DONE
}
#[unsafe(no_mangle)]
extern "C" fn AmApp_InitNeededResource(_wishes: *const i32) -> i32 {
    DONE
}
#[unsafe(no_mangle)]
extern "C" fn AmApp_SetKeyWindow(_window: i32) -> i32 {
    DONE
}
#[unsafe(no_mangle)]
extern "C" fn AmApp_QueryActivityState() -> i32 {
    tell(Notice::State(IN_FRONT));
    DONE
}
#[unsafe(no_mangle)]
extern "C" fn AmApp_RequestActivityState(_name: *const c_char, state: i32, _word: i32) -> i32 {
    tell(Notice::State(if state == IN_FRONT {
        IN_FRONT
    } else {
        ENDED
    }));
    DONE
}
#[unsafe(no_mangle)]
extern "C" fn AmApp_ConfirmActivityState(_state: i32) -> i32 {
    DONE
}
#[unsafe(no_mangle)]
extern "C" fn AmApp_ConfirmPowerState(_state: i32) -> i32 {
    DONE
}
#[unsafe(no_mangle)]
extern "C" fn AmApp_RequestRes(parts: i32) -> i32 {
    tell(Notice::Parts(parts, true));
    DONE
}
#[unsafe(no_mangle)]
extern "C" fn AmApp_ReleaseRes(parts: i32) -> i32 {
    tell(Notice::Parts(parts, false));
    DONE
}

/// The name that the program is started under. Its launcher starts it through a link of that name.
#[unsafe(no_mangle)]
extern "C" fn AmApp_GetCurrentAppName() -> *const c_char {
    static NAME: OnceLock<CString> = OnceLock::new();
    NAME.get_or_init(|| {
        let path = std::env::args().next().unwrap_or_default();
        let name = path.rsplit('/').next().unwrap_or_default();
        CString::new(name).unwrap_or_default()
    })
    .as_ptr()
}
