// SPDX-License-Identifier: GPL-2.0-or-later
//! What a program asks about the TV: its model, its version, its name, its language and its network.
//!
//! The answers are true, or there is none. The model is the one TV that Lumo is for. The version of
//! the TV's first system and the name that a person gave the TV come from the launcher, which can read
//! them, as `LUMO_FIRMWARE` and `LUMO_NAME`. The network address of the TV is an identifier, so a
//! program does not get it.
use crate::{DONE, FAILED};
use std::ffi::{c_char, c_void};

const MODEL: &str = "M60-D1";
/// Without a name of its own.
const NAME: &str = "Lumo TV";
/// The programs know languages by the three letters of ISO 639-2. Lumo starts in English.
const LANGUAGE: &str = "eng";
/// The kinds of network of `Tplf_NET_GetActivedIfaceType`.
const WIRED: i32 = 1;
const WIRELESS: i32 = 2;

/// Give a text to the program, which has room for as many bytes as `room` says, the 0 among them.
unsafe fn give(text: &str, out: *mut c_char, room: *const u8) -> i32 {
    // SAFETY: the caller has the place and the size from the program.
    unsafe {
        if text.is_empty() || text.len() >= usize::from(*room) {
            return FAILED;
        }
        out.cast::<u8>()
            .copy_from_nonoverlapping(text.as_ptr(), text.len());
        *out.add(text.len()) = 0;
    }
    DONE
}

#[unsafe(no_mangle)]
extern "C" fn Dsl_SYS_Init(_: *const c_void, _: i32) -> i32 {
    DONE
}
#[unsafe(no_mangle)]
extern "C" fn Dsl_SYS_Exit() -> i32 {
    DONE
}
#[unsafe(no_mangle)]
unsafe extern "C" fn Dsl_SYS_GetModelName(out: *mut c_char, room: *const u8) -> i32 {
    // SAFETY: here and below, the program gives a place and its size.
    unsafe { give(MODEL, out, room) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn Dsl_SYS_GetFirmwareVersion(out: *mut c_char, room: *const u8) -> i32 {
    let version = std::env::var("LUMO_FIRMWARE").unwrap_or_default();
    unsafe { give(&version, out, room) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn Dsl_SYS_GetDeviceName(out: *mut c_char, room: *const u8) -> i32 {
    let name = std::env::var("LUMO_NAME").unwrap_or_else(|_| NAME.into());
    unsafe { give(&name, out, room) }
}
/// Three letters and a 0.
#[unsafe(no_mangle)]
unsafe extern "C" fn Dsl_SYS_GetOSDLanguage(out: *mut c_char) -> i32 {
    unsafe { give(LANGUAGE, out, &4) }
}
/// The program tells that it is a browser and what it shows. Nobody needs it.
#[unsafe(no_mangle)]
extern "C" fn Dsl_SYS_UpdateBrowserInfoToTV(_: i32, _: *const c_void, _: i32) -> i32 {
    DONE
}

#[unsafe(no_mangle)]
extern "C" fn Tplf_NET_Init(_: *const c_void, _: i32) -> i32 {
    DONE
}
#[unsafe(no_mangle)]
extern "C" fn Tplf_NET_Exit() -> i32 {
    DONE
}
#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_NET_GetActivedIfaceType(_: i32, out: *mut i32) -> i32 {
    let has_cable =
        std::fs::read("/sys/class/net/eth0/carrier").is_ok_and(|text| text.starts_with(b"1"));
    unsafe { *out = if has_cable { WIRED } else { WIRELESS } };
    DONE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_needs_room_for_its_end() {
        let mut out = [1 as c_char; 8];
        // SAFETY: the sizes are at most that of the place.
        unsafe {
            assert_eq!(give("M60-D1", out.as_mut_ptr(), &6), FAILED);
            assert_eq!(out, [1; 8]);
            assert_eq!(give("M60-D1", out.as_mut_ptr(), &7), DONE);
            assert_eq!((out[5], out[6], out[7]), (b'1' as c_char, 0, 1));
            assert_eq!(give("", out.as_mut_ptr(), &8), FAILED);
        }
    }
}
