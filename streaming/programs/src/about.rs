// SPDX-License-Identifier: GPL-2.0-or-later
//! What a program asks about the TV: its model, its version, its name, its language and its network.
//!
//! The answers are true, or there is none. The model is the one TV that Lumo is for. The version of
//! the TV's first system and the name that a person gave the TV come from the launcher, which can read
//! them, as `LUMO_FIRMWARE` and `LUMO_NAME`. The network address of the TV is an identifier, so a
//! program does not get it.
use crate::{DONE, FAILED};
use std::ffi::{CStr, c_char, c_void};

const MODEL: &str = "M60-D1";
/// Without a name of its own.
const NAME: &str = "Lumo TV";
/// The programs know languages by the three letters of ISO 639-2. Lumo starts in English.
const LANGUAGE: &str = "eng";
/// The kinds of network of `Tplf_NET_GetActivedIfaceType`.
const WIRED: i32 = 1;
const WIRELESS: i32 = 2;
/// The picture of a panel of 60 inches in 16:9, in centimeters: 152.4 cm from corner to corner.
const PANEL: [&str; 2] = ["133", "75"];
/// Room for a number of these as a text. The program has at least as much.
const NUMBER: u8 = 8;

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
/// The same version for the whole system. Without it the program would look for a file of the original.
#[unsafe(no_mangle)]
unsafe extern "C" fn Dsl_SYS_GetSysVersion(out: *mut c_char, room: *const u8) -> i32 {
    unsafe { Dsl_SYS_GetFirmwareVersion(out, room) }
}
/// The size of the panel as two texts. A service can choose the size of its letters by it.
#[unsafe(no_mangle)]
unsafe extern "C" fn Dsl_SYS_GetWindows_W_H_ByModelName(
    width: *mut c_char,
    height: *mut c_char,
) -> i32 {
    unsafe {
        give(PANEL[0], width, &NUMBER);
        give(PANEL[1], height, &NUMBER)
    }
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
    let kind = if has_carrier("eth0") { WIRED } else { WIRELESS };
    unsafe { *out = kind };
    DONE
}

/// Whether the network goes through this connection, for each that the program has found itself.
#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_NET_IsConnected(_: i32, name: *const c_char, out: *mut u8) -> i32 {
    if name.is_null() || out.is_null() {
        return FAILED;
    }
    // SAFETY: the program passes a text that ends with a 0 and a place for one byte.
    unsafe { *out = u8::from(has_carrier(&CStr::from_ptr(name).to_string_lossy())) };
    DONE
}

/// The kernel says so for a cable and for Wi-Fi. It refuses the question while a connection is off.
fn has_carrier(name: &str) -> bool {
    !name.contains('/')
        && std::fs::read(format!("/sys/class/net/{name}/carrier"))
            .is_ok_and(|text| text.starts_with(b"1"))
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
    #[test]
    fn a_connection_counts_by_its_name() {
        let ask = |name: &CStr| {
            let mut out = 7;
            // SAFETY: a text with its end, and one byte.
            let done = unsafe { Tplf_NET_IsConnected(0, name.as_ptr(), &mut out) };
            (done, out)
        };
        assert_eq!(ask(c"lo"), (DONE, 1), "every Linux has it");
        assert_eq!(ask(c"no-such-one"), (DONE, 0));
        assert_eq!(ask(c"../net/lo"), (DONE, 0));
    }

    #[test]
    fn the_panel_has_60_inches_in_16_to_9() {
        let mut out = [[1 as c_char; NUMBER as usize]; 2];
        let [width, height] = &mut out;
        // SAFETY: both places have the size that is used.
        let done =
            unsafe { Dsl_SYS_GetWindows_W_H_ByModelName(width.as_mut_ptr(), height.as_mut_ptr()) };
        assert_eq!(done, DONE);
        let [width, height] = out.map(|text| {
            // SAFETY: the function has put a 0 behind each.
            let text = unsafe { CStr::from_ptr(text.as_ptr()) };
            text.to_str().unwrap().parse::<f64>().unwrap()
        });
        assert!((width.hypot(height) / 2.54 - 60.0).abs() < 0.2);
        assert!((width / height - 16.0 / 9.0).abs() < 0.01);
    }
}
