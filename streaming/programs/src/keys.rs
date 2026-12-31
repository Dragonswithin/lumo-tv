// SPDX-License-Identifier: GPL-2.0-or-later
//! The keys of the remote, as events of the program's window.
//!
//! The launcher holds the other end of a pipe that is open here as number `FILE`. A record is two
//! bytes: the letter of the key, as the base sends it to an app (`line::web`), and 1 for pressed or 0
//! for released. So the program opens no device and gets the keys that Lumo passes on, no others. The
//! letter `X` asks the program to end. So does the end of the pipe, which means that Lumo is gone.
//!
//! The numbers of the events are those of DirectFB's public `directfb.h` and `directfb_keyboard.h`.
use crate::{manager, say, window};
use std::fs::File;
use std::io::Read;
use std::os::fd::FromRawFd;
use std::sync::Once;

/// Where the launcher puts the pipe, the same number as for the TV's browser (`streaming/src/keys.rs`).
pub const FILE: i32 = 7;
const END: u8 = b'X';

/// `DFBWindowEvent`, 80 bytes. Every event of DirectFB has this size.
#[repr(C, align(8))]
#[derive(Clone, Copy, Default)]
pub struct Event {
    class: u32,
    kind: u32,
    flags: u32,
    window: u32,
    place: [i32; 7],
    code: i32,
    id: u32,
    symbol: u32,
    modifiers: u32,
    locks: u32,
    buttons: u32,
    time: [u32; 3],
}
/// `DFEC_WINDOW`, `DWET_KEYDOWN` and `DWET_KEYUP`.
const WINDOW: u32 = 2;
const DOWN: u32 = 0x100;
const UP: u32 = 0x200;

/// Where a key is on a keyboard (`DIKI_...`) and what it means (`DKS_...`).
fn key(letter: u8) -> Option<(u32, u32)> {
    Some(match letter {
        b'L' => (0xf641, 0xf000),
        b'R' => (0xf642, 0xf001),
        b'U' => (0xf643, 0xf002),
        b'D' => (0xf644, 0xf003),
        b'O' => (0xf646, 0x000d),
        // Escape, which both programs take as "back".
        b'B' => (0xf640, 0x001b),
        _ => return None,
    })
}

/// What one record is to the program, or nothing if the letter is no key.
fn event([letter, pressed]: [u8; 2]) -> Option<Event> {
    let (id, symbol) = key(letter)?;
    Some(Event {
        class: WINDOW,
        kind: if pressed == 1 { DOWN } else { UP },
        window: window::NUMBER,
        code: -1,
        id,
        symbol,
        ..Event::default()
    })
}

/// Read the pipe from now on. The program has somewhere to put the events by then.
pub fn listen() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| {
            // SAFETY: the launcher has opened this number for this file alone.
            let mut pipe = unsafe { File::from_raw_fd(FILE) };
            let mut record = [0; 2];
            while pipe.read_exact(&mut record).is_ok() && record[0] != END {
                match event(record) {
                    Some(event) => window::post(event),
                    None => say("a key without a meaning here"),
                }
            }
            manager::end();
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_stands_where_the_programs_look_for_it() {
        assert_eq!(size_of::<Event>(), 80);
        let event = event([b'L', 0]).unwrap();
        // SAFETY: the event is 20 words without gaps.
        let words = unsafe { std::mem::transmute::<Event, [u32; 20]>(event) };
        assert_eq!((words[0], words[1]), (2, 0x200));
        assert_eq!((words[0x30 / 4], words[0x34 / 4]), (0xf641, 0xf000));
        assert!(super::event([b'?', 1]).is_none());
    }
}
